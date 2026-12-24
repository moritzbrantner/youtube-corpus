use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use crate::annotations::{AnnotationSourceKind, CreateAnnotationRequest, ResearchAnnotation};
use crate::api_types::SearchTranscriptsInput;
use crate::evaluation::{EvaluationCase, EvaluationRunReport, RecordJudgmentRequest};
use crate::search::{OcrCoverage, SearchReport, SearchRequest};
use crate::transcript_quality::TranscriptQualitySummary;

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route(
            "/api/corpora/{corpus_id}/transcript-quality",
            get(list_quality),
        )
        .route(
            "/api/corpora/{corpus_id}/transcript-quality/refresh",
            post(refresh_quality),
        )
        .route(
            "/api/corpora/{corpus_id}/preferred-search",
            post(preferred_search),
        )
        .route(
            "/api/corpora/{corpus_id}/annotations",
            get(list_annotations).post(create_annotation),
        )
        .route(
            "/api/corpora/{corpus_id}/evaluation/cases",
            get(list_evaluation_cases),
        )
        .route(
            "/api/corpora/{corpus_id}/evaluation/judgments",
            post(record_evaluation_judgment),
        )
        .route(
            "/api/corpora/{corpus_id}/evaluation/run",
            post(run_evaluation),
        )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnnotationListInput {
    kind: Option<String>,
    video_id: Option<Uuid>,
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateAnnotationInput {
    video_id: Uuid,
    stream_id: Option<Uuid>,
    segment_id: Option<Uuid>,
    kind: String,
    start_seconds: Option<f64>,
    end_seconds: Option<f64>,
    label: Option<String>,
    text: Option<String>,
    #[serde(default)]
    payload: Value,
    source_kind: Option<AnnotationSourceKind>,
    processor: Option<String>,
    processor_version: Option<String>,
    #[serde(default)]
    processing_config: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordJudgmentInput {
    query: String,
    mode: crate::config::SearchMode,
    top_k: i64,
    video_id: Option<Uuid>,
    segment_id: Option<Uuid>,
    #[serde(default)]
    visual_text_track_id: Option<Uuid>,
    source_url: Option<String>,
    start_seconds: Option<f64>,
    end_seconds: Option<f64>,
    relevance: Option<u8>,
    notes: Option<String>,
}

async fn list_quality(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<Vec<TranscriptQualitySummary>>, ApiError> {
    let pool = state.pool().await?;
    crate::transcript_quality::list_corpus_quality(&pool, corpus_id)
        .await
        .map(Json)
        .map_err(map_domain_error)
}

async fn refresh_quality(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<Vec<TranscriptQualitySummary>>, ApiError> {
    let pool = state.pool().await?;
    crate::transcript_quality::refresh_corpus_quality(&pool, corpus_id)
        .await
        .map(Json)
        .map_err(map_domain_error)
}

async fn preferred_search(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Json(input): Json<SearchTranscriptsInput>,
) -> Result<Json<SearchReport>, ApiError> {
    if input.query.trim().is_empty() {
        return Err(ApiError::bad_request("query is required."));
    }
    if input.top_k <= 0 {
        return Err(ApiError::bad_request("topK must be positive."));
    }
    let pool = state.pool().await?;
    let allowed_video_ids = crate::corpora::corpus_video_ids(&pool, corpus_id)
        .await
        .map_err(map_domain_error)?;
    let preferred_stream_ids = crate::transcript_quality::preferred_stream_ids(&pool)
        .await
        .map_err(ApiError::internal)?;
    let requested_top_k = input.top_k;
    let candidate_top_k = requested_top_k.saturating_mul(20).clamp(100, 1000);
    let mut report = crate::search::search_corpus(SearchRequest {
        database_url: state.database_url()?,
        query: input.query,
        top_k: candidate_top_k,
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
        corpus_id: Some(corpus_id),
        speaker_label: None,
    })
    .await
    .map_err(ApiError::internal)?;
    report.ocr_coverage = Some(ocr_coverage(&pool, &allowed_video_ids).await?);
    report.results.retain(|result| {
        allowed_video_ids.contains(&result.video_id)
            && (result.source_kind == "visual_ocr"
                || preferred_stream_ids.contains(&result.stream_id))
    });
    report
        .results
        .truncate(usize::try_from(requested_top_k).unwrap_or(usize::MAX));
    Ok(Json(report))
}

/// A missing OCR processing run is unknown coverage, never a negative finding.
async fn ocr_coverage(
    pool: &sqlx::PgPool,
    video_ids: &std::collections::HashSet<Uuid>,
) -> Result<OcrCoverage, ApiError> {
    crate::search::corpus_ocr_coverage(pool, video_ids)
        .await
        .map_err(ApiError::internal)
}

async fn list_annotations(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Query(input): Query<AnnotationListInput>,
) -> Result<Json<Vec<ResearchAnnotation>>, ApiError> {
    let pool = state.pool().await?;
    crate::annotations::list_annotations(
        &pool,
        corpus_id,
        input.kind.as_deref(),
        input.video_id,
        input.limit.unwrap_or(100),
    )
    .await
    .map(Json)
    .map_err(map_domain_error)
}

async fn create_annotation(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Json(input): Json<CreateAnnotationInput>,
) -> Result<(StatusCode, Json<ResearchAnnotation>), ApiError> {
    let pool = state.pool().await?;
    let annotation = crate::annotations::create_annotation(
        &pool,
        CreateAnnotationRequest {
            corpus_id,
            video_id: input.video_id,
            stream_id: input.stream_id,
            segment_id: input.segment_id,
            kind: input.kind,
            start_seconds: input.start_seconds,
            end_seconds: input.end_seconds,
            label: input.label,
            text: input.text,
            payload: input.payload,
            source_kind: input.source_kind.unwrap_or(AnnotationSourceKind::User),
            processor: input.processor,
            processor_version: input.processor_version,
            processing_config: input.processing_config,
        },
    )
    .await
    .map_err(map_domain_error)?;
    Ok((StatusCode::CREATED, Json(annotation)))
}

async fn list_evaluation_cases(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<Vec<EvaluationCase>>, ApiError> {
    let pool = state.pool().await?;
    crate::evaluation::list_cases(&pool, corpus_id)
        .await
        .map(Json)
        .map_err(map_domain_error)
}

async fn record_evaluation_judgment(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Json(input): Json<RecordJudgmentInput>,
) -> Result<(StatusCode, Json<EvaluationCase>), ApiError> {
    let pool = state.pool().await?;
    let case = crate::evaluation::record_judgment(
        &pool,
        RecordJudgmentRequest {
            corpus_id,
            query: input.query,
            mode: input.mode,
            top_k: input.top_k,
            video_id: input.video_id,
            segment_id: input.segment_id,
            visual_text_track_id: input.visual_text_track_id,
            source_url: input.source_url,
            start_seconds: input.start_seconds,
            end_seconds: input.end_seconds,
            relevance: input.relevance.unwrap_or(1),
            notes: input.notes,
        },
    )
    .await
    .map_err(map_domain_error)?;
    Ok((StatusCode::CREATED, Json(case)))
}

async fn run_evaluation(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<EvaluationRunReport>, ApiError> {
    let pool = state.pool().await?;
    crate::evaluation::run_evaluation(&pool, &state.database_url()?, corpus_id)
        .await
        .map(Json)
        .map_err(map_domain_error)
}

fn map_domain_error(error: anyhow::Error) -> ApiError {
    let message = error.to_string();
    if message.contains("required")
        || message.contains("must")
        || message.contains("not part")
        || message.contains("not found")
        || message.contains("no retrieval evaluation")
        || message.contains("none contain relevance")
    {
        ApiError::bad_request(message)
    } else {
        ApiError::internal(error)
    }
}
