//! HTTP API for shared processing workflow definitions (#108).

use std::path::PathBuf;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use crate::processing_workflows::{
    CorpusWorkflow, SaveWorkflow, StageOverride, StartRun, WorkflowDefinition, WorkflowRun,
    WorkflowSummary,
};

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route(
            "/api/processing-workflows",
            get(list_workflows).post(create_workflow),
        )
        .route(
            "/api/processing-workflows/{workflow_id}",
            get(get_workflow).put(update_workflow),
        )
        .route(
            "/api/corpora/{corpus_id}/processing-workflows/{workflow_id}",
            get(corpus_workflow),
        )
        .route(
            "/api/corpora/{corpus_id}/processing-workflows/{workflow_id}/overrides",
            put(set_overrides),
        )
        .route(
            "/api/corpora/{corpus_id}/processing-workflows/{workflow_id}/runs",
            post(start_run),
        )
        .route(
            "/api/corpora/{corpus_id}/processing-workflow-runs/{run_id}",
            get(get_run),
        )
}

async fn list_workflows(
    State(state): State<WebContext>,
) -> Result<Json<Vec<WorkflowSummary>>, ApiError> {
    let pool = state.pool().await?;
    Ok(Json(
        crate::processing_workflows::list_workflows(&pool).await?,
    ))
}

async fn create_workflow(
    State(state): State<WebContext>,
    Json(input): Json<SaveWorkflow>,
) -> Result<(StatusCode, Json<WorkflowDefinition>), ApiError> {
    let pool = state.pool().await?;
    let saved = crate::processing_workflows::save_workflow(&pool, None, input).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn get_workflow(
    State(state): State<WebContext>,
    AxumPath(workflow_id): AxumPath<Uuid>,
) -> Result<Json<WorkflowDefinition>, ApiError> {
    let pool = state.pool().await?;
    Ok(Json(
        crate::processing_workflows::get_workflow(&pool, workflow_id).await?,
    ))
}

async fn update_workflow(
    State(state): State<WebContext>,
    AxumPath(workflow_id): AxumPath<Uuid>,
    Json(input): Json<SaveWorkflow>,
) -> Result<Json<WorkflowDefinition>, ApiError> {
    let pool = state.pool().await?;
    Ok(Json(
        crate::processing_workflows::save_workflow(&pool, Some(workflow_id), input).await?,
    ))
}

async fn corpus_workflow(
    State(state): State<WebContext>,
    AxumPath((corpus_id, workflow_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<CorpusWorkflow>, ApiError> {
    let pool = state.pool().await?;
    Ok(Json(
        crate::processing_workflows::corpus_workflow(&pool, corpus_id, workflow_id).await?,
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OverridesInput {
    stages: Vec<StageOverride>,
}

async fn set_overrides(
    State(state): State<WebContext>,
    AxumPath((corpus_id, workflow_id)): AxumPath<(Uuid, Uuid)>,
    Json(input): Json<OverridesInput>,
) -> Result<Json<CorpusWorkflow>, ApiError> {
    let pool = state.pool().await?;
    Ok(Json(
        crate::processing_workflows::set_corpus_overrides(
            &pool,
            corpus_id,
            workflow_id,
            &input.stages,
        )
        .await?,
    ))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartRunInput {
    #[serde(default)]
    refresh: bool,
    work_dir: Option<String>,
}

async fn start_run(
    State(state): State<WebContext>,
    AxumPath((corpus_id, workflow_id)): AxumPath<(Uuid, Uuid)>,
    input: Option<Json<StartRunInput>>,
) -> Result<(StatusCode, Json<WorkflowRun>), ApiError> {
    let input = input.map(|Json(input)| input).unwrap_or_default();
    let run = crate::processing_workflows::start_run(StartRun {
        database_url: state.database_url()?,
        corpus_id,
        workflow_id,
        refresh: input.refresh,
        work_dir: PathBuf::from(
            input
                .work_dir
                .as_deref()
                .unwrap_or("use-case-output/youtube-corpus"),
        ),
        model_dir: PathBuf::from(crate::entities::DEFAULT_MODEL_DIR),
        yt_dlp: state.yt_dlp.clone(),
    })
    .await?;
    Ok((StatusCode::ACCEPTED, Json(run)))
}

async fn get_run(
    State(state): State<WebContext>,
    AxumPath((corpus_id, run_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<WorkflowRun>, ApiError> {
    let pool = state.pool().await?;
    Ok(Json(
        crate::processing_workflows::get_run(&pool, corpus_id, run_id).await?,
    ))
}
