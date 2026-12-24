//! Identities shared across corpora.

use axum::extract::{Path as AxumPath, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route("/api/identities", get(list_identities))
        .route("/api/identities/resolve", post(resolve_identities))
        .route("/api/identities/{identity_id}", get(identity_profile))
        .route(
            "/api/identities/{identity_id}/corrections",
            post(correct_identity),
        )
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityListInput {
    kind: Option<crate::identities::IdentityKind>,
    entity_type: Option<String>,
    corpus_id: Option<Uuid>,
    q: Option<String>,
    limit: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityProfileInput {
    corpus_id: Option<Uuid>,
}

async fn list_identities(
    State(state): State<WebContext>,
    Query(input): Query<IdentityListInput>,
) -> Result<Json<Vec<crate::identities::IdentitySummary>>, ApiError> {
    let pool = state.pool().await?;
    let filter = crate::identities::IdentityFilter {
        kind: input.kind,
        entity_type: input.entity_type.filter(|t| !t.is_empty()),
        corpus: input.corpus_id,
        query: input.q.unwrap_or_default(),
        ids: None,
        limit: input.limit.unwrap_or(100).clamp(1, 500),
    };
    crate::identities::list_identities(&pool, &filter)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn resolve_identities(
    State(state): State<WebContext>,
) -> Result<Json<crate::identities::ResolutionReport>, ApiError> {
    let pool = state.pool().await?;
    crate::identities::resolve_identities(&pool)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn identity_profile(
    State(state): State<WebContext>,
    AxumPath(identity_id): AxumPath<Uuid>,
    Query(input): Query<IdentityProfileInput>,
) -> Result<Json<crate::identities::IdentityProfile>, ApiError> {
    let pool = state.pool().await?;
    crate::identities::identity_profile(&pool, identity_id, input.corpus_id)
        .await
        .map_err(ApiError::corpus)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("identity not found"))
}

async fn correct_identity(
    State(state): State<WebContext>,
    AxumPath(identity_id): AxumPath<Uuid>,
    Json(input): Json<crate::identities::IdentityCorrectionRequest>,
) -> Result<Json<crate::identities::IdentityCorrectionReport>, ApiError> {
    let pool = state.pool().await?;
    crate::identities::correct_identity(&pool, identity_id, input)
        .await
        .map(Json)
        .map_err(ApiError::correction::<crate::identities::IdentityCorrectionInputError>)
}
