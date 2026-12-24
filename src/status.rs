use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::Row;
use uuid::Uuid;

use crate::config::SourceKind;
use crate::subscriptions::SubscriptionSourceKind;

#[derive(Debug, Clone)]
pub struct ListVideosRequest {
    pub database_url: String,
    pub downloaded_only: bool,
    pub parsed_only: bool,
    pub limit: Option<i64>,
    pub migrate: bool,
}

#[derive(Debug, Clone)]
pub struct CorpusStatusRequest {
    pub database_url: String,
    pub include_disabled: bool,
    pub downloaded_only: bool,
    pub parsed_only: bool,
    pub limit: Option<i64>,
    pub migrate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusStatusReport {
    pub monitored_sources: Vec<MonitoredSourceStatus>,
    pub videos: Vec<VideoStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitoredSourceStatus {
    pub id: Uuid,
    pub source_kind: SubscriptionSourceKind,
    pub source_url: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub last_checked_at: Option<Timestamp>,
    pub last_ingested_at: Option<Timestamp>,
    pub items_seen: u64,
    pub items_discovered: u64,
    pub items_indexed: u64,
    pub items_without_transcript: u64,
    pub items_failed: u64,
    pub items_filtered: u64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoStatus {
    pub id: Uuid,
    pub youtube_id: Option<String>,
    pub source_url: String,
    pub title: Option<String>,
    pub media_downloaded: bool,
    pub local_video_path: Option<PathBuf>,
    pub caption_files_downloaded: bool,
    pub parsed: bool,
    pub transcript_streams: u64,
    pub transcript_segments: u64,
    pub transcript_source_kinds: Vec<String>,
    pub subscription_names: Vec<String>,
    pub subscription_source_urls: Vec<String>,
    pub duration_seconds: Option<f64>,
    pub upload_date: Option<String>,
    pub description: Option<String>,
    pub channel: Option<String>,
    pub channel_id: Option<String>,
    pub channel_url: Option<String>,
    pub uploader: Option<String>,
    pub uploader_id: Option<String>,
    pub uploader_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_string: Option<String>,
    pub timestamp: Option<i64>,
    pub release_timestamp: Option<i64>,
    pub view_count: Option<i64>,
    pub like_count: Option<i64>,
    pub comment_count: Option<i64>,
    pub live_status: Option<String>,
    pub availability: Option<String>,
    pub age_limit: Option<i64>,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub metadata: Value,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Row counts of the whole database, across corpora.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusCounts {
    pub videos: i64,
    pub streams: i64,
    pub segments: i64,
    pub subscriptions: i64,
    pub enabled_subscriptions: i64,
    pub source_kinds: Vec<SourceKindCount>,
    pub languages: Vec<LanguageCount>,
    pub last_ingest_run: Option<LastIngestRun>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceKindCount {
    pub source_kind: SourceKind,
    pub streams: i64,
    pub segments: i64,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct LanguageCount {
    pub language: String,
    pub segments: i64,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct LastIngestRun {
    pub id: String,
    pub source_url: Option<String>,
    pub status: String,
    pub videos_indexed: i64,
    pub segments_indexed: i64,
    pub created_at: String,
}

pub async fn corpus_counts(pool: &sqlx::PgPool) -> anyhow::Result<CorpusCounts> {
    let counts = sqlx::query(
        "SELECT
           (SELECT count(*) FROM videos) AS videos,
           (SELECT count(*) FROM transcript_streams) AS streams,
           (SELECT count(*) FROM transcript_segments) AS segments,
           (SELECT count(*) FROM corpus_subscriptions) AS subscriptions,
           (SELECT count(*) FROM corpus_subscriptions WHERE enabled) AS enabled_subscriptions",
    )
    .fetch_one(pool)
    .await?;
    let source_kinds = sqlx::query(
        "SELECT st.source_kind, count(DISTINCT st.id) AS streams, count(s.id) AS segments
         FROM transcript_streams st
         LEFT JOIN transcript_segments s ON s.stream_id = st.id
         GROUP BY st.source_kind
         ORDER BY segments DESC",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| {
        Ok(SourceKindCount {
            source_kind: row.try_get::<String, _>("source_kind")?.parse()?,
            streams: row.try_get("streams")?,
            segments: row.try_get("segments")?,
        })
    })
    .collect::<anyhow::Result<Vec<_>>>()?;
    let languages = sqlx::query_as(
        "SELECT coalesce(language, 'unknown') AS language, count(*) AS segments
         FROM transcript_segments
         GROUP BY coalesce(language, 'unknown')
         ORDER BY segments DESC
         LIMIT 8",
    )
    .fetch_all(pool)
    .await?;
    let last_ingest_run = sqlx::query_as(
        "SELECT id::text AS id, source_url, status, videos_indexed, segments_indexed,
                created_at::text AS created_at
         FROM ingest_runs
         ORDER BY created_at DESC
         LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    Ok(CorpusCounts {
        videos: counts.try_get("videos")?,
        streams: counts.try_get("streams")?,
        segments: counts.try_get("segments")?,
        subscriptions: counts.try_get("subscriptions")?,
        enabled_subscriptions: counts.try_get("enabled_subscriptions")?,
        source_kinds,
        languages,
        last_ingest_run,
    })
}

pub async fn corpus_status(request: CorpusStatusRequest) -> anyhow::Result<CorpusStatusReport> {
    let pool = crate::db::connect(&request.database_url).await?;
    if request.migrate {
        crate::db::migrate(&pool).await?;
    }

    let monitored_sources = list_monitored_sources(&pool, request.include_disabled).await?;
    let videos = list_videos_with_pool(
        &pool,
        request.downloaded_only,
        request.parsed_only,
        request.limit,
        None,
    )
    .await?;

    Ok(CorpusStatusReport {
        monitored_sources,
        videos,
    })
}

pub async fn list_videos(request: ListVideosRequest) -> anyhow::Result<Vec<VideoStatus>> {
    let pool = crate::db::connect(&request.database_url).await?;
    if request.migrate {
        crate::db::migrate(&pool).await?;
    }
    list_videos_with_pool(
        &pool,
        request.downloaded_only,
        request.parsed_only,
        request.limit,
        None,
    )
    .await
}

pub async fn find_video_by_source_url(
    pool: &sqlx::PgPool,
    source_url: &str,
) -> anyhow::Result<Option<VideoStatus>> {
    Ok(
        list_videos_with_pool(pool, false, false, Some(1), Some(source_url))
            .await?
            .into_iter()
            .next(),
    )
}

pub async fn list_monitored_sources(
    pool: &sqlx::PgPool,
    include_disabled: bool,
) -> anyhow::Result<Vec<MonitoredSourceStatus>> {
    let rows = sqlx::query(
        "SELECT s.id, s.source_kind, s.source_url, s.name, s.enabled,
                s.last_checked_at, s.last_ingested_at, s.created_at, s.updated_at,
                count(i.id)::bigint AS items_seen,
                count(i.id) FILTER (WHERE i.status = 'discovered')::bigint AS items_discovered,
                count(i.id) FILTER (WHERE i.status = 'indexed')::bigint AS items_indexed,
                count(i.id) FILTER (WHERE i.status = 'no_transcript')::bigint AS items_without_transcript,
                count(i.id) FILTER (WHERE i.status = 'failed')::bigint AS items_failed,
                count(i.id) FILTER (WHERE i.status = 'filtered')::bigint AS items_filtered
         FROM corpus_subscriptions s
         LEFT JOIN corpus_subscription_items i ON i.subscription_id = s.id
         WHERE ($1::boolean OR s.enabled)
         GROUP BY s.id, s.source_kind, s.source_url, s.name, s.enabled,
                  s.last_checked_at, s.last_ingested_at, s.created_at, s.updated_at
         ORDER BY s.created_at, s.source_url",
    )
    .bind(include_disabled)
    .fetch_all(pool)
    .await?;

    rows.into_iter()
        .map(|row| {
            let source_kind: String = row.try_get("source_kind")?;
            Ok(MonitoredSourceStatus {
                id: row.try_get("id")?,
                source_kind: SubscriptionSourceKind::parse(&source_kind)?,
                source_url: row.try_get("source_url")?,
                name: row.try_get("name")?,
                enabled: row.try_get("enabled")?,
                last_checked_at: crate::db_time::get_ts(&row, "last_checked_at")?,
                last_ingested_at: crate::db_time::get_ts(&row, "last_ingested_at")?,
                items_seen: row_count(&row, "items_seen")?,
                items_discovered: row_count(&row, "items_discovered")?,
                items_indexed: row_count(&row, "items_indexed")?,
                items_without_transcript: row_count(&row, "items_without_transcript")?,
                items_failed: row_count(&row, "items_failed")?,
                items_filtered: row_count(&row, "items_filtered")?,
                created_at: crate::db_time::get_ts(&row, "created_at")?,
                updated_at: crate::db_time::get_ts(&row, "updated_at")?,
            })
        })
        .collect()
}

async fn list_videos_with_pool(
    pool: &sqlx::PgPool,
    downloaded_only: bool,
    parsed_only: bool,
    limit: Option<i64>,
    source_url: Option<&str>,
) -> anyhow::Result<Vec<VideoStatus>> {
    // The page is chosen first; transcripts and sources are only counted for its videos.
    let rows = sqlx::query(
        "WITH page AS (
           SELECT v.* FROM videos v
           WHERE ($1::boolean = false OR v.local_video_path IS NOT NULL)
             AND (
               $2::boolean = false
               OR EXISTS (
                 SELECT 1 FROM transcript_segments parsed
                 WHERE parsed.video_id = v.id
               )
             )
             AND ($4::text IS NULL OR v.source_url = $4)
           ORDER BY v.updated_at DESC, v.source_url
           LIMIT $3
         )
         SELECT v.id, v.youtube_id, v.source_url, v.title, v.local_video_path,
                v.duration_seconds, v.upload_date, v.created_at, v.updated_at,
                v.description, v.channel, v.channel_id, v.channel_url,
                v.uploader, v.uploader_id, v.uploader_url, v.thumbnail_url,
                v.duration_string, v.timestamp, v.release_timestamp, v.view_count,
                v.like_count, v.comment_count, v.live_status, v.availability,
                v.age_limit, v.categories, v.tags, v.metadata,
                streams.transcript_streams, streams.transcript_segments,
                streams.transcript_files, streams.transcript_source_kinds,
                sources.subscription_names, sources.subscription_source_urls
         FROM page v
         CROSS JOIN LATERAL (
           SELECT count(*)::bigint AS transcript_streams,
                  coalesce(sum((
                    SELECT count(*) FROM transcript_segments ts WHERE ts.stream_id = st.id
                  )), 0)::bigint AS transcript_segments,
                  count(st.source_path)::bigint AS transcript_files,
                  coalesce(jsonb_agg(DISTINCT st.source_kind), '[]'::jsonb)
                    AS transcript_source_kinds
           FROM transcript_streams st
           WHERE st.video_id = v.id
         ) streams
         CROSS JOIN LATERAL (
           SELECT coalesce(
                    jsonb_agg(DISTINCT s.name) FILTER (WHERE s.name IS NOT NULL), '[]'::jsonb
                  ) AS subscription_names,
                  coalesce(jsonb_agg(DISTINCT s.source_url), '[]'::jsonb)
                    AS subscription_source_urls
           FROM corpus_subscription_items i
           JOIN corpus_subscriptions s ON s.id = i.subscription_id
           WHERE i.source_url = v.source_url
              OR (v.youtube_id IS NOT NULL AND i.youtube_id = v.youtube_id)
         ) sources
         ORDER BY v.updated_at DESC, v.source_url",
    )
    .bind(downloaded_only)
    .bind(parsed_only)
    .bind(limit)
    .bind(source_url)
    .fetch_all(pool)
    .await?;

    rows.into_iter()
        .map(|row| {
            let local_video_path: Option<String> = row.try_get("local_video_path")?;
            let transcript_streams = row_count(&row, "transcript_streams")?;
            let transcript_segments = row_count(&row, "transcript_segments")?;
            let transcript_files = row_count(&row, "transcript_files")?;
            let transcript_source_kinds: Json<Vec<String>> =
                row.try_get("transcript_source_kinds")?;
            let subscription_names: Json<Vec<String>> = row.try_get("subscription_names")?;
            let subscription_source_urls: Json<Vec<String>> =
                row.try_get("subscription_source_urls")?;
            let categories: Vec<String> = row.try_get("categories")?;
            let tags: Vec<String> = row.try_get("tags")?;
            let metadata: Json<Value> = row.try_get("metadata")?;
            Ok(VideoStatus {
                id: row.try_get("id")?,
                youtube_id: row.try_get("youtube_id")?,
                source_url: row.try_get("source_url")?,
                title: row.try_get("title")?,
                media_downloaded: local_video_path.is_some(),
                local_video_path: local_video_path.map(PathBuf::from),
                caption_files_downloaded: transcript_files > 0,
                parsed: transcript_segments > 0,
                transcript_streams,
                transcript_segments,
                transcript_source_kinds: transcript_source_kinds.0,
                subscription_names: subscription_names.0,
                subscription_source_urls: subscription_source_urls.0,
                duration_seconds: row.try_get("duration_seconds")?,
                upload_date: row.try_get("upload_date")?,
                description: row.try_get("description")?,
                channel: row.try_get("channel")?,
                channel_id: row.try_get("channel_id")?,
                channel_url: row.try_get("channel_url")?,
                uploader: row.try_get("uploader")?,
                uploader_id: row.try_get("uploader_id")?,
                uploader_url: row.try_get("uploader_url")?,
                thumbnail_url: row.try_get("thumbnail_url")?,
                duration_string: row.try_get("duration_string")?,
                timestamp: row.try_get("timestamp")?,
                release_timestamp: row.try_get("release_timestamp")?,
                view_count: row.try_get("view_count")?,
                like_count: row.try_get("like_count")?,
                comment_count: row.try_get("comment_count")?,
                live_status: row.try_get("live_status")?,
                availability: row.try_get("availability")?,
                age_limit: row.try_get("age_limit")?,
                categories,
                tags,
                metadata: metadata.0,
                created_at: crate::db_time::get_ts(&row, "created_at")?,
                updated_at: crate::db_time::get_ts(&row, "updated_at")?,
            })
        })
        .collect()
}

fn row_count(row: &sqlx::postgres::PgRow, name: &str) -> anyhow::Result<u64> {
    let value: i64 = row.try_get(name)?;
    Ok(value as u64)
}
