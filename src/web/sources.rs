//! Tracked sources of a corpus: monitoring, review-first approval and history backfills.

use std::path::PathBuf;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use crate::backfill::{
    BackfillAction, BackfillControlError, BackfillEntry, BackfillProgress, HistoryScope,
    HistoryScopeInput,
};
use crate::config::{CaptionConfig, CorpusSource};
use crate::corpora::CorpusSourceSummary;
use crate::ingest::{ingest_corpus, IngestReport, IngestRequest};
use crate::subscriptions::{
    add_subscription, check_subscriptions, AddSubscriptionRequest, CheckDispatch,
    CheckSubscriptionsReport, CheckSubscriptionsRequest, PendingItem, ProcessingPolicy,
    SubscriptionSourceKind,
};

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route(
            "/api/corpora/{corpus_id}/sources",
            get(list_sources).post(add_source),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/check",
            post(check_source),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/enabled",
            post(set_source_enabled),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/policy",
            post(set_source_policy),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/interval",
            post(set_source_interval),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/pending",
            get(list_source_pending),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/backfills",
            get(list_source_backfills),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/backfills/{backfill_id}/entries",
            get(list_source_backfill_entries),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/backfills/{backfill_id}/{action}",
            post(control_source_backfill),
        )
        .route(
            "/api/corpora/{corpus_id}/sources/{source_id}/pending/approve",
            post(approve_source_pending),
        )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddCorpusSourceInput {
    source_kind: SubscriptionSourceKind,
    source_url: String,
    name: Option<String>,
    work_dir: Option<String>,
    monitor: Option<bool>,
    ingest_now: Option<bool>,
    caption_languages: Option<Vec<String>>,
    auto_captions_enabled: Option<bool>,
    asr_enabled: Option<bool>,
    transcriber_command: Option<String>,
    transcriber_args: Option<Vec<String>>,
    transcriber_timeout_seconds: Option<u64>,
    max_items: Option<u64>,
    processing_policy: Option<ProcessingPolicy>,
    /// Initial history to backfill for a monitored source; full history when omitted (1.12).
    history: Option<HistoryScopeInput>,
    /// Automatic check interval of a monitored source; the default when omitted (1.18).
    check_interval_seconds: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AddCorpusSourceReport {
    source: Option<CorpusSourceSummary>,
    ingest: Option<IngestReport>,
    check: Option<CheckSubscriptionsReport>,
    backfill: Option<BackfillProgress>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetSourceEnabledInput {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetSourceIntervalInput {
    interval_seconds: u64,
}

#[derive(Debug, Deserialize)]
struct SetSourcePolicyInput {
    policy: ProcessingPolicy,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApprovePendingInput {
    source_urls: Vec<String>,
}

async fn list_sources(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
) -> Result<Json<Vec<CorpusSourceSummary>>, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::list_corpus_sources(&pool, corpus_id)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn add_source(
    State(state): State<WebContext>,
    AxumPath(corpus_id): AxumPath<Uuid>,
    Json(input): Json<AddCorpusSourceInput>,
) -> Result<(StatusCode, Json<AddCorpusSourceReport>), ApiError> {
    let source_url = input.source_url.trim().to_string();
    if source_url.is_empty() {
        return Err(ApiError::bad_request("sourceUrl is required."));
    }
    let database_url = state.database_url()?;
    let pool = state.pool().await?;
    if crate::corpora::get_corpus(&pool, corpus_id)
        .await
        .map_err(ApiError::internal)?
        .is_none()
    {
        return Err(ApiError::not_found("Corpus not found."));
    }

    let monitor = input.monitor.unwrap_or(true);
    let ingest_now = input.ingest_now.unwrap_or(true);
    let history = match input.history {
        Some(history) => history.into_scope().map_err(ApiError::bad_request)?,
        None => HistoryScope::Full,
    };
    if !monitor && !ingest_now {
        return Err(ApiError::bad_request(
            "A non-monitored source must be ingested now so it can belong to the corpus.",
        ));
    }
    let work_dir = PathBuf::from(
        input
            .work_dir
            .as_deref()
            .unwrap_or("use-case-output/youtube-corpus"),
    );
    let caption = CaptionConfig {
        enabled: true,
        include_auto_captions: input.auto_captions_enabled.unwrap_or(true),
        languages: normalized_languages(input.caption_languages),
    };
    let transcriber_command = input.transcriber_command.map(PathBuf::from);
    let transcriber_args = input.transcriber_args.unwrap_or_default();
    let asr_enabled = input.asr_enabled.unwrap_or(false);

    if monitor {
        let subscription = add_subscription(AddSubscriptionRequest {
            database_url: database_url.clone(),
            source_kind: input.source_kind,
            source_url: source_url.clone(),
            name: input.name,
            enabled: true,
            work_dir,
            caption,
            yt_dlp: state.yt_dlp.clone(),
            asr_enabled,
            transcriber_command,
            transcriber_args,
            transcriber_timeout_seconds: input.transcriber_timeout_seconds,
            max_items: input.max_items,
            title_contains: None,
            title_excludes: Vec::new(),
            duration_min: None,
            duration_max: None,
            processing_policy: input.processing_policy.unwrap_or_default(),
            check_interval_seconds: input.check_interval_seconds,
            migrate: false,
        })
        .await
        .map_err(ApiError::internal)?;
        crate::source_monitor::wake();
        crate::corpora::link_source(&pool, corpus_id, subscription.id)
            .await
            .map_err(ApiError::corpus)?;

        // The chosen history scope is applied in the background (1.10, 1.14); a `none` scope
        // still records the existing videos so monitoring only picks up later uploads.
        let backfill =
            crate::backfill::start_backfill(&pool, subscription.id, Some(corpus_id), history)
                .await
                .map_err(ApiError::internal)?;
        let source = crate::corpora::list_corpus_sources(&pool, corpus_id)
            .await
            .map_err(ApiError::corpus)?
            .into_iter()
            .find(|source| source.id == subscription.id);
        return Ok((
            StatusCode::CREATED,
            Json(AddCorpusSourceReport {
                source,
                ingest: None,
                check: None,
                backfill: Some(backfill),
            }),
        ));
    }

    let report = ingest_corpus(IngestRequest {
        run_id: Some(Uuid::new_v4()),
        database_url,
        source: subscription_source(input.source_kind, source_url),
        work_dir,
        caption,
        yt_dlp: state.yt_dlp.clone(),
        asr_enabled,
        transcriber_command,
        transcriber_args,
        transcriber_timeout_seconds: input.transcriber_timeout_seconds,
        max_items: input.max_items,
        title_contains: None,
        title_excludes: Vec::new(),
        duration_min: None,
        duration_max: None,
        migrate: false,
        keep_media: false,
    })
    .await
    .map_err(ApiError::internal)?;
    for item in &report.items {
        if let Some(video_id) = item.video_id {
            crate::corpora::link_video(&pool, corpus_id, video_id)
                .await
                .map_err(ApiError::corpus)?;
        }
    }
    Ok((
        StatusCode::CREATED,
        Json(AddCorpusSourceReport {
            source: None,
            ingest: Some(report),
            check: None,
            backfill: None,
        }),
    ))
}

fn subscription_source(kind: SubscriptionSourceKind, url: String) -> CorpusSource {
    match kind {
        SubscriptionSourceKind::Channel => CorpusSource::ChannelUrl { url },
        SubscriptionSourceKind::Playlist => CorpusSource::PlaylistUrl { url },
    }
}

async fn check_source(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<CheckSubscriptionsReport>, ApiError> {
    let pool = state.pool().await?;
    if !crate::corpora::source_belongs_to_corpus(&pool, corpus_id, source_id)
        .await
        .map_err(ApiError::internal)?
    {
        return Err(ApiError::not_found("Source is not part of this corpus."));
    }
    let report = check_subscriptions(CheckSubscriptionsRequest {
        database_url: state.database_url()?,
        id: Some(source_id),
        include_disabled: true,
        migrate: false,
        dispatch: CheckDispatch::Enqueue,
    })
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(report))
}

async fn set_source_enabled(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id)): AxumPath<(Uuid, Uuid)>,
    Json(input): Json<SetSourceEnabledInput>,
) -> Result<StatusCode, ApiError> {
    let pool = state.pool().await?;
    crate::corpora::set_source_enabled(&pool, corpus_id, source_id, input.enabled)
        .await
        .map_err(ApiError::corpus)?;
    crate::source_monitor::wake();
    Ok(StatusCode::NO_CONTENT)
}

async fn set_source_interval(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id)): AxumPath<(Uuid, Uuid)>,
    Json(input): Json<SetSourceIntervalInput>,
) -> Result<StatusCode, ApiError> {
    let pool = state.pool().await?;
    require_source(&pool, corpus_id, source_id).await?;
    crate::subscriptions::validate_check_interval(input.interval_seconds)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    crate::subscriptions::set_check_interval(&pool, source_id, input.interval_seconds)
        .await
        .map_err(ApiError::internal)?;
    crate::source_monitor::wake();
    Ok(StatusCode::NO_CONTENT)
}

async fn require_source(
    pool: &sqlx::PgPool,
    corpus_id: Uuid,
    source_id: Uuid,
) -> Result<(), ApiError> {
    if crate::corpora::source_belongs_to_corpus(pool, corpus_id, source_id)
        .await
        .map_err(ApiError::internal)?
    {
        Ok(())
    } else {
        Err(ApiError::not_found("Source is not part of this corpus."))
    }
}

async fn set_source_policy(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id)): AxumPath<(Uuid, Uuid)>,
    Json(input): Json<SetSourcePolicyInput>,
) -> Result<StatusCode, ApiError> {
    let pool = state.pool().await?;
    require_source(&pool, corpus_id, source_id).await?;
    crate::subscriptions::set_processing_policy(&pool, source_id, input.policy)
        .await
        .map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_source_backfills(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<Vec<BackfillProgress>>, ApiError> {
    let pool = state.pool().await?;
    require_source(&pool, corpus_id, source_id).await?;
    crate::backfill::list_backfills(&pool, source_id)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn list_source_backfill_entries(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id, backfill_id)): AxumPath<(Uuid, Uuid, Uuid)>,
) -> Result<Json<Vec<BackfillEntry>>, ApiError> {
    let pool = state.pool().await?;
    require_source(&pool, corpus_id, source_id).await?;
    crate::backfill::list_backfill_entries(&pool, source_id, backfill_id)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn control_source_backfill(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id, backfill_id, action)): AxumPath<(Uuid, Uuid, Uuid, String)>,
) -> Result<Json<BackfillProgress>, ApiError> {
    let action = match action.as_str() {
        "pause" => BackfillAction::Pause,
        "resume" => BackfillAction::Resume,
        "cancel" => BackfillAction::Cancel,
        _ => return Err(ApiError::not_found("Unknown backfill action.")),
    };
    let pool = state.pool().await?;
    require_source(&pool, corpus_id, source_id).await?;
    crate::backfill::control_backfill(&pool, source_id, backfill_id, action)
        .await
        .map(Json)
        .map_err(|error| match error {
            BackfillControlError::NotFound => ApiError::not_found("Backfill not found."),
            BackfillControlError::InvalidState { .. } => ApiError::conflict(error.to_string()),
            BackfillControlError::Database(error) => ApiError::internal(error),
        })
}

async fn list_source_pending(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<Vec<PendingItem>>, ApiError> {
    let pool = state.pool().await?;
    require_source(&pool, corpus_id, source_id).await?;
    crate::subscriptions::list_pending_items(&pool, source_id)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn approve_source_pending(
    State(state): State<WebContext>,
    AxumPath((corpus_id, source_id)): AxumPath<(Uuid, Uuid)>,
    Json(input): Json<ApprovePendingInput>,
) -> Result<Json<IngestReport>, ApiError> {
    if input.source_urls.is_empty() {
        return Err(ApiError::bad_request("Select at least one video."));
    }
    let pool = state.pool().await?;
    require_source(&pool, corpus_id, source_id).await?;
    crate::subscriptions::approve_pending_items(
        &state.database_url()?,
        source_id,
        &input.source_urls,
    )
    .await
    .map(Json)
    .map_err(|error| {
        if error.to_string().contains("not awaiting review") {
            ApiError::bad_request(error.to_string())
        } else {
            ApiError::internal(format!("{error:#}"))
        }
    })
}

/// The requested caption languages, or English when none remain.
pub(super) fn normalized_languages(languages: Option<Vec<String>>) -> Vec<String> {
    let normalized = languages
        .unwrap_or_default()
        .into_iter()
        .map(|language| language.trim().to_lowercase())
        .filter(|language| !language.is_empty())
        .collect::<Vec<_>>();
    if normalized.is_empty() {
        vec!["en".to_string()]
    } else {
        normalized
    }
}

#[cfg(test)]
mod tests {
    use super::normalized_languages;

    #[test]
    fn normalizes_caption_languages() {
        assert_eq!(
            normalized_languages(Some(vec![" EN ".to_string(), "de".to_string()])),
            vec!["en".to_string(), "de".to_string()]
        );
        assert_eq!(
            normalized_languages(Some(Vec::new())),
            vec!["en".to_string()]
        );
    }
}
