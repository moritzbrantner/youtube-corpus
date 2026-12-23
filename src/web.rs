mod processing_workflows;
mod quality;
mod research;
mod video_analysis;
mod youtube_captions;

use tower_http::cors::CorsLayer;

fn app_with_research(state: AppState) -> Router {
    let research = research::router(state.database_url.clone(), state.yt_dlp.clone());
    let research_quality = quality::router(state.database_url.clone());
    let video_analysis = video_analysis::router(state.database_url.clone());
    let yt_dlp_bridge = youtube_captions::router(state.yt_dlp.clone());
    let processing_workflows =
        processing_workflows::router(state.database_url.clone(), state.yt_dlp.clone());
    app(state)
        .merge(research)
        .merge(research_quality)
        .merge(video_analysis)
        .merge(yt_dlp_bridge)
        .merge(processing_workflows)
        .layer(pages_cors_layer())
}

fn pages_cors_layer() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(axum::http::HeaderValue::from_static(
            "https://moritzbrantner.github.io",
        ))
        .allow_methods([axum::http::Method::GET, axum::http::Method::POST])
        .allow_headers([axum::http::header::CONTENT_TYPE])
        .allow_private_network(true)
}

pub async fn serve_with_research(config: WebServerConfig) -> anyhow::Result<()> {
    let database_url = resolve_database_url(config.database_url);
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
    let mut state = AppState::new(database_url, config.yt_dlp);
    state.search_index = search_index;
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

    axum::serve(listener, app_with_research(state)).await?;
    Ok(())
}

#[doc(hidden)]
pub fn app_for_tests_with_research(database_url: Option<String>) -> Router {
    app_with_research(AppState::new(database_url, YtDlpConfig::default()))
}

include!("web/core.rs");
