//! The passages around one stored transcript segment or on-screen text track.

use serde::Serialize;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::config::SourceKind;
use crate::search::SearchResult;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptContextReport {
    #[serde(rename = "match")]
    pub match_segment: SearchResult,
    pub segments: Vec<TranscriptContextSegment>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptContextSegment {
    pub segment_id: Uuid,
    pub video_id: Uuid,
    pub stream_id: Uuid,
    pub segment_index: i64,
    pub source_kind: SourceKind,
    pub language: Option<String>,
    pub start_seconds: Option<f64>,
    pub end_seconds: Option<f64>,
    pub text: String,
    pub is_match: bool,
}

/// The passage `id` with up to `before` and `after` neighbours of its stream or OCR run;
/// `None` when neither a transcript segment nor an on-screen text track has this id.
pub async fn load(
    pool: &PgPool,
    id: Uuid,
    before: i64,
    after: i64,
) -> anyhow::Result<Option<TranscriptContextReport>> {
    match spoken_context(pool, id, before, after).await? {
        Some(report) => Ok(Some(report)),
        None => visual_text_context(pool, id, before, after).await,
    }
}

async fn spoken_context(
    pool: &PgPool,
    segment_id: Uuid,
    before: i64,
    after: i64,
) -> anyhow::Result<Option<TranscriptContextReport>> {
    let Some(row) = sqlx::query(
        "SELECT s.id, s.video_id, s.stream_id, st.source_kind, s.language,
                s.segment_index, s.start_seconds, s.end_seconds, s.text,
                v.source_url, v.title
         FROM transcript_segments s
         JOIN transcript_streams st ON st.id = s.stream_id
         JOIN videos v ON v.id = s.video_id
         WHERE s.id = $1",
    )
    .bind(segment_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    let segment_index: i64 = row.try_get("segment_index")?;
    let match_segment = unscored_match(&row, row.try_get("source_kind")?)?;

    let segments = sqlx::query(
        "SELECT s.id, s.video_id, s.stream_id, st.source_kind, s.language,
                s.segment_index, s.start_seconds, s.end_seconds, s.text
         FROM transcript_segments s
         JOIN transcript_streams st ON st.id = s.stream_id
         WHERE s.stream_id = $1
           AND s.segment_index BETWEEN $2 AND $3
         ORDER BY s.segment_index ASC",
    )
    .bind(match_segment.stream_id)
    .bind(segment_index.saturating_sub(before).max(0))
    .bind(segment_index.saturating_add(after))
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| {
        let source_kind = row.try_get::<String, _>("source_kind")?.parse()?;
        context_segment(row, segment_id, row.try_get("segment_index")?, source_kind)
    })
    .collect::<anyhow::Result<Vec<_>>>()?;

    Ok(Some(TranscriptContextReport {
        match_segment,
        segments,
    }))
}

/// On-screen text tracks have no stored index; their position in the OCR run is the index.
async fn visual_text_context(
    pool: &PgPool,
    track_id: Uuid,
    before: i64,
    after: i64,
) -> anyhow::Result<Option<TranscriptContextReport>> {
    let Some(row) = sqlx::query(
        "SELECT t.id, t.video_id, t.run_id AS stream_id, t.language,
                t.start_seconds, t.end_seconds, t.text, v.source_url, v.title
         FROM visual_text_tracks t
         JOIN videos v ON v.id = t.video_id
         WHERE t.id = $1",
    )
    .bind(track_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    let mut match_segment = unscored_match(&row, SourceKind::VisualOcr.as_str().to_string())?;

    let rows = sqlx::query(
        "SELECT t.id, t.video_id, t.run_id AS stream_id, t.language,
                t.start_seconds, t.end_seconds, t.text
         FROM visual_text_tracks t
         WHERE t.run_id = $1
         ORDER BY t.start_seconds NULLS LAST, t.track_key, t.id",
    )
    .bind(match_segment.stream_id)
    .fetch_all(pool)
    .await?;
    let match_index = rows
        .iter()
        .position(|row| row.try_get::<Uuid, _>("id").ok() == Some(track_id))
        .ok_or_else(|| anyhow::anyhow!("visual OCR match disappeared during context lookup"))?;
    let start = match_index.saturating_sub(usize::try_from(before).unwrap_or_default());
    let end = match_index
        .saturating_add(usize::try_from(after).unwrap_or_default())
        .min(rows.len() - 1);
    let segments = (start..=end)
        .map(|index| {
            context_segment(
                &rows[index],
                track_id,
                i64::try_from(index)?,
                SourceKind::VisualOcr,
            )
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    // Same producer/run/observation/scene provenance as the search response.
    crate::search::attach_ocr_evidence(pool, std::slice::from_mut(&mut match_segment)).await?;
    Ok(Some(TranscriptContextReport {
        match_segment,
        segments,
    }))
}

/// The looked-up passage in the shape of a search hit; nothing was ranked, so scores are 0.
fn unscored_match(
    row: &sqlx::postgres::PgRow,
    source_kind: String,
) -> Result<SearchResult, sqlx::Error> {
    Ok(SearchResult {
        segment_id: row.try_get("id")?,
        video_id: row.try_get("video_id")?,
        stream_id: row.try_get("stream_id")?,
        source_kind,
        language: row.try_get("language")?,
        start_seconds: row.try_get("start_seconds")?,
        end_seconds: row.try_get("end_seconds")?,
        text: row.try_get("text")?,
        source_url: row.try_get("source_url")?,
        title: row.try_get("title")?,
        score: 0.0,
        fts_score: 0.0,
        semantic_score: 0.0,
        ocr_evidence: None,
        translation: None,
        citation: None,
    })
}

fn context_segment(
    row: &sqlx::postgres::PgRow,
    match_id: Uuid,
    segment_index: i64,
    source_kind: SourceKind,
) -> anyhow::Result<TranscriptContextSegment> {
    let segment_id: Uuid = row.try_get("id")?;
    Ok(TranscriptContextSegment {
        segment_id,
        video_id: row.try_get("video_id")?,
        stream_id: row.try_get("stream_id")?,
        segment_index,
        source_kind,
        language: row.try_get("language")?,
        start_seconds: row.try_get("start_seconds")?,
        end_seconds: row.try_get("end_seconds")?,
        text: row.try_get("text")?,
        is_match: segment_id == match_id,
    })
}
