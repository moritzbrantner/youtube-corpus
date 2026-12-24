//! Historical events, their claims and the timeline.

use axum::extract::{Path as AxumPath, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route("/api/events", get(list_events).post(create_event))
        .route("/api/events/timeline", get(historical_timeline))
        .route(
            "/api/corpora/{corpus_id}/events/extract",
            post(extract_event_claims),
        )
        .route("/api/events/{event_id}", get(event_profile))
        .route("/api/events/{event_id}/claims", post(add_event_claim))
        .route("/api/events/{event_id}/corrections", post(correct_event))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventListInput {
    corpus_id: Option<Uuid>,
    q: Option<String>,
    limit: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoricalTimelineInput {
    corpus_id: Option<Uuid>,
    identity_id: Option<Uuid>,
    event_id: Option<Uuid>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventProfileInput {
    corpus_id: Option<Uuid>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CreatedId {
    id: Uuid,
}

async fn list_events(
    State(state): State<WebContext>,
    Query(input): Query<EventListInput>,
) -> Result<Json<Vec<crate::events::EventSummary>>, ApiError> {
    let pool = state.pool().await?;
    let filter = crate::events::EventFilter {
        corpus: input.corpus_id,
        query: input.q.unwrap_or_default(),
        ids: None,
        limit: input.limit.unwrap_or(200).clamp(1, 500),
    };
    crate::events::list_events(&pool, &filter)
        .await
        .map(Json)
        .map_err(ApiError::correction::<crate::events::EventInputError>)
}

async fn create_event(
    State(state): State<WebContext>,
    Json(input): Json<crate::events::CreateEventRequest>,
) -> Result<Json<CreatedId>, ApiError> {
    let pool = state.pool().await?;
    crate::events::create_event(&pool, input)
        .await
        .map(|id| Json(CreatedId { id }))
        .map_err(ApiError::correction::<crate::events::EventInputError>)
}

async fn event_profile(
    State(state): State<WebContext>,
    AxumPath(event_id): AxumPath<Uuid>,
    Query(input): Query<EventProfileInput>,
) -> Result<Json<crate::events::EventProfile>, ApiError> {
    let pool = state.pool().await?;
    crate::events::event_profile(&pool, event_id, input.corpus_id)
        .await
        .map_err(ApiError::correction::<crate::events::EventInputError>)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("event not found"))
}

async fn add_event_claim(
    State(state): State<WebContext>,
    AxumPath(event_id): AxumPath<Uuid>,
    Json(input): Json<crate::events::ClaimInput>,
) -> Result<Json<CreatedId>, ApiError> {
    let pool = state.pool().await?;
    crate::events::add_claim(&pool, event_id, input)
        .await
        .map(|id| Json(CreatedId { id }))
        .map_err(ApiError::correction::<crate::events::EventInputError>)
}

async fn correct_event(
    State(state): State<WebContext>,
    AxumPath(event_id): AxumPath<Uuid>,
    Json(input): Json<crate::events::EventCorrectionRequest>,
) -> Result<Json<crate::events::EventCorrectionReport>, ApiError> {
    let pool = state.pool().await?;
    crate::events::correct_event(&pool, event_id, input)
        .await
        .map(Json)
        .map_err(ApiError::correction::<crate::events::EventInputError>)
}

async fn historical_timeline(
    State(state): State<WebContext>,
    Query(input): Query<HistoricalTimelineInput>,
) -> Result<Json<crate::events::HistoricalTimeline>, ApiError> {
    let pool = state.pool().await?;
    let filter = crate::events::TimelineFilter {
        corpus: input.corpus_id,
        identity: input.identity_id,
        event: input.event_id,
    };
    crate::events::historical_timeline(&pool, &filter)
        .await
        .map(Json)
        .map_err(ApiError::correction::<crate::events::EventInputError>)
}

async fn extract_event_claims(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<crate::event_extraction::EventClaimExtractionReport>, ApiError> {
    let pool = state.pool().await?;
    crate::event_extraction::extract_corpus_event_claims(&pool, corpus_id)
        .await
        .map(Json)
        .map_err(ApiError::correction::<crate::events::EventInputError>)
}
