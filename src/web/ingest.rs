//! Adding a source without a corpus, the runs this starts and the files they left.

use std::path::PathBuf;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use crate::config::{CaptionConfig, CorpusSource, YtDlpConfig};
use crate::ingest::runs::{self, IngestRunStatus};
use crate::ingest::{ingest_corpus, IngestReport, IngestRequest};
use crate::status::{ListVideosRequest, VideoStatus};
use crate::subscriptions::{
    add_subscription, AddSubscriptionRequest, Subscription, SubscriptionSourceKind,
};

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route("/api/downloaded-files", get(downloaded_files))
        .route("/api/sources", post(add_source))
        .route("/api/ingest-runs", get(list_ingest_runs))
        .route("/api/ingest-runs/{id}", get(get_ingest_run))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListDownloadedFilesInput {
    downloaded_only: Option<bool>,
    parsed_only: Option<bool>,
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListIngestRunsInput {
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddSourceInput {
    source_kind: AddSourceKind,
    source_url: String,
    name: Option<String>,
    work_dir: Option<String>,
    caption_languages: Option<Vec<String>>,
    captions_enabled: Option<bool>,
    auto_captions_enabled: Option<bool>,
    yt_dlp_args: Option<Vec<String>>,
    asr_enabled: Option<bool>,
    transcriber_command: Option<String>,
    transcriber_args: Option<Vec<String>>,
    transcriber_timeout_seconds: Option<u64>,
    max_items: Option<u64>,
    title_contains: Option<String>,
    title_excludes: Option<Vec<String>>,
    duration_min: Option<f64>,
    duration_max: Option<f64>,
    migrate: Option<bool>,
    subscribe: Option<bool>,
    ingest_now: Option<bool>,
    #[serde(rename = "async")]
    async_ingest: Option<bool>,
    yt_dlp_timeout_seconds: Option<u64>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AddSourceKind {
    Video,
    Channel,
    Playlist,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AddSourceReport {
    source_kind: String,
    source_url: String,
    subscription: Option<Subscription>,
    ingest: Option<IngestReport>,
    job_id: Option<Uuid>,
    ingest_run: Option<IngestRunStatus>,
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
        let ingest_run = runs::start(&pool, run_id, &source_url)
            .await
            .map_err(ApiError::internal)?;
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
        let failure_source_url = source_url.clone();
        tokio::spawn(async move {
            if let Err(error) = ingest_corpus(request).await {
                let message = error.to_string();
                if let Err(update_error) =
                    runs::fail(&pool, run_id, &failure_source_url, &message).await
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
    runs::list(&pool, limit)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn get_ingest_run(
    State(state): State<WebContext>,
    AxumPath(id): AxumPath<Uuid>,
) -> Result<Json<IngestRunStatus>, ApiError> {
    let pool = state.pool().await?;
    runs::get(&pool, id)
        .await
        .map_err(ApiError::internal)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Ingest run not found."))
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
