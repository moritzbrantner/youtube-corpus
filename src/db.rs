use sqlx::{postgres::PgPoolOptions, PgPool};

pub async fn connect(database_url: &str) -> anyhow::Result<PgPool> {
    Ok(PgPoolOptions::new()
        .max_connections(5)
        .connect(database_url)
        .await?)
}

/// Tables a migrated database has; without one of them, the migrations still have to run.
const REQUIRED_TABLES: &[&str] = &[
    "videos",
    "transcript_streams",
    "transcript_segments",
    "ingest_runs",
    "corpus_subscriptions",
    "video_scenes",
    "visual_text_observations",
    "visual_text_tracks",
    "sponsorblock_snapshots",
    "sponsorblock_segments",
];

/// Whether the reachable database has been migrated.
pub async fn schema_ready(pool: &PgPool) -> anyhow::Result<bool> {
    for table in REQUIRED_TABLES {
        let name: Option<String> = sqlx::query_scalar("SELECT to_regclass($1)::text")
            .bind(table)
            .fetch_one(pool)
            .await?;
        if name.is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

pub async fn migrate(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::migrate!("./migrations").run(pool).await?;
    Ok(())
}
