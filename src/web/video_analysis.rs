//! The stored analysis of one video, looked up by its source URL.

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;

use super::context::WebContext;
use super::error::ApiError;
use crate::video_analysis::VideoAnalysisReport;

pub(super) fn router() -> Router<WebContext> {
    Router::new().route("/api/video-analysis", get(video_analysis))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoAnalysisInput {
    source_url: String,
}

async fn video_analysis(
    State(state): State<WebContext>,
    Query(input): Query<VideoAnalysisInput>,
) -> Result<Json<VideoAnalysisReport>, ApiError> {
    let source_url = input.source_url.trim();
    if source_url.is_empty() {
        return Err(ApiError::bad_request("sourceUrl is required."));
    }
    let pool = state.pool().await?;
    crate::video_analysis::analyze(&pool, source_url)
        .await
        .map_err(ApiError::internal)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Video has not been ingested yet."))
}
