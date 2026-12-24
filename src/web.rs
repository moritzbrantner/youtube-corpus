//! The local HTTP server: JSON API under `/api` plus the embedded frontend.
//!
//! Each submodule owns the routes of one resource and only translates between HTTP and the
//! library modules that own the data; SQL and domain rules stay out of here.

mod assets;
mod context;
mod corpora;
mod detectors;
mod entities;
mod error;
mod events;
mod identities;
mod ingest;
mod people;
mod processing_workflows;
mod quality;
mod search;
mod sources;
mod status;
mod video_analysis;
mod youtube_captions;

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::http::HeaderValue;
use axum::Router;
use tower_http::cors::CorsLayer;

use crate::config::{StorageDirs, YtDlpConfig, DEFAULT_ALLOWED_ORIGIN};
use crate::search_index::TantivySearch;
use context::WebContext;
use error::ApiError;

#[derive(Debug, Clone)]
pub struct WebServerConfig {
    pub database_url: Option<String>,
    pub host: IpAddr,
    pub port: u16,
    pub open_browser: bool,
    pub migrate: bool,
    pub yt_dlp: YtDlpConfig,
    pub dirs: StorageDirs,
    /// Origin of the hosted frontend that may call this server.
    pub allowed_origin: HeaderValue,
    /// Opt-in Tantivy lexical pilot (#76) for `/api/search`; `None` keeps Postgres.
    pub tantivy_index_dir: Option<PathBuf>,
}

pub async fn serve(config: WebServerConfig) -> anyhow::Result<()> {
    let database_url = crate::config::database_url(config.database_url);
    if config.migrate {
        if let Some(database_url) = &database_url {
            let pool = crate::db::connect(database_url).await?;
            crate::db::migrate(&pool).await?;
        }
    }

    if let Some(database_url) = &database_url {
        crate::backfill::spawn_background(database_url.clone());
        crate::source_monitor::spawn_scheduler(database_url.clone());
    }
    let search_index =
        open_search_index(config.tantivy_index_dir.as_deref(), database_url.as_deref()).await?;
    let context = WebContext::new(database_url, config.yt_dlp, config.dirs, search_index);
    let address = SocketAddr::from((config.host, config.port));
    let listener = tokio::net::TcpListener::bind(address).await?;
    let local_address = listener.local_addr()?;
    let url = browser_url(local_address);

    println!("serving YouTube Corpus at {url}");
    if config.open_browser {
        if let Err(error) = open::that_detached(&url) {
            tracing::warn!(%error, "failed to open browser");
        }
    }

    axum::serve(listener, app(context, config.allowed_origin)).await?;
    Ok(())
}

/// Opens the pilot index and rebuilds it from Postgres, so each launch serves the current corpus.
async fn open_search_index(
    dir: Option<&std::path::Path>,
    database_url: Option<&str>,
) -> anyhow::Result<Option<Arc<TantivySearch>>> {
    let Some(dir) = dir else {
        return Ok(None);
    };
    let Some(database_url) = database_url else {
        anyhow::bail!("--tantivy-index-dir needs a database URL to project the corpus from");
    };
    let index = TantivySearch::open(dir)?;
    let pool = crate::db::connect(database_url).await?;
    let report = index.sync(&pool).await?;
    println!(
        "Tantivy literal search pilot at {}: {} passages ({} updated, {} deleted) in {} ms",
        dir.display(),
        report.live_passages,
        report.upserted,
        report.deleted,
        report.elapsed_ms
    );
    Ok(Some(Arc::new(index)))
}

fn app(context: WebContext, allowed_origin: HeaderValue) -> Router {
    Router::new()
        .merge(status::router())
        .merge(search::router())
        .merge(ingest::router())
        .merge(corpora::router())
        .merge(sources::router())
        .merge(detectors::router())
        .merge(people::router())
        .merge(entities::router())
        .merge(identities::router())
        .merge(events::router())
        .merge(quality::router())
        .merge(video_analysis::router())
        .merge(youtube_captions::router())
        .merge(processing_workflows::router())
        .nest("/api", Router::new().fallback(api_not_found))
        .fallback(assets::static_asset)
        .with_state(context)
        .layer(pages_cors_layer(allowed_origin))
}

async fn api_not_found() -> ApiError {
    ApiError::not_found("API endpoint not found.")
}

fn pages_cors_layer(allowed_origin: HeaderValue) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(allowed_origin)
        .allow_methods([axum::http::Method::GET, axum::http::Method::POST])
        .allow_headers([axum::http::header::CONTENT_TYPE])
        .allow_private_network(true)
}

fn browser_url(address: SocketAddr) -> String {
    let host = if address.ip().is_unspecified() {
        "127.0.0.1".to_string()
    } else {
        address.ip().to_string()
    };
    format!("http://{host}:{}", address.port())
}

#[doc(hidden)]
pub fn app_for_tests(database_url: Option<String>) -> Router {
    test_app(database_url, None)
}

#[doc(hidden)]
pub fn app_for_tests_with_search_index(
    database_url: Option<String>,
    search_index: Arc<TantivySearch>,
) -> Router {
    test_app(database_url, Some(search_index))
}

fn test_app(database_url: Option<String>, search_index: Option<Arc<TantivySearch>>) -> Router {
    let context = WebContext::new(
        database_url,
        YtDlpConfig::default(),
        StorageDirs::default(),
        search_index,
    );
    app(context, HeaderValue::from_static(DEFAULT_ALLOWED_ORIGIN))
}

#[cfg(test)]
mod tests {
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Method, Request, StatusCode};
    use axum::response::Response;
    use tower::ServiceExt;

    use super::*;

    async fn request(method: Method, uri: &str, body: Option<&str>) -> Response {
        app_for_tests(None)
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body.unwrap_or_default().to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn database_status_without_database_url_is_unconfigured() {
        let response = request(Method::GET, "/api/database-status", None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["configured"], false);
        assert_eq!(value["databaseUrl"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn corpus_status_without_database_url_is_unconfigured() {
        let response = request(Method::GET, "/api/corpus-status", None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["configured"], false);
        assert_eq!(value["reachable"], false);
        assert_eq!(value["schemaReady"], false);
    }

    #[tokio::test]
    async fn api_schema_without_database_url_lists_operations() {
        let response = request(Method::GET, "/api/schema", None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let operation_ids = value["operations"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|operation| operation["id"].as_str())
            .collect::<Vec<_>>();
        assert!(operation_ids.contains(&"corpus.addSource"));
        assert!(operation_ids.contains(&"corpus.ingestRuns.get"));
    }

    #[tokio::test]
    async fn search_with_empty_query_returns_bad_request() {
        let response = request(
            Method::POST,
            "/api/search",
            Some(r#"{"query":"","mode":"hybrid","topK":5}"#),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn transcript_context_with_invalid_uuid_returns_bad_request() {
        let response = request(
            Method::POST,
            "/api/transcript-context",
            Some(r#"{"segmentId":"not-a-uuid"}"#),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn unknown_api_route_returns_not_found() {
        let response = request(Method::GET, "/api/missing", None).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn ingest_runs_without_database_url_returns_bad_request() {
        let response = request(Method::GET, "/api/ingest-runs", None).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn unknown_non_api_route_returns_index_html() {
        let response = request(Method::GET, "/search/deep-link", None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        assert!(content_type.starts_with("text/html"));
    }
}
