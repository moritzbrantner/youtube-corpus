use std::path::PathBuf;
use std::sync::Arc;

use sqlx::PgPool;
use tokio::sync::OnceCell;

use super::error::ApiError;
use crate::config::{StorageDirs, YtDlpConfig};
use crate::search_index::TantivySearch;

/// What the handlers share: the configured database with one connection pool, the server's
/// yt-dlp settings and the optional search index.
#[derive(Clone)]
pub(super) struct WebContext {
    database_url: Option<String>,
    pool: Arc<OnceCell<PgPool>>,
    pub(super) yt_dlp: YtDlpConfig,
    dirs: StorageDirs,
    pub(super) search_index: Option<Arc<TantivySearch>>,
}

impl WebContext {
    pub(super) fn new(
        database_url: Option<String>,
        yt_dlp: YtDlpConfig,
        dirs: StorageDirs,
        search_index: Option<Arc<TantivySearch>>,
    ) -> Self {
        Self {
            database_url,
            pool: Arc::new(OnceCell::new()),
            yt_dlp,
            dirs,
            search_index,
        }
    }

    pub(super) fn configured_database_url(&self) -> Option<&str> {
        self.database_url.as_deref()
    }

    /// The database URL, or the error every route gives when none is configured.
    pub(super) fn database_url(&self) -> Result<String, ApiError> {
        self.database_url
            .clone()
            .ok_or_else(|| ApiError::bad_request("DATABASE_URL is required."))
    }

    /// The work directory a request names, else the server's.
    pub(super) fn work_dir(&self, requested: Option<&str>) -> PathBuf {
        requested
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map_or_else(|| self.dirs.work_dir.clone(), PathBuf::from)
    }

    pub(super) fn model_dir(&self) -> PathBuf {
        self.dirs.model_dir.clone()
    }

    pub(super) async fn pool(&self) -> Result<PgPool, ApiError> {
        let database_url = self.database_url()?;
        self.connect(&database_url)
            .await
            .map_err(ApiError::internal)
    }

    /// Connects on first use, so the server starts (and says what is wrong) without Postgres.
    /// A failed attempt is not remembered.
    pub(super) async fn connect(&self, database_url: &str) -> anyhow::Result<PgPool> {
        self.pool
            .get_or_try_init(|| crate::db::connect(database_url))
            .await
            .cloned()
    }
}
