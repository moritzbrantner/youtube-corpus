//! Runs a video's effective detector plan: decides per stage whether stored output is current,
//! acquires media once for the stages that need it, runs them, and releases downloaded media
//! when no corpus plan needs it any more.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{video_plan, DetectorError, VideoDetectorPlan};
use crate::config::YtDlpConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageOutcome {
    /// Matching output already existed, so nothing ran.
    Reused,
    Completed,
    Skipped,
    Failed,
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageReport {
    pub detector: String,
    pub outcome: StageOutcome,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRunReport {
    pub video_id: Uuid,
    pub stages: Vec<StageReport>,
    #[serde(default)]
    pub media: MediaCleanup,
}

/// What happened to the video's downloaded media after a run (#127).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaCleanup {
    /// Files deleted: the processed media and any files a later acquisition superseded.
    pub deleted: Vec<PathBuf>,
    /// Why acquired media was kept, when it was.
    pub kept: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PlanRunRequest {
    pub database_url: String,
    pub corpus_id: Uuid,
    pub video_id: Uuid,
    pub work_dir: PathBuf,
    pub yt_dlp: YtDlpConfig,
    pub model_dir: PathBuf,
    /// Re-run stages even when matching output exists.
    pub refresh: bool,
    /// Retry only these enabled detectors; None runs the entire effective plan.
    pub detectors: Option<Vec<String>>,
    /// Translation provider; None uses the native OPUS-MT provider with models under
    /// `model_dir/translation`.
    pub translation_provider: Option<crate::translation::TranslationProviderFactory>,
    /// Keep downloaded media after processing instead of deleting it once every enabled
    /// media stage stored current output (#127).
    pub keep_media: bool,
    /// Explicit compatibility transcriber for videos no tracked source configures one for;
    /// None uses the default native-whisperx provider (#73).
    pub transcriber: Option<TranscriberConfig>,
}

/// A Whisper-compatible transcriber command (called as `<command> <media> <args…>
/// --output_dir <dir> --output_format json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TranscriberConfig {
    pub command: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}

/// Runs every enabled detector of a video's effective plan, reusing existing output of the
/// same producer unless a refresh is requested. Unavailable detectors are reported, never
/// faked; a failing stage does not stop the others.
pub async fn run_video_plan(request: PlanRunRequest) -> Result<PlanRunReport, DetectorError> {
    let pool = crate::db::connect(&request.database_url).await?;
    let plan = video_plan(&pool, request.corpus_id, request.video_id).await?;
    if let Some(selected) = &request.detectors {
        for id in selected {
            if !plan
                .detectors
                .iter()
                .any(|p| &p.detector == id && p.enabled)
            {
                return Err(DetectorError::Invalid(format!(
                    "detector {id} is unknown or disabled"
                )));
            }
        }
    }
    let status =
        crate::detector_status::video_status(&pool, request.corpus_id, request.video_id).await?;
    if status
        .stages
        .iter()
        .any(|s| matches!(s.state, crate::detector_status::StageState::AwaitingReview))
    {
        return Err(DetectorError::Invalid(
            "Approve this video in its source before running detectors.".to_string(),
        ));
    }
    // Hold the media for the whole run so a concurrent release cannot delete it under us.
    let lease = crate::media_acquisition::lease(&pool, request.video_id).await?;
    // Decide every stage first: only stages that will actually run shape the media to
    // acquire. A stage to run carries whether it needs the source media.
    let mut decided: Vec<Result<StageReport, (&str, bool)>> = Vec::new();
    for planned in plan.detectors.iter().filter(|planned| {
        planned.enabled
            && request
                .detectors
                .as_ref()
                .is_none_or(|selected| selected.contains(&planned.detector))
    }) {
        let detector = planned.detector.as_str();
        if !planned.available {
            decided.push(Ok(StageReport {
                detector: detector.to_string(),
                outcome: StageOutcome::Unavailable,
                message: planned.note.clone(),
            }));
            continue;
        }
        let failed = status.stages.iter().any(|s| {
            s.detector == detector
                && matches!(
                    s.state,
                    crate::detector_status::StageState::Failed
                        | crate::detector_status::StageState::Interrupted
                )
        });
        decided.push(match existing_output(&pool, &request, detector).await {
            Ok(true) if !request.refresh && !failed && detector != "faces" => Ok(StageReport {
                detector: detector.to_string(),
                outcome: StageOutcome::Reused,
                message: None,
            }),
            // Faces always runs for corpus matching, but reuses current observations
            // without media.
            Ok(current) => Err((
                detector,
                !(current && !request.refresh && !failed)
                    && crate::media_acquisition::MediaNeed::for_detector(detector)
                        != crate::media_acquisition::MediaNeed::Nothing,
            )),
            Err(error) => Ok(StageReport {
                detector: detector.to_string(),
                outcome: StageOutcome::Failed,
                message: Some(format!("{error:#}")),
            }),
        });
    }
    // Acquire once, for everything that runs (#126): nothing, audio, or one video.
    use crate::media_acquisition::MediaNeed;
    let need_of = |decided: &[Result<StageReport, (&str, bool)>]| {
        MediaNeed::for_detectors(
            decided
                .iter()
                .filter_map(|stage| stage.as_ref().err().copied())
                .filter_map(|(detector, needs_media)| needs_media.then_some(detector)),
        )
    };
    let mut need = need_of(&decided);
    // A new download replaces the media that reused media stages were computed from, which
    // would leave their output stale and the new file held forever (#128). Run them on the
    // new file as well, so one acquisition serves every media stage and is released after.
    if need != MediaNeed::Nothing
        && !crate::media_acquisition::media_serves(&pool, request.video_id, need).await?
    {
        for stage in &mut decided {
            let detector = match stage {
                Ok(report) if report.outcome == StageOutcome::Reused => plan
                    .detectors
                    .iter()
                    .find(|planned| planned.detector == report.detector)
                    .map(|planned| planned.detector.as_str()),
                Err((detector, false)) => Some(*detector),
                _ => None,
            };
            if let Some(detector) =
                detector.filter(|detector| MediaNeed::for_detector(detector) != MediaNeed::Nothing)
            {
                *stage = Err((detector, true));
            }
        }
        need = need_of(&decided);
    }
    let media_error = crate::media_acquisition::ensure_media(
        &pool,
        request.video_id,
        need,
        &request.work_dir,
        &request.yt_dlp,
    )
    .await
    .err()
    .map(|error| format!("could not acquire the source media this stage needs: {error:#}"));
    let mut stages = Vec::new();
    for stage in decided {
        let (detector, needs_media) = match stage {
            Ok(report) => {
                stages.push(report);
                continue;
            }
            Err(stage) => stage,
        };
        let media_error = media_error.as_deref().filter(|_| needs_media);
        stages.push(
            match run_stage(&pool, &request, detector, media_error).await {
                Ok((outcome, message)) => StageReport {
                    detector: detector.to_string(),
                    outcome,
                    message,
                },
                Err(error) => StageReport {
                    detector: detector.to_string(),
                    outcome: StageOutcome::Failed,
                    message: Some(format!("{error:#}")),
                },
            },
        );
    }
    // Every stage committed its outputs (or failed) above; only then may media go.
    lease.end().await?;
    let media = release_processed_media(&pool, &request).await?;
    Ok(PlanRunReport {
        video_id: request.video_id,
        stages,
        media,
    })
}

/// Deletes the video's downloaded source media once no enabled media stage of any corpus
/// plan containing it still needs it, and files a later acquisition superseded (#127).
/// Does nothing while another run holds the media; that run releases it when it ends.
/// Local input files and media without an acquisition record are never deleted.
pub async fn release_processed_media(
    pool: &PgPool,
    request: &PlanRunRequest,
) -> anyhow::Result<MediaCleanup> {
    let Some(lock) = crate::media_acquisition::try_release_lock(pool, request.video_id).await?
    else {
        return Ok(MediaCleanup {
            deleted: Vec::new(),
            kept: Some("another run is using this media".to_string()),
        });
    };
    let kept = if request.keep_media {
        Some("kept on request".to_string())
    } else {
        media_still_needed(pool, request)
            .await
            .unwrap_or_else(|error| Some(format!("{error:#}")))
    };
    let deleted = lock
        .finish(
            kept.is_none()
                .then_some("every enabled media stage stored current output"),
        )
        .await?;
    Ok(MediaCleanup { deleted, kept })
}

/// Why the video's media must stay: an enabled media stage of some corpus plan containing
/// it is unavailable, unfinished, failed, or lacks current stored output.
async fn media_still_needed(
    pool: &PgPool,
    request: &PlanRunRequest,
) -> anyhow::Result<Option<String>> {
    use crate::detector_status::StageState;
    use crate::media_acquisition::MediaNeed;
    let corpora: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM corpora ORDER BY id")
        .fetch_all(pool)
        .await?;
    for corpus_id in corpora {
        if !crate::corpora::corpus_video_ids(pool, corpus_id)
            .await?
            .contains(&request.video_id)
        {
            continue;
        }
        let plan = video_plan(pool, corpus_id, request.video_id)
            .await
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let status =
            crate::detector_status::video_status(pool, corpus_id, request.video_id).await?;
        let request = PlanRunRequest {
            corpus_id,
            ..request.clone()
        };
        for planned in plan.detectors.iter().filter(|planned| {
            planned.enabled && MediaNeed::for_detector(&planned.detector) != MediaNeed::Nothing
        }) {
            let detector = planned.detector.as_str();
            if !planned.available {
                return Ok(Some(format!(
                    "{detector} is enabled but has no producer yet"
                )));
            }
            if status.stages.iter().any(|stage| {
                stage.detector == detector
                    && matches!(
                        stage.state,
                        StageState::Failed | StageState::Interrupted | StageState::Running
                    )
            }) {
                return Ok(Some(format!("{detector} has not finished successfully")));
            }
            if !existing_output(pool, &request, detector).await? {
                return Ok(Some(format!("{detector} has no current stored output")));
            }
        }
    }
    Ok(None)
}

async fn existing_output(
    pool: &PgPool,
    request: &PlanRunRequest,
    detector: &str,
) -> anyhow::Result<bool> {
    match detector {
        "captions" | "asr" => {
            let reprocess = stage_request(pool, request, detector).await?;
            let config = if detector == "captions" {
                serde_json::json!({ "enabled": true, "include_auto_captions": true, "languages": reprocess.caption_languages })
            } else {
                serde_json::json!({ "command": reprocess.transcriber_command, "args": reprocess.transcriber_args,
                    "timeoutSeconds": reprocess.transcriber_timeout_seconds })
            };
            let field = if detector == "captions" {
                "caption"
            } else {
                "asr"
            };
            // Only reuse producer/config-identical outputs. The other modality's settings
            // do not invalidate this one. Legacy output remains visible but is not assumed current.
            let streams = sqlx::query(
                "SELECT s.processing_config FROM transcript_streams s
                WHERE s.video_id = $1 AND s.processor_revision = $2
                  AND (($3 = 'captions' AND s.source_kind IN ('caption_manual', 'caption_auto'))
                    OR ($3 = 'asr' AND s.source_kind = 'asr'))
                  AND EXISTS(SELECT 1 FROM transcript_segments t WHERE t.stream_id = s.id)",
            )
            .bind(request.video_id)
            .bind(crate::provenance::PROCESSOR_SOURCE_REVISION)
            .bind(detector)
            .fetch_all(pool)
            .await?;
            for row in streams {
                let stored: serde_json::Value = row.try_get("processing_config")?;
                let matching = if field == "caption" {
                    stored.get(field) == Some(&config)
                } else {
                    stored.get("transcriberCommand") == config.get("command")
                        && stored.get("transcriberArgs") == config.get("args")
                        && stored.get("transcriberTimeoutSeconds") == config.get("timeoutSeconds")
                };
                if matching {
                    if detector == "asr" {
                        let Ok(current) =
                            crate::asr::producer_identity(reprocess.transcriber_command.as_deref())
                        else {
                            continue;
                        };
                        if stored.get("asrProducer") != Some(&current) {
                            continue;
                        }
                        // The transcribed media: the present file, or downloaded media
                        // released after processing (#127).
                        let media =
                            crate::media_acquisition::source_identity(pool, request.video_id)
                                .await?;
                        if media.is_some() && stored.get("input") == media.as_ref() {
                            return Ok(true);
                        }
                        continue;
                    }
                    if let Some(path) = stored["input"]["path"].as_str() {
                        if let Ok(current) =
                            crate::detector_status::file_identity(std::path::Path::new(path))
                        {
                            if stored.get("input") == Some(&current) {
                                return Ok(true);
                            }
                        }
                    }
                }
            }
            Ok(false)
        }
        // The scene producer checks exact input/config provenance itself; do not skip it
        // merely because an older run left scene rows behind.
        "scenes" => {
            crate::visual_processing::has_current_scene_output(pool, request.video_id).await
        }
        "ocr" => crate::ocr_processing::has_current_ocr_output(pool, request.video_id).await,
        "faces" => crate::face_processing::has_current_face_output(pool, request.video_id).await,
        "voices" => crate::voice_processing::has_current_voice_output(pool, request.video_id).await,
        // The translation stage reuses unchanged translations per span and target itself.
        "translate_spoken" | "translate_ocr" => Ok(false),
        "entities" => {
            let identity = stage_identity(pool, request.video_id, detector).await?;
            Ok(sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM detector_attempts
                WHERE video_id = $1 AND detector = $2 AND identity = $3 AND state = 'completed')",
            )
            .bind(request.video_id)
            .bind(detector)
            .bind(identity)
            .fetch_one(pool)
            .await?)
        }
        _ => anyhow::bail!("detector {detector} has no runner"),
    }
}

async fn stage_request(
    pool: &PgPool,
    request: &PlanRunRequest,
    detector: &str,
) -> anyhow::Result<crate::reprocessing::ReprocessRequest> {
    use crate::reprocessing::{ReprocessRequest, ReprocessStage};
    // A targeted retry uses the actual source's configured input settings, including an
    // explicitly configured native-whisperx compatibility command. Conflicting ASR
    // configurations cannot be silently resolved by choosing an arbitrary source.
    let rows = sqlx::query("SELECT DISTINCT s.caption, s.transcriber_command, s.transcriber_args, s.transcriber_timeout_seconds
        FROM corpus_subscriptions s JOIN corpus_subscription_items i ON i.subscription_id = s.id
        JOIN videos v ON v.id = $1 AND (v.source_url = i.source_url OR (v.youtube_id IS NOT NULL AND i.youtube_id = v.youtube_id))")
        .bind(request.video_id).fetch_all(pool).await?;
    let mut languages = std::collections::BTreeSet::new();
    let mut asr_configs = std::collections::BTreeSet::new();
    for row in rows {
        let caption: serde_json::Value = row.try_get("caption")?;
        if let Some(values) = caption.get("languages").and_then(|v| v.as_array()) {
            languages.extend(values.iter().filter_map(|v| v.as_str()).map(str::to_string));
        }
        let command: Option<String> = row.try_get("transcriber_command")?;
        let args: Vec<String> = row.try_get("transcriber_args")?;
        let timeout: Option<i64> = row.try_get("transcriber_timeout_seconds")?;
        asr_configs.insert(serde_json::to_string(
            &serde_json::json!({"command": command, "args": args, "timeout": timeout}),
        )?);
    }
    anyhow::ensure!(detector != "asr" || asr_configs.len() <= 1,
        "Multiple source ASR configurations request this video; configure a single compatibility provider before retrying (#73).");
    let config: serde_json::Value = match asr_configs.into_iter().next() {
        Some(value) => serde_json::from_str(&value)?,
        // No tracked source configures ASR (a directly added video): use the run's own.
        None => match &request.transcriber {
            Some(transcriber) => serde_json::json!({
                "command": transcriber.command,
                "args": transcriber.args,
                "timeout": transcriber.timeout_seconds,
            }),
            None => serde_json::Value::Null,
        },
    };
    Ok(ReprocessRequest {
        database_url: request.database_url.clone(),
        video_id: request.video_id,
        stage: if detector == "captions" {
            ReprocessStage::Captions
        } else {
            ReprocessStage::Asr
        },
        work_dir: request.work_dir.clone(),
        caption_languages: if languages.is_empty() {
            vec!["en".to_string()]
        } else {
            languages.into_iter().collect()
        },
        yt_dlp: request.yt_dlp.clone(),
        transcriber_command: config["command"].as_str().map(PathBuf::from),
        transcriber_args: config["args"]
            .as_array()
            .map(|v| {
                v.iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        transcriber_timeout_seconds: config["timeout"].as_u64(),
    })
}

async fn stage_identity(
    pool: &PgPool,
    video: Uuid,
    detector: &str,
) -> anyhow::Result<serde_json::Value> {
    if detector == "voices" {
        let path: Option<String> =
            sqlx::query_scalar("SELECT local_video_path FROM videos WHERE id = $1")
                .bind(video)
                .fetch_one(pool)
                .await?;
        let input = path
            .as_deref()
            .filter(|p| std::path::Path::new(p).is_file())
            .map(|p| crate::detector_status::file_identity(std::path::Path::new(p)))
            .transpose()?;
        return Ok(
            serde_json::json!({"detector":detector,"input":input,"settings":crate::voice_processing::settings(),
            "producerRevision":crate::voice_processing::AUDIO_ANALYSIS_REVISION,"modelVersion":crate::voice_processing::VOICE_MODEL_VERSION}),
        );
    }
    if detector == "faces" {
        let path: Option<String> =
            sqlx::query_scalar("SELECT local_video_path FROM videos WHERE id = $1")
                .bind(video)
                .fetch_one(pool)
                .await?;
        let input = path
            .as_deref()
            .filter(|p| std::path::Path::new(p).is_file())
            .map(|p| crate::detector_status::file_identity(std::path::Path::new(p)))
            .transpose()?;
        return Ok(
            serde_json::json!({ "detector": detector, "input": input, "config": crate::face_processing::FaceAnalysisConfig::default(), "modelVersion": crate::face_processing::FACE_MODEL_VERSION }),
        );
    }
    if detector == "scenes" {
        let path: Option<String> =
            sqlx::query_scalar("SELECT local_video_path FROM videos WHERE id = $1")
                .bind(video)
                .fetch_one(pool)
                .await?;
        let input = path
            .as_deref()
            .filter(|p| std::path::Path::new(p).is_file())
            .map(|p| crate::detector_status::file_identity(std::path::Path::new(p)))
            .transpose()?;
        return Ok(serde_json::json!({ "detector": detector, "input": input,
            "producerRevision": crate::visual_processing::VISUAL_ANALYSIS_SCENE_REVISION,
            "model": "scenedetect-core:content", "threshold": 27.0, "minSceneLen": 15 }));
    }
    if detector == "ocr" {
        let input = crate::media_acquisition::source_input_hash(pool, video).await?;
        return Ok(serde_json::json!({ "detector": detector, "input": input,
            "producerRevision": crate::visual_processing::VISUAL_ANALYSIS_SCENE_REVISION,
            "model": crate::ocr_processing::OCR_MODEL,
            "modelVersion": crate::ocr_processing::OCR_MODEL_VERSION,
            "configuration": crate::ocr_processing::OCR_CONFIG_VERSION,
            "sceneThresholdBits": crate::visual_processing::DEFAULT_CONTENT_THRESHOLD.to_bits(),
            "minimumSceneFrames": crate::visual_processing::DEFAULT_MIN_SCENE_LEN }));
    }
    if let Some(modality) = crate::translation::TranslationModality::from_detector(detector) {
        let input = crate::translation::source_identity(pool, video, modality).await?;
        return Ok(serde_json::json!({ "detector": detector, "input": input,
            "producerRevision": crate::translation::NATIVE_WHISPERX_REVISION }));
    }
    let stream = crate::entities::transcript_stream_for(pool, video).await?;
    // Include source IDs, alignment and language, not just row counts/text. Replacing rows
    // or choosing another preferred transcript must not reuse mentions of deleted evidence.
    let input: String = sqlx::query_scalar(
        "SELECT md5(coalesce(jsonb_agg(jsonb_build_array(id, text, start_seconds, end_seconds, language) ORDER BY id)::text, '[]'))
        FROM (SELECT id, text, start_seconds, end_seconds, language FROM transcript_segments WHERE stream_id = $2
            UNION ALL SELECT id, text, start_seconds, end_seconds, language FROM visual_text_tracks WHERE video_id = $1) evidence",
    ).bind(video).bind(stream).fetch_one(pool).await?;
    Ok(serde_json::json!({ "detector": detector, "input": input,
        "producerRevision": crate::entities::ENTITY_PRODUCER_VERSION,
        "model": crate::entities::ENTITY_MODEL, "minConfidence": crate::entities::MIN_ENTITY_CONFIDENCE }))
}

async fn run_stage(
    pool: &PgPool,
    request: &PlanRunRequest,
    detector: &str,
    media_error: Option<&str>,
) -> anyhow::Result<(StageOutcome, Option<String>)> {
    // Captions and ASR run through ingest, which records its own attempts and acquires
    // ASR audio itself (reusing what the plan acquired).
    if matches!(detector, "captions" | "asr") {
        return run_stage_inner(pool, request, detector).await;
    }
    let identity = stage_identity(pool, request.video_id, detector).await?;
    let attempt =
        crate::detector_status::Attempt::begin(pool, request.video_id, detector, &identity).await?;
    let mut result = match media_error {
        // Never report a stage processed when its media could not be acquired.
        Some(error)
            if crate::media_acquisition::MediaNeed::for_detector(detector)
                != crate::media_acquisition::MediaNeed::Nothing =>
        {
            Err(anyhow::anyhow!("{error}"))
        }
        _ => run_stage_inner(pool, request, detector).await,
    };
    if result.is_ok() && stage_identity(pool, request.video_id, detector).await? != identity {
        result = Err(anyhow::anyhow!(
            "{detector} input changed during processing; retry the stage"
        ));
    }
    let (state, message) = match &result {
        Ok((StageOutcome::Skipped, message)) => ("skipped", message.clone()),
        Ok((_, message)) => ("completed", message.clone()),
        Err(error) => ("failed", Some(format!("{error:#}"))),
    };
    attempt.finish(pool, state, message.as_deref()).await?;
    result
}

async fn run_stage_inner(
    pool: &PgPool,
    request: &PlanRunRequest,
    detector: &str,
) -> anyhow::Result<(StageOutcome, Option<String>)> {
    use crate::reprocessing::reprocess_video;
    match detector {
        "captions" | "asr" => {
            reprocess_video(stage_request(pool, request, detector).await?).await?;
            let status =
                crate::detector_status::video_status(pool, request.corpus_id, request.video_id)
                    .await?;
            if let Some(failed) = status.stages.iter().find(|s| {
                s.detector == detector
                    && matches!(
                        s.state,
                        crate::detector_status::StageState::Failed
                            | crate::detector_status::StageState::Skipped
                            | crate::detector_status::StageState::Interrupted
                    )
            }) {
                if matches!(failed.state, crate::detector_status::StageState::Skipped) {
                    return Ok((StageOutcome::Skipped, failed.message.clone()));
                }
                anyhow::bail!(
                    "{}",
                    failed
                        .message
                        .as_deref()
                        .unwrap_or("producer returned no evidence")
                );
            }
            if crate::detector_status::output_count(pool, request.video_id, detector).await? == 0 {
                anyhow::bail!("the producer finished without storing a {detector} transcript");
            }
            Ok((StageOutcome::Completed, None))
        }
        "scenes" => {
            let report =
                crate::visual_processing::analyze_stored_video_scenes(pool, request.video_id)
                    .await?;
            Ok((
                StageOutcome::Completed,
                Some(format!("{} scenes", report.scenes.len())),
            ))
        }
        "ocr" => {
            let report = crate::ocr_processing::analyze_stored_video_ocr(
                pool,
                crate::ocr_processing::OcrAnalysisRequest {
                    video_id: request.video_id,
                    model_dir: request.model_dir.clone(),
                    refresh: request.refresh,
                },
            )
            .await?;
            Ok((
                if report.reused {
                    StageOutcome::Reused
                } else {
                    StageOutcome::Completed
                },
                Some(format!(
                    "{} OCR observations, {} text tracks from {} representative frames",
                    report.observations, report.tracks, report.sampled_frames
                )),
            ))
        }
        "voices" => {
            let report = crate::voice_processing::analyze_stored_video_voices(
                pool,
                crate::voice_processing::VoiceAnalysisRequest {
                    video_id: request.video_id,
                    model_dir: request.model_dir.clone(),
                    refresh: request.refresh,
                },
            )
            .await?;
            crate::voice_matching::match_corpus_voices(pool, request.corpus_id)
                .await
                .map_err(|error| {
                    anyhow::anyhow!(
                        "voice observations are retained, but cross-video voice matching failed: {error:#}"
                    )
                })?;
            crate::person_names::infer_person_names(pool, request.corpus_id)
                .await
                .map_err(|error| {
                    anyhow::anyhow!(
                        "voice matches are retained, but person name inference failed: {error:#}"
                    )
                })?;
            Ok((
                if report.reused {
                    StageOutcome::Reused
                } else {
                    StageOutcome::Completed
                },
                Some(format!(
                    "{} speaker observations in {} inferred tracks",
                    report.observations, report.tracks
                )),
            ))
        }
        "faces" => {
            let report = crate::face_processing::analyze_stored_video_faces(
                pool,
                crate::face_processing::FaceAnalysisRequest {
                    video_id: request.video_id,
                    model_dir: request.model_dir.clone(),
                    config: Default::default(),
                    refresh: request.refresh,
                },
            )
            .await?;
            crate::face_matching::match_corpus_faces(pool,request.corpus_id).await
                .map_err(|error|anyhow::anyhow!("face observations are retained, but automatic corpus matching failed: {error:#}"))?;
            crate::person_names::infer_person_names(pool, request.corpus_id)
                .await
                .map_err(|error| {
                    anyhow::anyhow!(
                        "face matches are retained, but person name inference failed: {error:#}"
                    )
                })?;
            // New face people can change face-to-voice link suggestions.
            crate::voice_matching::match_corpus_voices(pool, request.corpus_id)
                .await
                .map_err(|error| {
                    anyhow::anyhow!(
                        "face matches are retained, but face-to-voice suggestions failed: {error:#}"
                    )
                })?;
            Ok((
                if report.reused {
                    StageOutcome::Reused
                } else {
                    StageOutcome::Completed
                },
                Some(format!(
                    "{} face observations, {} tracks from {} sampled frames",
                    report.observations, report.tracks, report.sampled_frames
                )),
            ))
        }
        "entities" => {
            let report = crate::entities::extract_video_entities(
                pool,
                request.video_id,
                request.model_dir.clone(),
                true,
            )
            .await?;
            crate::person_names::infer_person_names(pool, request.corpus_id)
                .await
                .map_err(|error| {
                    anyhow::anyhow!(
                        "entity mentions are retained, but person name inference failed: {error:#}"
                    )
                })?;
            let events =
                crate::event_extraction::extract_video_event_claims(pool, request.video_id)
                    .await
                    .map_err(|error| {
                        anyhow::anyhow!(
                    "entity mentions are retained, but event claim suggestion failed: {error:#}"
                )
                    })?;
            Ok((
                StageOutcome::Completed,
                Some(format!(
                    "{} mentions, {} new unreviewed event claims",
                    report.mentions, events.claims_suggested
                )),
            ))
        }
        "translate_spoken" | "translate_ocr" => {
            let modality = crate::translation::TranslationModality::from_detector(detector)
                .expect("translation detector");
            let plan = video_plan(pool, request.corpus_id, request.video_id).await?;
            let targets = plan
                .detectors
                .iter()
                .find(|planned| planned.detector == detector)
                .map(|planned| planned.target_languages.clone())
                .unwrap_or_default();
            if targets.is_empty() {
                return Ok((
                    StageOutcome::Skipped,
                    Some("Select at least one target language for this translation.".into()),
                ));
            }
            let report = crate::translation::translate_video_modality(
                pool,
                request.video_id,
                modality,
                &targets,
                match &request.translation_provider {
                    Some(factory) => (factory.0)(),
                    None => {
                        crate::translation::native_provider(request.model_dir.join("translation"))
                    }
                },
                request.refresh,
            )
            .await?;
            let summary = report
                .targets
                .iter()
                .map(|target| {
                    format!(
                        "{}: {}{}",
                        target.target_language,
                        target.state,
                        target
                            .message
                            .as_deref()
                            .map(|m| format!(" ({m})"))
                            .unwrap_or_default()
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            let any = |state: &str| report.targets.iter().any(|t| t.state == state);
            if any("failed") {
                anyhow::bail!("{summary}");
            }
            let outcome = if any("completed") {
                StageOutcome::Completed
            } else if any("reused") {
                StageOutcome::Reused
            } else if report.targets.iter().all(|t| t.state == "unavailable") {
                StageOutcome::Unavailable
            } else {
                StageOutcome::Skipped
            };
            Ok((outcome, Some(summary)))
        }
        _ => anyhow::bail!("detector {detector} has no runner"),
    }
}
