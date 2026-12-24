//! The API description and the state of the configured database.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use super::context::WebContext;
use super::error::ApiError;
use crate::status::CorpusCounts;

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route("/api/schema", get(api_schema))
        .route("/api/database-status", get(database_status))
        .route("/api/corpus-status", get(corpus_status))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DatabaseStatus {
    configured: bool,
    database_url: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CorpusStatus {
    configured: bool,
    database_url: Option<String>,
    reachable: bool,
    schema_ready: bool,
    message: Option<String>,
    stats: Option<CorpusCounts>,
}

async fn api_schema() -> Json<runtime_core::PackageSurface> {
    Json(crate::api_surface::package_surface())
}

async fn database_status(State(state): State<WebContext>) -> Json<DatabaseStatus> {
    Json(DatabaseStatus {
        configured: state.configured_database_url().is_some(),
        database_url: state.configured_database_url().map(mask_database_url),
    })
}

async fn corpus_status(State(state): State<WebContext>) -> Result<Json<CorpusStatus>, ApiError> {
    let Some(database_url) = state.configured_database_url() else {
        return Ok(Json(CorpusStatus {
            configured: false,
            database_url: None,
            reachable: false,
            schema_ready: false,
            message: Some("DATABASE_URL is required.".to_string()),
            stats: None,
        }));
    };

    let pool = match state.connect(database_url).await {
        Ok(pool) => pool,
        Err(error) => {
            return Ok(Json(CorpusStatus {
                configured: true,
                database_url: Some(mask_database_url(database_url)),
                reachable: false,
                schema_ready: false,
                message: Some(error.to_string()),
                stats: None,
            }));
        }
    };

    let schema_ready = crate::db::schema_ready(&pool)
        .await
        .map_err(ApiError::internal)?;
    if !schema_ready {
        return Ok(Json(CorpusStatus {
            configured: true,
            database_url: Some(mask_database_url(database_url)),
            reachable: true,
            schema_ready: false,
            message: Some(
                "Database is reachable but migrations have not been applied.".to_string(),
            ),
            stats: None,
        }));
    }

    let stats = crate::status::corpus_counts(&pool)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(CorpusStatus {
        configured: true,
        database_url: Some(mask_database_url(database_url)),
        reachable: true,
        schema_ready: true,
        message: None,
        stats: Some(stats),
    }))
}

fn mask_database_url(database_url: &str) -> String {
    let Ok(mut url) = url::Url::parse(database_url) else {
        return database_url.to_string();
    };
    if url.password().is_some() {
        let _ = url.set_password(Some("*****"));
    }
    url.to_string()
}
