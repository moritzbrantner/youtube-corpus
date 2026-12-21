pub mod annotations;
pub mod api_surface;
pub mod api_types;
pub mod asr;
pub mod backfill;
pub mod benchmark;
pub mod caption_passages;
pub mod captions;
pub mod citations;
pub mod cli;
pub mod config;
pub mod corpora;
pub mod corpus_export;
pub mod corpus_stats;
pub mod db;
#[doc(hidden)]
pub mod db_time;
pub mod detector_status;
pub mod detectors;
pub mod diagnostics;
pub mod discovery;
pub mod embeddings;
pub mod entities;
pub mod evaluation;
pub mod event_extraction;
pub mod events;
pub mod face_matching;
pub mod face_processing;
pub mod identities;
pub mod ingest;
pub mod media_acquisition;
pub mod media_evidence;
pub mod media_extracts;
pub mod multimodal;
pub mod ocr_processing;
pub mod person_names;
pub mod processing_workflows;
pub mod processing_workflows_web;
pub mod provenance;
pub mod reembed;
pub mod reprocessing;
pub mod research_quality_web;
pub mod research_web;
pub mod search;
pub mod search_index;
pub mod source_monitor;
pub mod source_span_export;
pub mod sponsorblock;
pub mod status;
pub mod subscriptions;
pub mod transcript_quality;
pub mod transcript_triage;
pub mod transcript_triage_bench;
pub mod transcript_triage_store;
pub mod translation;
pub mod video_analysis_web;
pub mod video_inspection;
pub mod visual_processing;
pub mod visual_timeline;
pub mod voice_matching;
pub mod voice_processing;
pub mod web;
pub mod workflow;
pub mod youtube;
pub mod yt_dlp;
pub mod yt_dlp_bridge_web;

pub use annotations::{
    create_annotation, list_annotations, AnnotationSourceKind, CreateAnnotationRequest,
    ResearchAnnotation,
};
pub use config::{
    AppConfig, BrowserCookieSource, CaptionConfig, CorpusSource, SearchMode, SourceKind,
    YtDlpConfig,
};
pub use discovery::{
    canonicalize_youtube_target, claim_next_discovery, claim_next_discovery_with_lease,
    complete_discovery, discovery_schema_available, enqueue_discovery, extract_youtube_targets,
    fail_discovery, list_discovery_evidence, list_frontier, record_ingest_discoveries,
    workflow_input, DiscoveredYouTubeTarget, DiscoveryEvidence, DiscoveryKind, DiscoveryMethod,
    DiscoveryPolicy, DiscoveryState, DiscoveryTarget, DiscoveryWorkflowInput,
    EnqueueDiscoveryRequest, DEFAULT_CLAIM_LEASE_SECONDS, DISCOVERY_WORKFLOW_ID,
};
pub use evaluation::{
    list_cases as list_evaluation_cases, record_judgment, run_evaluation, EvaluationCase,
    EvaluationRunReport, EvaluationTarget, RecordJudgmentRequest,
};
pub use ingest::{ingest_corpus, IngestReport};
pub use multimodal::{
    begin_processing_run, link_face_observation_to_track, link_voice_observation_to_track,
    list_face_observations, list_voice_observations, upsert_face_observation, upsert_face_track,
    upsert_voice_observation, upsert_voice_track, BeginProcessingRunRequest, BoundingBox,
    FaceObservation, FaceTrack, MediaModality, MediaProcessingRun, ProcessingProvenance,
    UpsertFaceObservationRequest, UpsertFaceTrackRequest, UpsertVoiceObservationRequest,
    UpsertVoiceTrackRequest, VoiceObservation, VoiceTrack,
};
pub use reprocessing::{reprocess_video, ReprocessReport, ReprocessRequest, ReprocessStage};
pub use search::{search_corpus, SearchReport, SearchRequest};
pub use source_span_export::{
    export_source_span_batch, SourceLocatorV1, SourceProducerV1, SourceRecordV1, SourceSpanBatchV1,
    SourceSpanRecordV1,
};
pub use status::{corpus_status, list_videos, CorpusStatusReport, VideoStatus};
pub use subscriptions::{
    add_subscription, check_subscriptions, list_subscriptions, CheckSubscriptionsReport,
    Subscription,
};
pub use transcript_quality::{
    list_corpus_quality, list_video_quality, refresh_corpus_quality, refresh_video_quality,
    TranscriptQualitySummary,
};
pub use visual_processing::{
    analyze_and_persist_scenes, analyze_and_persist_scenes_exact, analyze_stored_video_scenes,
    analyze_stored_video_scenes_exact, SceneAnalysisReport, SceneAnalysisRequest,
    VISUAL_ANALYSIS_SCENE_REVISION,
};
pub use visual_timeline::{
    begin_visual_processing_run, list_video_scenes, list_visual_text_tracks, upsert_video_scene,
    upsert_visual_text_observation, upsert_visual_text_track, BeginVisualProcessingRunRequest,
    UpsertVideoSceneRequest, UpsertVisualTextObservationRequest, UpsertVisualTextTrackRequest,
    VideoScene, VisualBoundingBox, VisualProcessingKind, VisualTextObservation, VisualTextRole,
    VisualTextTrack,
};

pub use media_evidence::{
    export_media_evidence_batch, export_media_evidence_batch_for_scene_run, BoundingBoxV1,
    EvidenceProducerV1, EvidenceVideoV1, MediaEvidenceBatchV1, OcrObservationEvidenceV1,
    OcrTrackEvidenceV1, ProcessingEvidenceV1, SceneEvidenceV1, SponsorBlockEvidenceV1,
    SponsorBlockSegmentEvidenceV1, MEDIA_EVIDENCE_SCHEMA, MEDIA_EVIDENCE_VERSION_V1,
};
pub use sponsorblock::{
    fetch_sponsorblock_snapshot, latest_sponsorblock_snapshot, parse_hash_response,
    persist_sponsorblock_snapshot, refresh_sponsorblock_for_video, SponsorBlockSegment,
    SponsorBlockSnapshot, DEFAULT_SPONSORBLOCK_CATEGORIES, SPONSORBLOCK_API_BASE,
    SPONSORBLOCK_ATTRIBUTION, SPONSORBLOCK_DATA_LICENSE,
};

/// Lowercase hexadecimal encoding of a digest (sha2 0.11 digests no longer implement `LowerHex`).
pub(crate) fn lower_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(
        String::with_capacity(bytes.len() * 2),
        |mut output, byte| {
            let _ = write!(output, "{byte:02x}");
            output
        },
    )
}
