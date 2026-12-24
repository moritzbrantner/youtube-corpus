//! Corpora, their videos and channels, and the labels researchers put on them.

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, put};
use axum::{Json, Router};
use serde::Deserialize;
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use crate::corpora::{Corpus, CorpusLabel, CorpusVideoSummary, CreateCorpusRequest, LabelError};

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route("/api/corpora", get(list_corpora).post(create_corpus))
        .route("/api/corpora/{corpus_id}", get(get_corpus))
        .route(
            "/api/corpora/{corpus_id}/labels",
            get(list_labels).post(create_label),
        )
        .route(
            "/api/corpora/{corpus_id}/labels/{label_id}",
            patch(rename_label).delete(delete_label),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/labels/{label_id}",
            put(assign_source_label).delete(remove_source_label),
        )
        .route(
            "/api/corpora/{corpus_id}/videos/{video_id}/labels/{label_id}",
            put(assign_video_label).delete(remove_video_label),
        )
        .route("/api/corpora/{corpus_id}/videos", get(list_videos))
        .route(
            "/api/corpora/{corpus_id}/videos/{video_id}",
            get(inspect_video),
        )
        .route("/api/corpora/{corpus_id}/channels", get(list_channels))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateCorpusInput {
    name: String,
    slug: Option<String>,
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListCorpusVideosInput {
    limit: Option<i64>,
    label_id: Option<Uuid>,
    source_id: Option<Uuid>,
    channel_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LabelNameInput {
    name: String,
}

async fn list_corpora(State(state): State<WebContext>) -> Result<Json<Vec<Corpus>>, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::list_corpora(&pool)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn create_corpus(
    State(state): State<WebContext>,
    Json(input): Json<CreateCorpusInput>,
) -> Result<(StatusCode, Json<Corpus>), ApiError> {
    let pool = state.pool().await?;
    let corpus = crate::corpora::create_corpus(
        &pool,
        CreateCorpusRequest {
            name: input.name,
            slug: input.slug,
            description: input.description,
        },
    )
    .await
    .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok((StatusCode::CREATED, Json(corpus)))
}

async fn get_corpus(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<Corpus>, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::get_corpus(&pool, corpus_id)
        .await
        .map_err(ApiError::internal)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Corpus not found."))
}

async fn list_channels(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<crate::corpora::CorpusChannelDirectory>, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::list_corpus_channels(&pool, corpus_id)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn list_videos(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Query(input): Query<ListCorpusVideosInput>,
) -> Result<Json<Vec<CorpusVideoSummary>>, ApiError> {
    let pool = state.pool().await?;
    let filter = crate::corpora::CorpusVideoFilter {
        label_id: input.label_id,
        source_id: input.source_id,
        channel_id: input.channel_id.filter(|value| !value.trim().is_empty()),
        video_id: None,
    };
    crate::corpora::list_corpus_videos(&pool, corpus_id, input.limit.unwrap_or(100), &filter)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn inspect_video(
    State(state): State<WebContext>,
    AxumPath((corpus_id, video_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<crate::video_inspection::VideoInspection>, ApiError> {
    let pool = state.pool().await?;
    crate::video_inspection::inspect_video(&pool, corpus_id, video_id)
        .await
        .map_err(ApiError::corpus)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("video is not part of this corpus"))
}

async fn list_labels(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<Vec<CorpusLabel>>, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::list_labels(&pool, corpus_id)
        .await
        .map(Json)
        .map_err(map_label_error)
}

async fn create_label(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Json(input): Json<LabelNameInput>,
) -> Result<(StatusCode, Json<CorpusLabel>), ApiError> {
    let pool = state.pool().await?;
    crate::corpora::create_label(&pool, corpus_id, &input.name)
        .await
        .map(|label| (StatusCode::CREATED, Json(label)))
        .map_err(map_label_error)
}

async fn rename_label(
    State(state): State<WebContext>,
    AxumPath((corpus_id, label_id)): AxumPath<(Uuid, Uuid)>,
    Json(input): Json<LabelNameInput>,
) -> Result<Json<CorpusLabel>, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::rename_label(&pool, corpus_id, label_id, &input.name)
        .await
        .map(Json)
        .map_err(map_label_error)
}

async fn delete_label(
    State(state): State<WebContext>,
    AxumPath((corpus_id, label_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::delete_label(&pool, corpus_id, label_id)
        .await
        .map_err(map_label_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn assign_source_label(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id, label_id)): AxumPath<(Uuid, Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    set_source_label(state, corpus_id, source_id, label_id, true).await
}

async fn remove_source_label(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id, label_id)): AxumPath<(Uuid, Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    set_source_label(state, corpus_id, source_id, label_id, false).await
}

async fn set_source_label(
    state: WebContext,
    corpus_id: Uuid,
    source_id: Uuid,
    label_id: Uuid,
    assigned: bool,
) -> Result<StatusCode, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::set_source_label(&pool, corpus_id, source_id, label_id, assigned)
        .await
        .map_err(map_label_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn assign_video_label(
    State(state): State<WebContext>,
    AxumPath((corpus_id, video_id, label_id)): AxumPath<(Uuid, Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    set_video_label(state, corpus_id, video_id, label_id, true).await
}

async fn remove_video_label(
    State(state): State<WebContext>,
    AxumPath((corpus_id, video_id, label_id)): AxumPath<(Uuid, Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    set_video_label(state, corpus_id, video_id, label_id, false).await
}

async fn set_video_label(
    state: WebContext,
    corpus_id: Uuid,
    video_id: Uuid,
    label_id: Uuid,
    assigned: bool,
) -> Result<StatusCode, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::set_video_label(&pool, corpus_id, video_id, label_id, assigned)
        .await
        .map_err(map_label_error)?;
    Ok(StatusCode::NO_CONTENT)
}

fn map_label_error(error: LabelError) -> ApiError {
    match error {
        LabelError::NotFound(message) => ApiError::not_found(capitalize(&message)),
        LabelError::BlankName => ApiError::bad_request("Label name must not be blank."),
        LabelError::DuplicateName(name) => ApiError::conflict(format!(
            "A label named \"{name}\" already exists in this corpus."
        )),
        LabelError::Database(error) => ApiError::internal(error),
    }
}

fn capitalize(message: &str) -> String {
    let mut characters = message.chars();
    match characters.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), characters.as_str()),
        None => String::new(),
    }
}
