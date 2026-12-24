//! Detector profiles and effective per-video detector plans (Atlas 2.3, 2.6, 2.8, 2.10; #63).
//!
//! A corpus supplies the default selection. A tracked source of the corpus may switch single
//! detectors on or off relative to that default, and a video may be overridden within the corpus
//! only. A video's inherited plan is the union of every applicable contributor (each tracked
//! source that discovered it, plus the corpus default when the video was added directly or has
//! no tracked source). Detector algorithms stay in their owning capability repositories; this
//! module only configures and previews the producers this repository already integrates, and
//! `run` executes a video's plan.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

mod run;

pub use run::{
    release_processed_media, run_video_plan, MediaCleanup, PlanRunReport, PlanRunRequest,
    StageOutcome, StageReport, TranscriberConfig,
};

/// One analysis capability that can be requested for a video.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectorInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub producer: &'static str,
    /// Whether this repository can run the producer today.
    pub available: bool,
    /// Why the detector cannot run, or what it needs.
    pub note: Option<&'static str>,
    /// Whether the detector takes target languages.
    pub takes_languages: bool,
}

const TRANSLATION_NOTE: &str = "Translates between en, de, fr, es, it, pt, nl and pl (other pairs pivot through English); other languages are reported unavailable. Pinned free OPUS-MT models download on first run.";

pub const DETECTORS: &[DetectorInfo] = &[
    DetectorInfo {
        id: "captions",
        label: "YouTube captions",
        producer: "yt-dlp captions",
        available: true,
        note: None,
        takes_languages: false,
    },
    DetectorInfo {
        id: "asr",
        label: "Speech transcription (ASR)",
        producer: "external transcriber command (Whisper-compatible)",
        available: true,
        note: Some("Needs a Whisper-compatible transcriber on PATH."),
        takes_languages: false,
    },
    DetectorInfo {
        id: "scenes",
        label: "Scene detection",
        producer: "visual-analysis scenedetect-core:content",
        available: true,
        note: Some("Needs the video's media retained locally."),
        takes_languages: false,
    },
    DetectorInfo {
        id: "faces", label: "Faces and within-video tracks", producer: "visual-analysis YuNet + SFace", available: true,
        note: Some("Samples retained video once per second; needs ONNX Runtime API 24. Pinned free models download only on request."), takes_languages: false,
    },
    DetectorInfo {
        id: "voices", label: "Voices and within-video speaker tracks", producer: "audio-analysis WeSpeaker + diarization", available: true,
        note: Some("Needs retained audio and ONNX Runtime API 24. Pinned free speaker model downloads on request; speaker labels are inferred."), takes_languages: false,
    },
    DetectorInfo {
        id: "ocr",
        label: "On-screen text (OCR)",
        producer: "visual-analysis scene-aware OCR / TrOCR ONNX",
        available: true,
        note: Some("Samples representative scene frames; downloads the printed-text model when first requested. Needs video media and ONNX Runtime API 24."),
        takes_languages: false,
    },
    DetectorInfo {
        id: "entities",
        label: "Named entities",
        producer: "nlp-stack text-linguistics distilbert-multilingual-ner-hrl",
        available: true,
        note: None,
        takes_languages: false,
    },
    DetectorInfo {
        id: "translate_spoken",
        label: "Translate spoken transcript",
        producer: "native-whisperx OPUS-MT (Marian, Candle)",
        available: true,
        note: Some(TRANSLATION_NOTE),
        takes_languages: true,
    },
    DetectorInfo {
        id: "translate_ocr",
        label: "Translate on-screen text",
        producer: "native-whisperx OPUS-MT (Marian, Candle)",
        available: true,
        note: Some(TRANSLATION_NOTE),
        takes_languages: true,
    },
];

pub fn detector(id: &str) -> Option<&'static DetectorInfo> {
    DETECTORS.iter().find(|detector| detector.id == id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    Corpus,
    Source,
    Video,
}

impl ScopeKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Corpus => "corpus",
            Self::Source => "source",
            Self::Video => "video",
        }
    }
}

/// An explicit setting of one detector in one scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectorSetting {
    pub detector: String,
    pub enabled: bool,
    #[serde(default)]
    pub target_languages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceProfile {
    pub source_id: Uuid,
    pub name: Option<String>,
    pub source_url: String,
    pub settings: Vec<DetectorSetting>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusDetectorProfiles {
    pub detectors: &'static [DetectorInfo],
    pub corpus: Vec<DetectorSetting>,
    pub sources: Vec<SourceProfile>,
}

#[derive(Debug, thiserror::Error)]
pub enum DetectorError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl From<sqlx::Error> for DetectorError {
    fn from(error: sqlx::Error) -> Self {
        Self::Other(error.into())
    }
}

/// Replaces the explicit settings of one scope. For a source or video, detectors left out
/// inherit again; for the corpus, detectors left out are off.
pub async fn set_scope_settings(
    pool: &PgPool,
    corpus_id: Uuid,
    scope: ScopeKind,
    scope_id: Uuid,
    settings: &[DetectorSetting],
) -> Result<(), DetectorError> {
    require_scope(pool, corpus_id, scope, scope_id).await?;
    let mut seen = BTreeSet::new();
    for setting in settings {
        let info = detector(&setting.detector).ok_or_else(|| {
            DetectorError::Invalid(format!("unknown detector {}", setting.detector))
        })?;
        if !seen.insert(setting.detector.as_str()) {
            return Err(DetectorError::Invalid(format!(
                "detector {} is listed twice",
                setting.detector
            )));
        }
        if !info.takes_languages && !setting.target_languages.is_empty() {
            return Err(DetectorError::Invalid(format!(
                "detector {} does not take target languages",
                setting.detector
            )));
        }
    }
    let mut tx = pool.begin().await?;
    sqlx::query(
        "DELETE FROM detector_settings WHERE corpus_id = $1 AND scope_kind = $2 AND scope_id = $3",
    )
    .bind(corpus_id)
    .bind(scope.as_str())
    .bind(scope_id)
    .execute(&mut *tx)
    .await?;
    for setting in settings {
        sqlx::query(
            "INSERT INTO detector_settings
               (corpus_id, scope_kind, scope_id, detector, enabled, target_languages)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(corpus_id)
        .bind(scope.as_str())
        .bind(scope_id)
        .bind(&setting.detector)
        .bind(setting.enabled)
        .bind(normalize_languages(&setting.target_languages))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

fn normalize_languages(languages: &[String]) -> Vec<String> {
    languages
        .iter()
        .map(|language| language.trim().to_lowercase())
        .filter(|language| !language.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

async fn require_scope(
    pool: &PgPool,
    corpus_id: Uuid,
    scope: ScopeKind,
    scope_id: Uuid,
) -> Result<(), DetectorError> {
    let exists =
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM corpora WHERE id = $1)")
            .bind(corpus_id)
            .fetch_one(pool)
            .await?;
    if !exists {
        return Err(DetectorError::NotFound("corpus not found".to_string()));
    }
    let belongs = match scope {
        ScopeKind::Corpus => scope_id == corpus_id,
        ScopeKind::Source => {
            crate::corpora::source_belongs_to_corpus(pool, corpus_id, scope_id).await?
        }
        ScopeKind::Video => crate::corpora::corpus_video_ids(pool, corpus_id)
            .await?
            .contains(&scope_id),
    };
    if !belongs {
        return Err(DetectorError::NotFound(format!(
            "{} is not part of this corpus",
            scope.as_str()
        )));
    }
    Ok(())
}

async fn scope_settings(
    pool: &PgPool,
    corpus_id: Uuid,
    scope: ScopeKind,
) -> anyhow::Result<BTreeMap<Uuid, Vec<DetectorSetting>>> {
    let rows = sqlx::query(
        "SELECT scope_id, detector, enabled, target_languages FROM detector_settings
         WHERE corpus_id = $1 AND scope_kind = $2 ORDER BY detector",
    )
    .bind(corpus_id)
    .bind(scope.as_str())
    .fetch_all(pool)
    .await?;
    let mut settings: BTreeMap<Uuid, Vec<DetectorSetting>> = BTreeMap::new();
    for row in rows {
        settings
            .entry(row.try_get("scope_id")?)
            .or_default()
            .push(DetectorSetting {
                detector: row.try_get("detector")?,
                enabled: row.try_get("enabled")?,
                target_languages: row.try_get("target_languages")?,
            });
    }
    Ok(settings)
}

pub async fn corpus_profiles(
    pool: &PgPool,
    corpus_id: Uuid,
) -> Result<CorpusDetectorProfiles, DetectorError> {
    require_scope(pool, corpus_id, ScopeKind::Corpus, corpus_id).await?;
    let mut corpus = scope_settings(pool, corpus_id, ScopeKind::Corpus).await?;
    let mut sources = scope_settings(pool, corpus_id, ScopeKind::Source).await?;
    let source_rows = sqlx::query(
        "SELECT s.id, s.name, s.source_url FROM corpus_source_memberships m
         JOIN corpus_subscriptions s ON s.id = m.subscription_id
         WHERE m.corpus_id = $1 ORDER BY s.name NULLS LAST, s.source_url",
    )
    .bind(corpus_id)
    .fetch_all(pool)
    .await?;
    let mut profiles = Vec::new();
    for row in source_rows {
        let source_id: Uuid = row.try_get("id")?;
        profiles.push(SourceProfile {
            source_id,
            name: row.try_get("name")?,
            source_url: row.try_get("source_url")?,
            settings: sources.remove(&source_id).unwrap_or_default(),
        });
    }
    Ok(CorpusDetectorProfiles {
        detectors: DETECTORS,
        corpus: corpus.remove(&corpus_id).unwrap_or_default(),
        sources: profiles,
    })
}

/// A profile that requested a detector for a video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanContributor {
    /// `corpus` or `source`.
    pub kind: String,
    pub id: Uuid,
    pub name: Option<String>,
    /// Whether the request comes from an explicit setting of this scope rather than inherited
    /// from the corpus default.
    pub explicit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedDetector {
    pub detector: String,
    pub label: String,
    pub available: bool,
    pub note: Option<String>,
    /// Result of inheritance (union over contributors), before any video override.
    pub inherited: bool,
    /// Explicit video override within this corpus, if any.
    pub video_override: Option<bool>,
    pub enabled: bool,
    pub contributors: Vec<PlanContributor>,
    pub target_languages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDetectorPlan {
    pub corpus_id: Uuid,
    pub video_id: Uuid,
    pub added_directly: bool,
    pub sources: Vec<PlanContributor>,
    pub detectors: Vec<PlannedDetector>,
    pub video_overrides: Vec<DetectorSetting>,
}

/// Resolves the effective detector plan of one video inside one corpus.
pub async fn video_plan(
    pool: &PgPool,
    corpus_id: Uuid,
    video_id: Uuid,
) -> Result<VideoDetectorPlan, DetectorError> {
    require_scope(pool, corpus_id, ScopeKind::Video, video_id).await?;
    let added_directly = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM corpus_video_memberships WHERE corpus_id = $1 AND video_id = $2)",
    )
    .bind(corpus_id)
    .bind(video_id)
    .fetch_one(pool)
    .await?;
    let source_rows = sqlx::query(
        "SELECT DISTINCT s.id, s.name
         FROM corpus_source_memberships sm
         JOIN corpus_subscriptions s ON s.id = sm.subscription_id
         JOIN corpus_subscription_items i ON i.subscription_id = sm.subscription_id
         JOIN videos v ON v.id = $2
           AND (v.source_url = i.source_url OR (v.youtube_id IS NOT NULL AND i.youtube_id = v.youtube_id))
         WHERE sm.corpus_id = $1
         ORDER BY s.name NULLS LAST, s.id",
    )
    .bind(corpus_id)
    .bind(video_id)
    .fetch_all(pool)
    .await?;
    let sources = source_rows
        .into_iter()
        .map(|row| {
            Ok(PlanContributor {
                kind: "source".to_string(),
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                explicit: false,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    let corpus_settings = scope_settings(pool, corpus_id, ScopeKind::Corpus)
        .await?
        .remove(&corpus_id)
        .unwrap_or_default();
    let source_settings = scope_settings(pool, corpus_id, ScopeKind::Source).await?;
    let video_overrides = scope_settings(pool, corpus_id, ScopeKind::Video)
        .await?
        .remove(&video_id)
        .unwrap_or_default();

    let corpus_name = sqlx::query_scalar::<_, String>("SELECT name FROM corpora WHERE id = $1")
        .bind(corpus_id)
        .fetch_one(pool)
        .await?;
    let mut contributors: Vec<(PlanContributor, &[DetectorSetting])> = Vec::new();
    if added_directly || sources.is_empty() {
        contributors.push((
            PlanContributor {
                kind: "corpus".to_string(),
                id: corpus_id,
                name: Some(corpus_name),
                explicit: true,
            },
            &[],
        ));
    }
    for source in &sources {
        let settings = source_settings
            .get(&source.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        contributors.push((source.clone(), settings));
    }

    let find = |settings: &[DetectorSetting], id: &str| -> Option<DetectorSetting> {
        settings.iter().find(|s| s.detector == id).cloned()
    };
    let detectors = DETECTORS
        .iter()
        .map(|info| {
            let corpus_default = find(&corpus_settings, info.id);
            let mut requested_by = Vec::new();
            let mut languages = BTreeSet::new();
            for (contributor, own) in &contributors {
                let (setting, explicit) = match find(own, info.id) {
                    Some(setting) => (Some(setting), true),
                    None => (corpus_default.clone(), contributor.kind == "corpus"),
                };
                if let Some(setting) = setting.filter(|setting| setting.enabled) {
                    languages.extend(setting.target_languages);
                    requested_by.push(PlanContributor {
                        explicit,
                        ..contributor.clone()
                    });
                }
            }
            let inherited = !requested_by.is_empty();
            let override_setting = find(&video_overrides, info.id);
            let enabled = override_setting
                .as_ref()
                .map_or(inherited, |setting| setting.enabled);
            let target_languages = match &override_setting {
                Some(setting) if setting.enabled && !setting.target_languages.is_empty() => {
                    setting.target_languages.clone()
                }
                _ if enabled => languages.into_iter().collect(),
                _ => Vec::new(),
            };
            PlannedDetector {
                detector: info.id.to_string(),
                label: info.label.to_string(),
                available: info.available,
                note: info.note.map(str::to_string),
                inherited,
                video_override: override_setting.map(|setting| setting.enabled),
                enabled,
                contributors: requested_by,
                target_languages,
            }
        })
        .collect();

    Ok(VideoDetectorPlan {
        corpus_id,
        video_id,
        added_directly,
        sources,
        detectors,
        video_overrides,
    })
}
