//! Postgres side of transcript triage (#193): loads indexed streams, caches per-stream views
//! and fingerprints by [`TriageStream::cache_key`], reads SponsorBlock masks when stored, and
//! selects passages. Original segments are only read, never written.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::transcript_triage::{
    fingerprint_stream, select_passages, triage_streams, MaskInterval, SelectOptions,
    SelectedPassage, StreamFingerprints, StreamProducer, TriageConfig, TriageSegment, TriageStream,
    TRIAGE_REPRESENTATION,
};

#[derive(Debug, Clone)]
pub struct TriageSelectRequest {
    pub query: String,
    /// Videos to triage; `None` means every video (or every video of `corpus_id`).
    pub video_ids: Option<Vec<Uuid>>,
    pub corpus_id: Option<Uuid>,
    pub config: TriageConfig,
    pub select: SelectOptions,
    /// Ignore cached views and fingerprints and rebuild them (reprocessing path).
    pub recompute: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageSelectReport {
    pub representation: String,
    pub query: String,
    pub streams: usize,
    pub streams_recomputed: usize,
    pub segments: usize,
    pub candidates: usize,
    pub duplicate_groups: usize,
    pub masked_videos: usize,
    pub passages: Vec<SelectedPassage>,
}

pub async fn select_from_corpus(
    pool: &PgPool,
    request: &TriageSelectRequest,
) -> anyhow::Result<TriageSelectReport> {
    let video_ids = resolve_videos(pool, request).await?;
    let streams = load_streams(pool, &video_ids).await?;
    let mut streams_recomputed = 0;
    let mut pairs = Vec::with_capacity(streams.len());
    for stream in streams {
        let (fingerprints, recomputed) =
            cached_fingerprints(pool, &stream, &request.config, request.recompute).await?;
        streams_recomputed += usize::from(recomputed);
        pairs.push((stream, fingerprints));
    }
    let masks = if request.config.use_masks {
        load_masks(pool, &video_ids).await?
    } else {
        HashMap::new()
    };
    let triage = triage_streams(&pairs, &masks, &request.config)?;
    let passages = select_passages(&triage, &request.query, &request.select)?;
    Ok(TriageSelectReport {
        representation: TRIAGE_REPRESENTATION.to_string(),
        query: request.query.clone(),
        streams: pairs.len(),
        streams_recomputed,
        segments: triage.segments.len(),
        candidates: triage.candidates().count(),
        duplicate_groups: triage.groups.len(),
        masked_videos: masks.len(),
        passages,
    })
}

async fn resolve_videos(pool: &PgPool, request: &TriageSelectRequest) -> anyhow::Result<Vec<Uuid>> {
    let ids = match (&request.video_ids, request.corpus_id) {
        (Some(ids), None) => ids.clone(),
        (Some(ids), Some(corpus_id)) => {
            sqlx::query_scalar(
                "SELECT video_id FROM corpus_video_memberships
                 WHERE corpus_id = $1 AND video_id = ANY($2) ORDER BY video_id",
            )
            .bind(corpus_id)
            .bind(ids)
            .fetch_all(pool)
            .await?
        }
        (None, Some(corpus_id)) => {
            sqlx::query_scalar(
                "SELECT video_id FROM corpus_video_memberships
                 WHERE corpus_id = $1 ORDER BY video_id",
            )
            .bind(corpus_id)
            .fetch_all(pool)
            .await?
        }
        (None, None) => {
            sqlx::query_scalar("SELECT id FROM videos ORDER BY id")
                .fetch_all(pool)
                .await?
        }
    };
    Ok(ids)
}

/// Indexed streams of the videos with their segments, in a stable order.
pub async fn load_streams(pool: &PgPool, video_ids: &[Uuid]) -> anyhow::Result<Vec<TriageStream>> {
    let rows = sqlx::query(
        "SELECT s.id, s.video_id, v.channel_id, s.language, s.source_kind, s.processor,
                s.processor_version, s.processor_revision, s.processing_revision
         FROM transcript_streams s
         JOIN videos v ON v.id = s.video_id
         WHERE s.video_id = ANY($1)
           AND EXISTS (SELECT 1 FROM transcript_segments t WHERE t.stream_id = s.id)
         ORDER BY v.upload_date NULLS LAST, s.video_id, s.source_kind, s.language NULLS LAST, s.id",
    )
    .bind(video_ids)
    .fetch_all(pool)
    .await?;
    let mut streams = Vec::with_capacity(rows.len());
    for row in rows {
        let stream_id: Uuid = row.try_get("id")?;
        let video_id: Uuid = row.try_get("video_id")?;
        let segments = sqlx::query(
            "SELECT id, segment_index, start_seconds, end_seconds, text
             FROM transcript_segments WHERE stream_id = $1 ORDER BY segment_index",
        )
        .bind(stream_id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|segment| {
            Ok(TriageSegment {
                segment_id: segment.try_get::<Uuid, _>("id")?.to_string(),
                segment_index: segment.try_get("segment_index")?,
                start_seconds: segment.try_get("start_seconds")?,
                end_seconds: segment.try_get("end_seconds")?,
                text: segment.try_get("text")?,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
        streams.push(TriageStream {
            stream_id: stream_id.to_string(),
            video_id: video_id.to_string(),
            channel_id: row.try_get("channel_id")?,
            language: row.try_get("language")?,
            producer: StreamProducer {
                source_kind: row.try_get("source_kind")?,
                processor: row.try_get("processor")?,
                processor_version: row.try_get("processor_version")?,
                processor_revision: row.try_get("processor_revision")?,
                processing_revision: row.try_get("processing_revision")?,
            },
            segments,
        });
    }
    Ok(streams)
}

/// Cached fingerprints of a stream, rebuilt and stored when the cache key changed or
/// `recompute` is set. Returns whether they were rebuilt.
pub async fn cached_fingerprints(
    pool: &PgPool,
    stream: &TriageStream,
    config: &TriageConfig,
    recompute: bool,
) -> anyhow::Result<(StreamFingerprints, bool)> {
    let stream_id: Uuid = stream.stream_id.parse()?;
    let cache_key = stream.cache_key(config);
    if !recompute {
        let cached = sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT segments FROM transcript_triage_views
             WHERE stream_id = $1 AND cache_key = $2",
        )
        .bind(stream_id)
        .bind(&cache_key)
        .fetch_optional(pool)
        .await?;
        if let Some(segments) = cached {
            if let Ok(segments) = serde_json::from_value(segments) {
                return Ok((
                    StreamFingerprints {
                        cache_key,
                        segments,
                    },
                    false,
                ));
            }
        }
    }
    let fingerprints = fingerprint_stream(stream, config)?;
    sqlx::query(
        "INSERT INTO transcript_triage_views
           (stream_id, cache_key, representation, config, producer, source_sha256, segments)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (stream_id) DO UPDATE SET
           cache_key = EXCLUDED.cache_key,
           representation = EXCLUDED.representation,
           config = EXCLUDED.config,
           producer = EXCLUDED.producer,
           source_sha256 = EXCLUDED.source_sha256,
           segments = EXCLUDED.segments,
           computed_at = now()",
    )
    .bind(stream_id)
    .bind(&fingerprints.cache_key)
    .bind(TRIAGE_REPRESENTATION)
    .bind(config.view_fingerprint_config())
    .bind(serde_json::to_value(&stream.producer)?)
    .bind(stream.source_sha256())
    .bind(serde_json::to_value(&fingerprints.segments)?)
    .execute(pool)
    .await?;
    Ok((fingerprints, true))
}

/// Masks from each video's latest stored SponsorBlock snapshot; videos without one are absent.
pub async fn load_masks(
    pool: &PgPool,
    video_ids: &[Uuid],
) -> anyhow::Result<HashMap<String, Vec<MaskInterval>>> {
    let mut masks = HashMap::new();
    for video_id in video_ids {
        if let Some((snapshot_id, snapshot)) =
            crate::sponsorblock::latest_sponsorblock_snapshot(pool, *video_id).await?
        {
            let source = format!("sponsorblock:{snapshot_id}");
            masks.insert(
                video_id.to_string(),
                snapshot
                    .segments
                    .into_iter()
                    .map(|segment| MaskInterval {
                        category: segment.category,
                        start_seconds: segment.start_seconds,
                        end_seconds: segment.end_seconds,
                        source: Some(source.clone()),
                    })
                    .collect(),
            );
        }
    }
    Ok(masks)
}
