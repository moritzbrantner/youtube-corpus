use std::path::PathBuf;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use crate::api_types::*;
use crate::config::{CaptionConfig, CorpusSource, SourceKind, YtDlpConfig};
use crate::ingest::{ingest_corpus, IngestRequest};
use crate::search::{search_corpus, SearchRequest, SearchResult};
use crate::status::{ListVideosRequest, VideoStatus};
use crate::subscriptions::{add_subscription, AddSubscriptionRequest, SubscriptionSourceKind};

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route("/api/schema", get(api_schema))
        .route("/api/database-status", get(database_status))
        .route("/api/corpus-status", get(corpus_status))
        .route("/api/search", post(search_transcripts))
        .route("/api/transcript-context", post(transcript_context))
        .route("/api/downloaded-files", get(downloaded_files))
        .route("/api/sources", post(add_source))
        .route("/api/ingest-runs", get(list_ingest_runs))
        .route("/api/ingest-runs/{id}", get(get_ingest_run))
}

async fn api_schema() -> Json<runtime_core::PackageSurface> {
    Json(crate::api_surface::package_surface())
}

async fn database_status(State(state): State<WebContext>) -> Json<DatabaseStatus> {
    Json(DatabaseStatus {
        configured: state.configured_database_url().is_some(),
        database_url: state.configured_database_url().map(mask_database_url),
    })
}

async fn corpus_status(State(state): State<WebContext>) -> Result<Json<CorpusStatus>, ApiError> {
    let Some(database_url) = state.configured_database_url() else {
        return Ok(Json(CorpusStatus {
            configured: false,
            database_url: None,
            reachable: false,
            schema_ready: false,
            message: Some("DATABASE_URL is required.".to_string()),
            stats: None,
        }));
    };

    let pool = match state.connect(database_url).await {
        Ok(pool) => pool,
        Err(error) => {
            return Ok(Json(CorpusStatus {
                configured: true,
                database_url: Some(mask_database_url(database_url)),
                reachable: false,
                schema_ready: false,
                message: Some(error.to_string()),
                stats: None,
            }));
        }
    };

    let schema_ready = crate::db::schema_ready(&pool)
        .await
        .map_err(ApiError::internal)?;
    if !schema_ready {
        return Ok(Json(CorpusStatus {
            configured: true,
            database_url: Some(mask_database_url(database_url)),
            reachable: true,
            schema_ready: false,
            message: Some(
                "Database is reachable but migrations have not been applied.".to_string(),
            ),
            stats: None,
        }));
    }

    let stats = load_corpus_stats(&pool).await?;
    Ok(Json(CorpusStatus {
        configured: true,
        database_url: Some(mask_database_url(database_url)),
        reachable: true,
        schema_ready: true,
        message: None,
        stats: Some(stats),
    }))
}

async fn search_transcripts(
    State(state): State<WebContext>,
    Json(input): Json<SearchTranscriptsInput>,
) -> Result<Json<crate::search::SearchReport>, ApiError> {
    let database_url = state.database_url()?;
    if input.query.trim().is_empty() {
        return Err(ApiError::bad_request("query is required."));
    }
    if input.top_k <= 0 {
        return Err(ApiError::bad_request("topK must be positive."));
    }

    let request = SearchRequest {
        database_url,
        query: input.query,
        top_k: input.top_k,
        mode: input.mode,
        source_kind: input.source_kind,
        modality: input.modality,
        video_id: input.video_id,
        language: input.language,
        transcript_start_min: input.transcript_start_min,
        transcript_start_max: input.transcript_start_max,
        upload_date_from: input.upload_date_from,
        upload_date_to: input.upload_date_to,
        duration_min: input.duration_min,
        duration_max: input.duration_max,
        channel_query: input.channel_query,
        title_query: input.title_query,
        category_query: input.category_query,
        tag_query: input.tag_query,
        metadata_query: input.metadata_query,
        view_count_min: input.view_count_min,
        view_count_max: input.view_count_max,
        youtube_id: None,
        corpus_id: None,
        speaker_label: None,
    };
    if let Some(index) = &state.search_index {
        crate::search_index::check_supported(&request)
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        let pool = state.pool().await?;
        return index
            .search(&pool, &request)
            .await
            .map(Json)
            .map_err(ApiError::internal);
    }
    search_corpus(request)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn transcript_context(
    State(state): State<WebContext>,
    Json(input): Json<TranscriptContextInput>,
) -> Result<Json<TranscriptContextReport>, ApiError> {
    let segment_id = input.segment_id.trim();
    if segment_id.is_empty() {
        return Err(ApiError::bad_request("segmentId is required."));
    }
    let segment_id =
        Uuid::parse_str(segment_id).map_err(|error| ApiError::bad_request(error.to_string()))?;

    let before = input.before.unwrap_or(4).clamp(0, 20);
    let after = input.after.unwrap_or(6).clamp(0, 20);
    let pool = state.pool().await?;

    let match_row = sqlx::query(
        "SELECT s.id, s.video_id, s.stream_id, st.source_kind, s.language,
                s.segment_index, s.start_seconds, s.end_seconds, s.text,
                v.source_url, v.title,
                0::float8 AS score,
                0::float8 AS fts_score,
                0::float8 AS semantic_score
         FROM transcript_segments s
         JOIN transcript_streams st ON st.id = s.stream_id
         JOIN videos v ON v.id = s.video_id
         WHERE s.id = $1",
    )
    .bind(segment_id)
    .fetch_optional(&pool)
    .await
    .map_err(ApiError::internal)?;

    let match_row = match match_row {
        Some(row) => row,
        None => {
            return visual_text_context(&pool, segment_id, before, after)
                .await?
                .map(Json)
                .ok_or_else(|| ApiError::not_found("Segment not found."));
        }
    };

    let stream_id: Uuid = match_row.try_get("stream_id").map_err(ApiError::internal)?;
    let segment_index: i64 = match_row
        .try_get("segment_index")
        .map_err(ApiError::internal)?;
    let start_index = segment_index.saturating_sub(before).max(0);
    let end_index = segment_index.saturating_add(after);

    let match_segment = SearchResult {
        segment_id: match_row
            .try_get::<Uuid, _>("id")
            .map_err(ApiError::internal)?,
        video_id: match_row
            .try_get::<Uuid, _>("video_id")
            .map_err(ApiError::internal)?,
        stream_id,
        source_kind: match_row
            .try_get::<String, _>("source_kind")
            .map_err(ApiError::internal)?,
        language: match_row
            .try_get::<Option<String>, _>("language")
            .map_err(ApiError::internal)?,
        start_seconds: match_row
            .try_get::<Option<f64>, _>("start_seconds")
            .map_err(ApiError::internal)?,
        end_seconds: match_row
            .try_get::<Option<f64>, _>("end_seconds")
            .map_err(ApiError::internal)?,
        text: match_row
            .try_get::<String, _>("text")
            .map_err(ApiError::internal)?,
        source_url: match_row
            .try_get::<String, _>("source_url")
            .map_err(ApiError::internal)?,
        title: match_row
            .try_get::<Option<String>, _>("title")
            .map_err(ApiError::internal)?,
        score: match_row
            .try_get::<f64, _>("score")
            .map_err(ApiError::internal)?,
        fts_score: match_row
            .try_get::<f64, _>("fts_score")
            .map_err(ApiError::internal)?,
        semantic_score: match_row
            .try_get::<f64, _>("semantic_score")
            .map_err(ApiError::internal)?,
        ocr_evidence: None,
        translation: None,
        citation: None,
    };

    let context_rows = sqlx::query(
        "SELECT s.id, s.video_id, s.stream_id, st.source_kind, s.language,
                s.segment_index, s.start_seconds, s.end_seconds, s.text,
                (s.id = $1) AS is_match
         FROM transcript_segments s
         JOIN transcript_streams st ON st.id = s.stream_id
         WHERE s.stream_id = $2
           AND s.segment_index BETWEEN $3 AND $4
         ORDER BY s.segment_index ASC",
    )
    .bind(segment_id)
    .bind(stream_id)
    .bind(start_index)
    .bind(end_index)
    .fetch_all(&pool)
    .await
    .map_err(ApiError::internal)?;

    let segments = context_rows
        .into_iter()
        .map(|row| {
            let source_kind: String = row.try_get("source_kind")?;
            Ok(TranscriptContextSegment {
                segment_id: row.try_get("id")?,
                video_id: row.try_get("video_id")?,
                stream_id: row.try_get("stream_id")?,
                segment_index: row.try_get("segment_index")?,
                source_kind: parse_source_kind(&source_kind)?,
                language: row.try_get("language")?,
                start_seconds: row.try_get("start_seconds")?,
                end_seconds: row.try_get("end_seconds")?,
                text: row.try_get("text")?,
                is_match: row.try_get("is_match")?,
            })
        })
        .collect::<Result<Vec<_>, StatusQueryError>>()
        .map_err(ApiError::internal)?;

    Ok(Json(TranscriptContextReport {
        match_segment,
        segments,
    }))
}

async fn visual_text_context(
    pool: &PgPool,
    segment_id: Uuid,
    before: i64,
    after: i64,
) -> Result<Option<TranscriptContextReport>, ApiError> {
    let match_row = sqlx::query(
        "SELECT t.id, t.video_id, t.run_id AS stream_id, t.language,
                t.start_seconds, t.end_seconds, t.text, v.source_url, v.title
         FROM visual_text_tracks t
         JOIN videos v ON v.id = t.video_id
         WHERE t.id = $1",
    )
    .bind(segment_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;

    let Some(match_row) = match_row else {
        return Ok(None);
    };
    let stream_id: Uuid = match_row.try_get("stream_id").map_err(ApiError::internal)?;

    let rows = sqlx::query(
        "SELECT t.id, t.video_id, t.run_id AS stream_id, t.language,
                t.start_seconds, t.end_seconds, t.text
         FROM visual_text_tracks t
         WHERE t.run_id = $1
         ORDER BY t.start_seconds NULLS LAST, t.track_key, t.id",
    )
    .bind(stream_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;

    let match_index = rows
        .iter()
        .position(|row| row.try_get::<Uuid, _>("id").ok() == Some(segment_id))
        .ok_or_else(|| ApiError::internal("visual OCR match disappeared during context lookup"))?;
    let start_index = match_index.saturating_sub(usize::try_from(before).unwrap_or_default());
    let end_index = (match_index + usize::try_from(after).unwrap_or_default())
        .min(rows.len().saturating_sub(1));

    let segments = rows
        .iter()
        .enumerate()
        .filter(|(index, _)| *index >= start_index && *index <= end_index)
        .map(|(index, row)| {
            Ok(TranscriptContextSegment {
                segment_id: row.try_get("id")?,
                video_id: row.try_get("video_id")?,
                stream_id: row.try_get("stream_id")?,
                segment_index: i64::try_from(index).map_err(|_| {
                    StatusQueryError::InvalidSourceKind(
                        "visual OCR context index overflow".to_string(),
                    )
                })?,
                source_kind: SourceKind::VisualOcr,
                language: row.try_get("language")?,
                start_seconds: row.try_get("start_seconds")?,
                end_seconds: row.try_get("end_seconds")?,
                text: row.try_get("text")?,
                is_match: row.try_get::<Uuid, _>("id")? == segment_id,
            })
        })
        .collect::<Result<Vec<_>, StatusQueryError>>()
        .map_err(ApiError::internal)?;

    let mut match_segment = SearchResult {
        segment_id,
        video_id: match_row.try_get("video_id").map_err(ApiError::internal)?,
        stream_id,
        source_kind: "visual_ocr".to_string(),
        language: match_row.try_get("language").map_err(ApiError::internal)?,
        start_seconds: match_row
            .try_get("start_seconds")
            .map_err(ApiError::internal)?,
        end_seconds: match_row
            .try_get("end_seconds")
            .map_err(ApiError::internal)?,
        text: match_row.try_get("text").map_err(ApiError::internal)?,
        source_url: match_row
            .try_get("source_url")
            .map_err(ApiError::internal)?,
        title: match_row.try_get("title").map_err(ApiError::internal)?,
        score: 0.0,
        fts_score: 0.0,
        semantic_score: 0.0,
        ocr_evidence: None,
        translation: None,
        citation: None,
    };
    // Same producer/run/observation/scene provenance as the search response.
    crate::search::attach_ocr_evidence(pool, std::slice::from_mut(&mut match_segment))
        .await
        .map_err(ApiError::internal)?;

    Ok(Some(TranscriptContextReport {
        match_segment,
        segments,
    }))
}

async fn downloaded_files(
    State(state): State<WebContext>,
    Query(input): Query<ListDownloadedFilesInput>,
) -> Result<Json<Vec<VideoStatus>>, ApiError> {
    let database_url = state.database_url()?;
    let downloaded_only = input.downloaded_only.unwrap_or(true);
    let limit = input.limit;
    let mut videos = crate::status::list_videos(ListVideosRequest {
        database_url,
        downloaded_only: false,
        parsed_only: input.parsed_only.unwrap_or(false),
        limit: if downloaded_only { None } else { limit },
        migrate: false,
    })
    .await
    .map_err(ApiError::internal)?;

    if downloaded_only {
        videos.retain(|video| video.media_downloaded || video.caption_files_downloaded);
        if let Some(limit) = limit.and_then(|value| usize::try_from(value.max(0)).ok()) {
            videos.truncate(limit);
        }
    }

    Ok(Json(videos))
}

async fn list_ingest_runs(
    State(state): State<WebContext>,
    Query(input): Query<ListIngestRunsInput>,
) -> Result<Json<Vec<IngestRunStatus>>, ApiError> {
    let pool = state.pool().await?;
    let limit = input.limit.unwrap_or(20).clamp(1, 100);
    let rows = sqlx::query(
        "SELECT id, source_url, status, videos_seen, videos_indexed, segments_indexed,
                report, created_at::text AS created_at
         FROM ingest_runs
         ORDER BY created_at DESC
         LIMIT $1",
    )
    .bind(limit)
    .fetch_all(&pool)
    .await
    .map_err(ApiError::internal)?;

    rows.into_iter()
        .map(ingest_run_from_row)
        .collect::<Result<Vec<_>, _>>()
        .map(Json)
        .map_err(ApiError::internal)
}

async fn get_ingest_run(
    State(state): State<WebContext>,
    AxumPath(id): AxumPath<Uuid>,
) -> Result<Json<IngestRunStatus>, ApiError> {
    let pool = state.pool().await?;
    let row = sqlx::query(
        "SELECT id, source_url, status, videos_seen, videos_indexed, segments_indexed,
                report, created_at::text AS created_at
         FROM ingest_runs
         WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(ApiError::internal)?;

    let Some(row) = row else {
        return Err(ApiError::not_found("Ingest run not found."));
    };
    ingest_run_from_row(row)
        .map(Json)
        .map_err(ApiError::internal)
}

async fn add_source(
    State(state): State<WebContext>,
    Json(input): Json<AddSourceInput>,
) -> Result<Response, ApiError> {
    let database_url = state.database_url()?;
    let source_url = input.source_url.trim().to_string();
    if source_url.is_empty() {
        return Err(ApiError::bad_request("Source URL is required."));
    }
    if matches!(input.max_items, Some(0)) {
        return Err(ApiError::bad_request("maxItems must be positive."));
    }
    validate_optional_range(
        "durationMin",
        input.duration_min,
        "durationMax",
        input.duration_max,
    )?;

    let work_dir = input
        .work_dir
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("use-case-output/youtube-corpus"));
    let caption = CaptionConfig {
        enabled: input.captions_enabled.unwrap_or(true),
        include_auto_captions: input.auto_captions_enabled.unwrap_or(true),
        languages: normalized_languages(input.caption_languages),
    };
    let transcriber_command = input
        .transcriber_command
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let transcriber_args = input.transcriber_args.unwrap_or_default();
    let mut yt_dlp_args = state.yt_dlp.args.clone();
    yt_dlp_args.extend(
        input
            .yt_dlp_args
            .unwrap_or_default()
            .into_iter()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>(),
    );
    let yt_dlp = YtDlpConfig {
        args: yt_dlp_args,
        timeout_seconds: input
            .yt_dlp_timeout_seconds
            .or(state.yt_dlp.timeout_seconds),
        ..state.yt_dlp.clone()
    };
    let title_contains = input
        .title_contains
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let title_excludes = input
        .title_excludes
        .unwrap_or_default()
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    let migrate = input.migrate.unwrap_or(false);
    let asr_enabled = input.asr_enabled.unwrap_or(false);
    let ingest_now = input.ingest_now.unwrap_or(true);
    let subscribe = input.subscribe.unwrap_or(false);
    let async_ingest = input.async_ingest.unwrap_or(false) && ingest_now;

    let mut subscription = None;
    if subscribe {
        let source_kind = match input.source_kind {
            AddSourceKind::Channel => SubscriptionSourceKind::Channel,
            AddSourceKind::Playlist => SubscriptionSourceKind::Playlist,
            AddSourceKind::Video => {
                return Err(ApiError::bad_request(
                    "Only channels and playlists can be subscribed.",
                ))
            }
        };
        subscription = Some(
            add_subscription(AddSubscriptionRequest {
                database_url: database_url.clone(),
                source_kind,
                source_url: source_url.clone(),
                name: input
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned),
                enabled: true,
                work_dir: work_dir.clone(),
                caption: caption.clone(),
                yt_dlp: yt_dlp.clone(),
                asr_enabled,
                transcriber_command: transcriber_command.clone(),
                transcriber_args: transcriber_args.clone(),
                transcriber_timeout_seconds: input.transcriber_timeout_seconds,
                max_items: input.max_items,
                title_contains: title_contains.clone(),
                title_excludes: title_excludes.clone(),
                duration_min: input.duration_min,
                duration_max: input.duration_max,
                processing_policy: Default::default(),
                check_interval_seconds: None,
                migrate,
            })
            .await
            .map_err(ApiError::internal)?,
        );
    }

    let source_kind = match input.source_kind {
        AddSourceKind::Video => "video",
        AddSourceKind::Channel => "channel",
        AddSourceKind::Playlist => "playlist",
    };

    let source = || match input.source_kind {
        AddSourceKind::Video => CorpusSource::YoutubeUrl {
            url: source_url.clone(),
        },
        AddSourceKind::Channel => CorpusSource::ChannelUrl {
            url: source_url.clone(),
        },
        AddSourceKind::Playlist => CorpusSource::PlaylistUrl {
            url: source_url.clone(),
        },
    };

    if async_ingest {
        let pool = state.pool().await?;
        if migrate && !subscribe {
            crate::db::migrate(&pool)
                .await
                .map_err(ApiError::internal)?;
        }
        let run_id = Uuid::new_v4();
        let ingest_run = insert_running_ingest_run(&pool, run_id, &source_url).await?;
        let request = IngestRequest {
            run_id: Some(run_id),
            database_url: database_url.clone(),
            source: source(),
            work_dir,
            caption,
            yt_dlp,
            asr_enabled,
            transcriber_command,
            transcriber_args,
            transcriber_timeout_seconds: input.transcriber_timeout_seconds,
            max_items: input.max_items,
            title_contains,
            title_excludes,
            duration_min: input.duration_min,
            duration_max: input.duration_max,
            migrate: false,
            keep_media: false,
        };
        let failure_database_url = database_url.clone();
        let failure_source_url = source_url.clone();
        tokio::spawn(async move {
            if let Err(error) = ingest_corpus(request).await {
                if let Err(update_error) = mark_failed_ingest_run(
                    &failure_database_url,
                    run_id,
                    &failure_source_url,
                    error,
                )
                .await
                {
                    tracing::warn!(%update_error, %run_id, "failed to mark ingest run failed");
                }
            }
        });
        return Ok((
            StatusCode::ACCEPTED,
            Json(AddSourceReport {
                source_kind: source_kind.to_string(),
                source_url,
                subscription,
                ingest: None,
                job_id: Some(run_id),
                ingest_run: Some(ingest_run),
            }),
        )
            .into_response());
    }

    let ingest = if ingest_now {
        Some(
            ingest_corpus(IngestRequest {
                run_id: None,
                database_url,
                source: source(),
                work_dir,
                caption,
                yt_dlp,
                asr_enabled,
                transcriber_command,
                transcriber_args,
                transcriber_timeout_seconds: input.transcriber_timeout_seconds,
                max_items: input.max_items,
                title_contains,
                title_excludes,
                duration_min: input.duration_min,
                duration_max: input.duration_max,
                migrate: migrate && !subscribe,
                keep_media: false,
            })
            .await
            .map_err(ApiError::internal)?,
        )
    } else {
        None
    };

    Ok(Json(AddSourceReport {
        source_kind: source_kind.to_string(),
        source_url,
        subscription,
        ingest,
        job_id: None,
        ingest_run: None,
    })
    .into_response())
}

fn mask_database_url(database_url: &str) -> String {
    let Ok(mut url) = url::Url::parse(database_url) else {
        return database_url.to_string();
    };
    if url.password().is_some() {
        let _ = url.set_password(Some("*****"));
    }
    url.to_string()
}

async fn load_corpus_stats(pool: &sqlx::PgPool) -> Result<CorpusStats, ApiError> {
    let count_row = sqlx::query(
        "SELECT
           (SELECT count(*) FROM videos) AS videos,
           (SELECT count(*) FROM transcript_streams) AS streams,
           (SELECT count(*) FROM transcript_segments) AS segments,
           (SELECT count(*) FROM corpus_subscriptions) AS subscriptions,
           (SELECT count(*) FROM corpus_subscriptions WHERE enabled) AS enabled_subscriptions",
    )
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;

    let source_rows = sqlx::query(
        "SELECT st.source_kind, count(DISTINCT st.id) AS streams, count(s.id) AS segments
         FROM transcript_streams st
         LEFT JOIN transcript_segments s ON s.stream_id = st.id
         GROUP BY st.source_kind
         ORDER BY segments DESC",
    )
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;

    let language_rows = sqlx::query(
        "SELECT coalesce(language, 'unknown') AS language, count(*) AS segments
         FROM transcript_segments
         GROUP BY coalesce(language, 'unknown')
         ORDER BY segments DESC
         LIMIT 8",
    )
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;

    let last_ingest_row = sqlx::query(
        "SELECT id::text AS id, source_url, status, videos_indexed, segments_indexed,
                created_at::text AS created_at
         FROM ingest_runs
         ORDER BY created_at DESC
         LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;

    Ok(CorpusStats {
        videos: count_row.try_get("videos").map_err(ApiError::internal)?,
        streams: count_row.try_get("streams").map_err(ApiError::internal)?,
        segments: count_row.try_get("segments").map_err(ApiError::internal)?,
        subscriptions: count_row
            .try_get("subscriptions")
            .map_err(ApiError::internal)?,
        enabled_subscriptions: count_row
            .try_get("enabled_subscriptions")
            .map_err(ApiError::internal)?,
        source_kinds: source_rows
            .into_iter()
            .map(|row| {
                let source_kind: String = row.try_get("source_kind")?;
                Ok(SourceKindStat {
                    source_kind: parse_source_kind(&source_kind)?,
                    streams: row.try_get("streams")?,
                    segments: row.try_get("segments")?,
                })
            })
            .collect::<Result<Vec<_>, StatusQueryError>>()
            .map_err(ApiError::internal)?,
        languages: language_rows
            .into_iter()
            .map(|row| {
                Ok(LanguageStat {
                    language: row.try_get("language")?,
                    segments: row.try_get("segments")?,
                })
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()
            .map_err(ApiError::internal)?,
        last_ingest_run: last_ingest_row
            .map(|row| {
                Ok::<LastIngestRun, sqlx::Error>(LastIngestRun {
                    id: row.try_get("id")?,
                    source_url: row.try_get("source_url")?,
                    status: row.try_get("status")?,
                    videos_indexed: row.try_get("videos_indexed")?,
                    segments_indexed: row.try_get("segments_indexed")?,
                    created_at: row.try_get("created_at")?,
                })
            })
            .transpose()
            .map_err(ApiError::internal)?,
    })
}

#[derive(Debug)]
enum StatusQueryError {
    Sql(sqlx::Error),
    InvalidSourceKind(String),
    InvalidJobStatus(String),
}

impl std::fmt::Display for StatusQueryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sql(error) => write!(formatter, "{error}"),
            Self::InvalidSourceKind(value) => write!(formatter, "invalid source_kind: {value}"),
            Self::InvalidJobStatus(value) => {
                write!(formatter, "invalid ingest_run status: {value}")
            }
        }
    }
}

impl From<sqlx::Error> for StatusQueryError {
    fn from(error: sqlx::Error) -> Self {
        Self::Sql(error)
    }
}

fn parse_source_kind(value: &str) -> Result<SourceKind, StatusQueryError> {
    match value {
        "caption_manual" => Ok(SourceKind::CaptionManual),
        "caption_auto" => Ok(SourceKind::CaptionAuto),
        "asr" => Ok(SourceKind::Asr),
        "visual_ocr" => Ok(SourceKind::VisualOcr),
        _ => Err(StatusQueryError::InvalidSourceKind(value.to_string())),
    }
}

fn normalized_languages(languages: Option<Vec<String>>) -> Vec<String> {
    let values = languages
        .unwrap_or_default()
        .into_iter()
        .flat_map(|value| {
            value
                .split(',')
                .map(|part| part.trim().to_string())
                .collect::<Vec<_>>()
        })
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    if values.is_empty() {
        vec!["en".to_string()]
    } else {
        values
    }
}

fn validate_optional_range(
    min_name: &str,
    min: Option<f64>,
    max_name: &str,
    max: Option<f64>,
) -> Result<(), ApiError> {
    if matches!(min, Some(value) if value < 0.0) {
        return Err(ApiError::bad_request(format!(
            "{min_name} must be non-negative."
        )));
    }
    if matches!(max, Some(value) if value < 0.0) {
        return Err(ApiError::bad_request(format!(
            "{max_name} must be non-negative."
        )));
    }
    if let (Some(min), Some(max)) = (min, max) {
        if min > max {
            return Err(ApiError::bad_request(format!(
                "{min_name} must be less than or equal to {max_name}."
            )));
        }
    }
    Ok(())
}

async fn insert_running_ingest_run(
    pool: &PgPool,
    run_id: Uuid,
    source_url: &str,
) -> Result<IngestRunStatus, ApiError> {
    let report = serde_json::json!({
        "workflow": "youtube_corpus_ingest",
        "status": "running",
        "sourceUrl": source_url,
        "progress": {
            "completed": 0,
            "total": null,
            "unit": "videos",
            "message": "Queued"
        }
    });
    let row = sqlx::query(
        "INSERT INTO ingest_runs
         (id, source_url, status, videos_seen, videos_indexed, segments_indexed, report)
         VALUES ($1, $2, 'running', 0, 0, 0, $3)
         RETURNING id, source_url, status, videos_seen, videos_indexed, segments_indexed,
                   report, created_at::text AS created_at",
    )
    .bind(run_id)
    .bind(source_url)
    .bind(report)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    ingest_run_from_row(row).map_err(ApiError::internal)
}

async fn mark_failed_ingest_run(
    database_url: &str,
    run_id: Uuid,
    source_url: &str,
    error: anyhow::Error,
) -> anyhow::Result<()> {
    let pool = crate::db::connect(database_url).await?;
    let message = error.to_string();
    let report = serde_json::json!({
        "workflow": "youtube_corpus_ingest",
        "status": "failed",
        "sourceUrl": source_url,
        "message": message,
        "failure": {
            "message": message
        }
    });
    sqlx::query(
        "INSERT INTO ingest_runs
         (id, source_url, status, videos_seen, videos_indexed, segments_indexed, report)
         VALUES ($1, $2, 'failed', 0, 0, 0, $3)
         ON CONFLICT (id) DO UPDATE SET
           status = EXCLUDED.status,
           report = EXCLUDED.report",
    )
    .bind(run_id)
    .bind(source_url)
    .bind(report)
    .execute(&pool)
    .await?;
    Ok(())
}

fn ingest_run_from_row(row: sqlx::postgres::PgRow) -> Result<IngestRunStatus, StatusQueryError> {
    let id: Uuid = row.try_get("id")?;
    let source_url: Option<String> = row.try_get("source_url")?;
    let status: String = row.try_get("status")?;
    let report: Value = row.try_get("report")?;
    let created_at: String = row.try_get("created_at")?;
    let job = ingest_job_from_status(id, source_url.clone(), &status, &report, created_at.clone())?;
    Ok(IngestRunStatus {
        id,
        source_url,
        status,
        videos_seen: row.try_get("videos_seen")?,
        videos_indexed: row.try_get("videos_indexed")?,
        segments_indexed: row.try_get("segments_indexed")?,
        report,
        created_at,
        job: Some(job),
    })
}

fn ingest_job_from_status(
    id: Uuid,
    source_url: Option<String>,
    status: &str,
    report: &Value,
    created_at: String,
) -> Result<IngestJob, StatusQueryError> {
    let job_status = ingest_status_to_job_status(status)
        .ok_or_else(|| StatusQueryError::InvalidJobStatus(status.to_string()))?;
    let progress = report
        .get("progress")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .unwrap_or(None);
    let failure = if job_status == IngestJobStatus::Failed {
        failure_message(report).map(|message| IngestJobFailure { message })
    } else {
        None
    };
    let ingest = if job_status == IngestJobStatus::Succeeded {
        serde_json::from_value(report.clone()).ok()
    } else {
        None
    };
    Ok(IngestJob {
        id,
        status: job_status,
        progress,
        failure,
        ingest,
        source_url,
        created_at,
    })
}

fn failure_message(report: &Value) -> Option<String> {
    report
        .get("failure")
        .and_then(|failure| failure.get("message"))
        .or_else(|| report.get("message"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}
