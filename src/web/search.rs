//! Transcript search and the passages around a hit.

use axum::extract::{Path as AxumPath, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use crate::config::{SearchMode, SourceKind};
use crate::search::{SearchModality, SearchReport, SearchRequest};
use crate::transcript_context::TranscriptContextReport;
use crate::transcript_quality::PreferredScope;

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route("/api/corpora/{corpus_id}/search", post(search_corpus))
        .route("/api/search", post(search_transcripts))
        .route("/api/transcript-context", post(transcript_context))
        .route(
            "/api/corpora/{corpus_id}/preferred-search",
            post(preferred_search),
        )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchTranscriptsInput {
    query: String,
    mode: SearchMode,
    top_k: i64,
    source_kind: Option<SourceKind>,
    modality: Option<SearchModality>,
    video_id: Option<Uuid>,
    language: Option<String>,
    transcript_start_min: Option<f64>,
    transcript_start_max: Option<f64>,
    upload_date_from: Option<String>,
    upload_date_to: Option<String>,
    duration_min: Option<f64>,
    duration_max: Option<f64>,
    channel_query: Option<String>,
    title_query: Option<String>,
    category_query: Option<String>,
    tag_query: Option<String>,
    metadata_query: Option<String>,
    view_count_min: Option<i64>,
    view_count_max: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptContextInput {
    segment_id: String,
    before: Option<i64>,
    after: Option<i64>,
}

impl SearchTranscriptsInput {
    fn validate(&self) -> Result<(), ApiError> {
        if self.query.trim().is_empty() {
            return Err(ApiError::bad_request("query is required."));
        }
        if self.top_k <= 0 {
            return Err(ApiError::bad_request("topK must be positive."));
        }
        Ok(())
    }

    fn into_request(self, database_url: String, corpus_id: Option<Uuid>) -> SearchRequest {
        SearchRequest {
            database_url,
            query: self.query,
            top_k: self.top_k,
            mode: self.mode,
            source_kind: self.source_kind,
            modality: self.modality,
            video_id: self.video_id,
            language: self.language,
            transcript_start_min: self.transcript_start_min,
            transcript_start_max: self.transcript_start_max,
            upload_date_from: self.upload_date_from,
            upload_date_to: self.upload_date_to,
            duration_min: self.duration_min,
            duration_max: self.duration_max,
            channel_query: self.channel_query,
            title_query: self.title_query,
            category_query: self.category_query,
            tag_query: self.tag_query,
            metadata_query: self.metadata_query,
            view_count_min: self.view_count_min,
            view_count_max: self.view_count_max,
            youtube_id: None,
            corpus_id,
            speaker_label: None,
        }
    }
}

async fn search_transcripts(
    State(state): State<WebContext>,
    Json(input): Json<SearchTranscriptsInput>,
) -> Result<Json<SearchReport>, ApiError> {
    let database_url = state.database_url()?;
    input.validate()?;

    let request = input.into_request(database_url, None);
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
    crate::search::search_corpus(request)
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

    crate::transcript_context::load(&pool, segment_id, before, after)
        .await
        .map_err(ApiError::internal)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Segment not found."))
}

async fn search_corpus(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Json(input): Json<SearchTranscriptsInput>,
) -> Result<Json<SearchReport>, ApiError> {
    input.validate()?;
    let pool = state.pool().await?;
    let video_ids = crate::corpora::corpus_video_ids(&pool, corpus_id)
        .await
        .map_err(ApiError::corpus)?;
    let request = input.into_request(state.database_url()?, Some(corpus_id));
    let mut report = crate::search::search_corpus(request)
        .await
        .map_err(ApiError::internal)?;
    // Without coverage an empty visible-text result would read as a confirmed negative.
    report.ocr_coverage = Some(
        crate::search::corpus_ocr_coverage(&pool, &video_ids)
            .await
            .map_err(ApiError::internal)?,
    );
    Ok(Json(report))
}

/// Like [`search_corpus`], limited to each video's preferred transcript.
async fn preferred_search(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Json(input): Json<SearchTranscriptsInput>,
) -> Result<Json<SearchReport>, ApiError> {
    input.validate()?;
    let pool = state.pool().await?;
    let scope = PreferredScope::load(&pool, corpus_id)
        .await
        .map_err(super::quality::map_domain_error)?;
    let top_k = input.top_k;
    let mut request = input.into_request(state.database_url()?, Some(corpus_id));
    request.top_k = PreferredScope::candidates(top_k);
    let mut report = crate::search::search_corpus(request)
        .await
        .map_err(ApiError::internal)?;
    report.ocr_coverage = Some(
        crate::search::corpus_ocr_coverage(&pool, &scope.video_ids)
            .await
            .map_err(ApiError::internal)?,
    );
    report.results = scope.keep(report.results, top_k);
    Ok(Json(report))
}
