//! Detector profiles, a video's effective plan, its runs and attempts, and reprocessing.

use std::path::PathBuf;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use super::sources::normalized_languages;
use crate::detectors::{
    CorpusDetectorProfiles, DetectorSetting, PlanRunReport, PlanRunRequest, ScopeKind,
    VideoDetectorPlan,
};
use crate::reprocessing::{ReprocessReport, ReprocessRequest, ReprocessStage};

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route(
            "/api/corpora/{corpus_id}/detector-profiles",
            get(get_detector_profiles),
        )
        .route(
            "/api/corpora/{corpus_id}/detector-profiles/corpus",
            put(set_corpus_detectors),
        )
        .route(
            "/api/corpora/{corpus_id}/detector-profiles/sources/{source_id}",
            put(set_source_detectors),
        )
        .route(
            "/api/corpora/{corpus_id}/videos/{video_id}/detector-overrides",
            put(set_video_detectors),
        )
        .route(
            "/api/corpora/{corpus_id}/videos/{video_id}/detector-plan",
            get(get_video_plan),
        )
        .route(
            "/api/corpora/{corpus_id}/videos/{video_id}/processing-status",
            get(get_processing_status),
        )
        .route(
            "/api/corpora/{corpus_id}/videos/{video_id}/detector-plan/run",
            post(run_video_plan),
        )
        .route(
            "/api/corpora/{corpus_id}/detector-attempts",
            get(list_detector_attempts),
        )
        .route(
            "/api/corpora/{corpus_id}/detector-attempts/{attempt_id}",
            get(get_detector_attempt),
        )
        .route(
            "/api/corpora/{corpus_id}/videos/{video_id}/reprocess",
            post(reprocess_video),
        )
}

#[derive(Debug, Deserialize)]
struct DetectorSettingsInput {
    settings: Vec<DetectorSetting>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunPlanInput {
    detectors: Option<Vec<String>>,
    refresh: Option<bool>,
    work_dir: Option<String>,
    keep_media: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReprocessVideoInput {
    stage: ReprocessStage,
    work_dir: Option<String>,
    caption_languages: Option<Vec<String>>,
    transcriber_command: Option<String>,
    transcriber_args: Option<Vec<String>>,
    transcriber_timeout_seconds: Option<u64>,
}

async fn get_detector_profiles(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<CorpusDetectorProfiles>, ApiError> {
    let pool = state.pool().await?;
    crate::detectors::corpus_profiles(&pool, corpus_id)
        .await
        .map(Json)
        .map_err(ApiError::from)
}

async fn set_scope(
    state: &WebContext,
    corpus_id: Uuid,
    scope: ScopeKind,
    scope_id: Uuid,
    settings: &[DetectorSetting],
) -> Result<StatusCode, ApiError> {
    let pool = state.pool().await?;
    crate::detectors::set_scope_settings(&pool, corpus_id, scope, scope_id, settings)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_corpus_detectors(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Json(input): Json<DetectorSettingsInput>,
) -> Result<StatusCode, ApiError> {
    set_scope(
        &state,
        corpus_id,
        ScopeKind::Corpus,
        corpus_id,
        &input.settings,
    )
    .await
}

async fn set_source_detectors(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id)): AxumPath<(Uuid, Uuid)>,
    Json(input): Json<DetectorSettingsInput>,
) -> Result<StatusCode, ApiError> {
    set_scope(
        &state,
        corpus_id,
        ScopeKind::Source,
        source_id,
        &input.settings,
    )
    .await
}

async fn set_video_detectors(
    State(state): State<WebContext>,
    AxumPath((corpus_id, video_id)): AxumPath<(Uuid, Uuid)>,
    Json(input): Json<DetectorSettingsInput>,
) -> Result<StatusCode, ApiError> {
    set_scope(
        &state,
        corpus_id,
        ScopeKind::Video,
        video_id,
        &input.settings,
    )
    .await
}

async fn get_video_plan(
    State(state): State<WebContext>,
    AxumPath((corpus_id, video_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<VideoDetectorPlan>, ApiError> {
    let pool = state.pool().await?;
    crate::detectors::video_plan(&pool, corpus_id, video_id)
        .await
        .map(Json)
        .map_err(ApiError::from)
}

async fn get_processing_status(
    State(state): State<WebContext>,
    AxumPath((corpus_id, video_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<crate::detector_status::VideoProcessingStatus>, ApiError> {
    let pool = state.pool().await?;
    crate::detector_status::video_status(&pool, corpus_id, video_id)
        .await
        .map(Json)
        .map_err(ApiError::from)
}

async fn list_detector_attempts(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Query(filter): Query<crate::detector_status::AttemptFilter>,
) -> Result<Json<Vec<crate::detector_status::AttemptSummary>>, ApiError> {
    let pool = state.pool().await?;
    crate::detector_status::list_attempts(&pool, corpus_id, &filter)
        .await
        .map(Json)
        .map_err(ApiError::from)
}

async fn get_detector_attempt(
    State(state): State<WebContext>,
    AxumPath((corpus_id, attempt_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<crate::detector_status::AttemptDetail>, ApiError> {
    let pool = state.pool().await?;
    crate::detector_status::attempt_detail(&pool, corpus_id, attempt_id)
        .await
        .map(Json)
        .map_err(ApiError::from)
}

async fn run_video_plan(
    State(state): State<WebContext>,
    AxumPath((corpus_id, video_id)): AxumPath<(Uuid, Uuid)>,
    input: Option<Json<RunPlanInput>>,
) -> Result<Json<PlanRunReport>, ApiError> {
    let input = input.map(|Json(input)| input).unwrap_or_default();
    crate::detectors::run_video_plan(PlanRunRequest {
        database_url: state.database_url()?,
        corpus_id,
        video_id,
        work_dir: PathBuf::from(
            input
                .work_dir
                .as_deref()
                .unwrap_or("use-case-output/youtube-corpus"),
        ),
        yt_dlp: state.yt_dlp.clone(),
        model_dir: PathBuf::from(crate::entities::DEFAULT_MODEL_DIR),
        refresh: input.refresh.unwrap_or(false),
        detectors: input.detectors,
        translation_provider: None,
        keep_media: input.keep_media.unwrap_or(false),
        transcriber: None,
    })
    .await
    .map(Json)
    .map_err(ApiError::from)
}

async fn reprocess_video(
    State(state): State<WebContext>,
    AxumPath((corpus_id, video_id)): AxumPath<(Uuid, Uuid)>,
    Json(input): Json<ReprocessVideoInput>,
) -> Result<Json<ReprocessReport>, ApiError> {
    let pool = state.pool().await?;
    let allowed_video_ids = crate::corpora::corpus_video_ids(&pool, corpus_id)
        .await
        .map_err(ApiError::corpus)?;
    if !allowed_video_ids.contains(&video_id) {
        return Err(ApiError::not_found("Video is not part of this corpus."));
    }
    let status = crate::detector_status::video_status(&pool, corpus_id, video_id)
        .await
        .map_err(ApiError::from)?;
    if status
        .stages
        .iter()
        .any(|s| matches!(s.state, crate::detector_status::StageState::AwaitingReview))
    {
        return Err(ApiError::bad_request(
            "Approve this video in its source before reprocessing.",
        ));
    }
    crate::reprocessing::reprocess_video(ReprocessRequest {
        database_url: state.database_url()?,
        video_id,
        stage: input.stage,
        work_dir: PathBuf::from(
            input
                .work_dir
                .as_deref()
                .unwrap_or("use-case-output/youtube-corpus"),
        ),
        caption_languages: normalized_languages(input.caption_languages),
        yt_dlp: state.yt_dlp.clone(),
        transcriber_command: input.transcriber_command.map(PathBuf::from),
        transcriber_args: input.transcriber_args.unwrap_or_default(),
        transcriber_timeout_seconds: input.transcriber_timeout_seconds,
    })
    .await
    .map(Json)
    .map_err(ApiError::internal)
}
