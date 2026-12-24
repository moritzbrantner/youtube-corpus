//! Entity mentions of a corpus.

use std::path::PathBuf;

use axum::extract::{Path as AxumPath, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use crate::entities::{EntityExtractionReport, EntityLookupReport, EntityOccurrencesReport};

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route("/api/corpora/{corpus_id}/entities", get(lookup_entities))
        .route(
            "/api/corpora/{corpus_id}/entities/extract",
            post(extract_entities),
        )
        .route(
            "/api/corpora/{corpus_id}/entity-occurrences",
            get(entity_occurrences),
        )
}

#[derive(Debug, Deserialize)]
struct EntityLookupInput {
    q: Option<String>,
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntityOccurrencesInput {
    entity_type: String,
    entity_key: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtractEntitiesInput {
    model_dir: Option<String>,
    allow_download: Option<bool>,
}

async fn lookup_entities(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Query(input): Query<EntityLookupInput>,
) -> Result<Json<EntityLookupReport>, ApiError> {
    let pool = state.pool().await?;
    let limit = input.limit.unwrap_or(50).clamp(1, 200);
    crate::entities::lookup_entities(&pool, corpus_id, input.q.as_deref().unwrap_or(""), limit)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn entity_occurrences(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Query(input): Query<EntityOccurrencesInput>,
) -> Result<Json<EntityOccurrencesReport>, ApiError> {
    let pool = state.pool().await?;
    crate::entities::entity_occurrences(&pool, corpus_id, &input.entity_type, &input.entity_key)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn extract_entities(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    input: Option<Json<ExtractEntitiesInput>>,
) -> Result<Json<EntityExtractionReport>, ApiError> {
    let input = input.map(|Json(input)| input).unwrap_or_default();
    let pool = state.pool().await?;
    let model_dir = PathBuf::from(
        input
            .model_dir
            .unwrap_or_else(|| crate::entities::DEFAULT_MODEL_DIR.to_string()),
    );
    let report = crate::entities::extract_corpus_entities(
        &pool,
        corpus_id,
        model_dir,
        input.allow_download.unwrap_or(true),
    )
    .await
    .map_err(ApiError::corpus)?;
    crate::person_names::infer_person_names(&pool, corpus_id)
        .await
        .map_err(ApiError::corpus)?;
    // Event claim suggestions name the participants and places these mentions link to.
    crate::event_extraction::extract_corpus_event_claims(&pool, corpus_id)
        .await
        .map_err(ApiError::corpus)?;
    Ok(Json(report))
}
