//! The `ingest_runs` rows: one per ingest, and the only owner of a run's state.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::IngestReport;

pub(super) const WORKFLOW: &str = "youtube_corpus_ingest";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestRunStatus {
    pub id: Uuid,
    pub source_url: Option<String>,
    pub status: String,
    pub videos_seen: i64,
    pub videos_indexed: i64,
    pub segments_indexed: i64,
    pub report: Value,
    pub created_at: String,
    pub job: Option<IngestJob>,
}

/// The three job states an ingest run exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IngestJobStatus {
    Running,
    Succeeded,
    Failed,
}

impl IngestJobStatus {
    fn from_run_status(status: &str) -> Option<Self> {
        match status {
            "running" => Some(Self::Running),
            "completed" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestJobProgress {
    pub completed: u64,
    pub total: Option<u64>,
    pub unit: String,
    pub message: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct IngestJobFailure {
    pub message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestJob {
    pub id: Uuid,
    pub status: IngestJobStatus,
    pub progress: Option<IngestJobProgress>,
    pub failure: Option<IngestJobFailure>,
    pub ingest: Option<IngestReport>,
    pub source_url: Option<String>,
    pub created_at: String,
}

pub async fn list(pool: &PgPool, limit: i64) -> anyhow::Result<Vec<IngestRunStatus>> {
    sqlx::query(
        "SELECT id, source_url, status, videos_seen, videos_indexed, segments_indexed,
                report, created_at::text AS created_at
         FROM ingest_runs
         ORDER BY created_at DESC
         LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(from_row)
    .collect()
}

pub async fn get(pool: &PgPool, id: Uuid) -> anyhow::Result<Option<IngestRunStatus>> {
    sqlx::query(
        "SELECT id, source_url, status, videos_seen, videos_indexed, segments_indexed,
                report, created_at::text AS created_at
         FROM ingest_runs
         WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?
    .map(from_row)
    .transpose()
}

/// Records a queued background run, so it can be polled before it finishes.
pub async fn start(
    pool: &PgPool,
    run_id: Uuid,
    source_url: &str,
) -> anyhow::Result<IngestRunStatus> {
    let report = serde_json::json!({
        "workflow": WORKFLOW,
        "status": "running",
        "sourceUrl": source_url,
        "progress": {
            "completed": 0,
            "total": null,
            "unit": "videos",
            "message": "Queued"
        }
    });
    let row = sqlx::query(
        "INSERT INTO ingest_runs
         (id, source_url, status, videos_seen, videos_indexed, segments_indexed, report)
         VALUES ($1, $2, 'running', 0, 0, 0, $3)
         RETURNING id, source_url, status, videos_seen, videos_indexed, segments_indexed,
                   report, created_at::text AS created_at",
    )
    .bind(run_id)
    .bind(source_url)
    .bind(report)
    .fetch_one(pool)
    .await?;
    from_row(row)
}

/// Stores the report of a finished run; a repeated ingest of the same source replaces it.
pub(super) async fn complete(
    pool: &PgPool,
    source_url: &str,
    report: &IngestReport,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO ingest_runs (id, source_url, status, videos_seen, videos_indexed, segments_indexed, report)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (id) DO UPDATE SET status = EXCLUDED.status, videos_seen = EXCLUDED.videos_seen,
           videos_indexed = EXCLUDED.videos_indexed, segments_indexed = EXCLUDED.segments_indexed,
           report = EXCLUDED.report",
    )
    .bind(report.run_id)
    .bind(source_url)
    .bind("completed")
    .bind(report.videos_seen as i64)
    .bind(report.videos_indexed as i64)
    .bind(report.segments_indexed as i64)
    .bind(serde_json::to_value(report)?)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn fail(
    pool: &PgPool,
    run_id: Uuid,
    source_url: &str,
    message: &str,
) -> anyhow::Result<()> {
    let report = serde_json::json!({
        "workflow": WORKFLOW,
        "status": "failed",
        "sourceUrl": source_url,
        "message": message,
        "failure": {
            "message": message
        }
    });
    sqlx::query(
        "INSERT INTO ingest_runs
         (id, source_url, status, videos_seen, videos_indexed, segments_indexed, report)
         VALUES ($1, $2, 'failed', 0, 0, 0, $3)
         ON CONFLICT (id) DO UPDATE SET
           status = EXCLUDED.status,
           report = EXCLUDED.report",
    )
    .bind(run_id)
    .bind(source_url)
    .bind(report)
    .execute(pool)
    .await?;
    Ok(())
}

fn from_row(row: sqlx::postgres::PgRow) -> anyhow::Result<IngestRunStatus> {
    let id: Uuid = row.try_get("id")?;
    let source_url: Option<String> = row.try_get("source_url")?;
    let status: String = row.try_get("status")?;
    let report: Value = row.try_get("report")?;
    let created_at: String = row.try_get("created_at")?;
    let job = job(id, source_url.clone(), &status, &report, created_at.clone())?;
    Ok(IngestRunStatus {
        id,
        source_url,
        status,
        videos_seen: row.try_get("videos_seen")?,
        videos_indexed: row.try_get("videos_indexed")?,
        segments_indexed: row.try_get("segments_indexed")?,
        report,
        created_at,
        job: Some(job),
    })
}

fn job(
    id: Uuid,
    source_url: Option<String>,
    status: &str,
    report: &Value,
    created_at: String,
) -> anyhow::Result<IngestJob> {
    let status = IngestJobStatus::from_run_status(status)
        .ok_or_else(|| anyhow::anyhow!("invalid ingest_run status: {status}"))?;
    let progress = report
        .get("progress")
        .cloned()
        .and_then(|progress| serde_json::from_value(progress).ok());
    let failure = if status == IngestJobStatus::Failed {
        failure_message(report).map(|message| IngestJobFailure { message })
    } else {
        None
    };
    let ingest = if status == IngestJobStatus::Succeeded {
        serde_json::from_value(report.clone()).ok()
    } else {
        None
    };
    Ok(IngestJob {
        id,
        status,
        progress,
        failure,
        ingest,
        source_url,
        created_at,
    })
}

fn failure_message(report: &Value) -> Option<String> {
    report
        .get("failure")
        .and_then(|failure| failure.get("message"))
        .or_else(|| report.get("message"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use super::IngestJobStatus;

    #[test]
    fn maps_db_ingest_status_to_job_status() {
        let status = IngestJobStatus::from_run_status;
        assert_eq!(status("running"), Some(IngestJobStatus::Running));
        assert_eq!(status("completed"), Some(IngestJobStatus::Succeeded));
        assert_eq!(status("failed"), Some(IngestJobStatus::Failed));
        assert_eq!(status("succeeded"), None);
    }
}
