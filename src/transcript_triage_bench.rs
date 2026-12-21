//! Offline triage benchmark over caption fixtures (#193).
//!
//! Compares three ways to rank passages for marked queries:
//!
//! - `baseline`: what the corpus indexes today (rolling captions as #92 passages, other
//!   streams as stored), original text, BM25;
//! - `normalizedDedup`: indexing views of candidates after duplicate grouping, no masks;
//! - `normalizedDedupMasks`: as above, plus SponsorBlock masks.
//!
//! Every mode reports wall time, throughput, indexed tokens and the token reduction against the
//! baseline, plus recall@k and false exclusions of manually marked relevant passages. Numbers
//! are measurements, not gates.

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use text_transcripts::TranscriptSegmentContract;

use crate::transcript_triage::{
    bm25_rank, fingerprint_stream, triage_streams, CorpusTriage, MaskInterval, StreamProducer,
    TriageConfig, TriageSegment, TriageStream, VideoMasks,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TriageFixture {
    #[serde(default)]
    pub description: String,
    pub videos: Vec<FixtureVideo>,
    pub queries: Vec<FixtureQuery>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FixtureVideo {
    pub video_id: String,
    #[serde(default)]
    pub channel_id: Option<String>,
    pub language: String,
    /// `caption_auto` cues are rolling and become #92 passages; others are indexed as given.
    pub source_kind: String,
    pub cues: Vec<FixtureCue>,
    #[serde(default)]
    pub sponsorblock: Vec<FixtureMask>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureCue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureMask {
    pub category: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FixtureQuery {
    pub id: String,
    pub query: String,
    pub relevant: Vec<RelevantMark>,
}

/// A relevant passage: any segment of `video_id` whose original text contains `contains`
/// (case-insensitive).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelevantMark {
    pub video_id: String,
    pub contains: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageBenchReport {
    pub fixture: String,
    pub representation: String,
    pub top_k: usize,
    pub videos: usize,
    pub raw_cues: usize,
    pub segments: usize,
    pub duplicate_groups: usize,
    /// Every original segment text is kept byte-for-byte and every view maps back into it.
    pub originals_recoverable: bool,
    pub modes: Vec<ModeReport>,
    /// Peak resident memory of this process (`VmHWM`), when the platform reports it.
    pub peak_rss_kib: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeReport {
    pub mode: String,
    pub elapsed_ms: f64,
    pub segments_per_second: f64,
    pub indexed_segments: usize,
    pub indexed_tokens: usize,
    /// `1 - indexed_tokens / baseline indexed_tokens`.
    pub token_reduction: f64,
    pub relevant_marks: usize,
    pub recalled_marks: usize,
    pub recall_at_k: f64,
    /// Relevant marks none of whose matching segments is indexed in this mode.
    pub false_exclusions: Vec<String>,
}

pub fn load_fixture(path: &Path) -> anyhow::Result<TriageFixture> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| anyhow::anyhow!("failed to read {}: {error}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|error| anyhow::anyhow!("invalid triage fixture {}: {error}", path.display()))
}

/// Streams as the corpus would store them, and masks per video.
pub fn fixture_streams(fixture: &TriageFixture) -> anyhow::Result<(Vec<TriageStream>, VideoMasks)> {
    let mut streams = Vec::new();
    let mut masks = HashMap::new();
    for video in &fixture.videos {
        let segments = if video.source_kind == "caption_auto" {
            let cues = video
                .cues
                .iter()
                .enumerate()
                .map(|(index, cue)| {
                    let mut contract = TranscriptSegmentContract::new(index as u64, &cue.text);
                    contract.start_seconds = Some(cue.start);
                    contract.end_seconds = Some(cue.end);
                    contract
                })
                .collect::<Vec<_>>();
            crate::caption_passages::build_passages(&cues)?
                .into_iter()
                .map(|passage| (passage.start_seconds, passage.end_seconds, passage.text))
                .collect::<Vec<_>>()
        } else {
            video
                .cues
                .iter()
                .map(|cue| (Some(cue.start), Some(cue.end), cue.text.clone()))
                .collect()
        };
        let stream_id = format!("{}:{}", video.video_id, video.source_kind);
        streams.push(TriageStream {
            stream_id: stream_id.clone(),
            video_id: video.video_id.clone(),
            channel_id: video.channel_id.clone(),
            language: Some(video.language.clone()),
            producer: StreamProducer {
                source_kind: video.source_kind.clone(),
                processor: Some("fixture".to_string()),
                processor_version: None,
                processor_revision: None,
                processing_revision: 1,
            },
            segments: segments
                .into_iter()
                .enumerate()
                .map(|(index, (start, end, text))| TriageSegment {
                    segment_id: format!("{stream_id}#{index}"),
                    segment_index: index as i64,
                    start_seconds: start,
                    end_seconds: end,
                    text,
                })
                .collect(),
        });
        if !video.sponsorblock.is_empty() {
            masks.insert(
                video.video_id.clone(),
                video
                    .sponsorblock
                    .iter()
                    .map(|mask| MaskInterval {
                        category: mask.category.clone(),
                        start_seconds: mask.start,
                        end_seconds: mask.end,
                        source: Some("fixture".to_string()),
                    })
                    .collect(),
            );
        }
    }
    Ok((streams, masks))
}

pub fn run_triage_bench(
    fixture_path: &Path,
    top_k: usize,
    config: &TriageConfig,
) -> anyhow::Result<TriageBenchReport> {
    anyhow::ensure!(top_k > 0, "top-k must be positive");
    let fixture = load_fixture(fixture_path)?;
    let (streams, masks) = fixture_streams(&fixture)?;
    let all_segments = streams
        .iter()
        .flat_map(|stream| {
            stream.segments.iter().map(|segment| {
                (
                    segment.segment_id.as_str(),
                    stream.video_id.as_str(),
                    segment.text.as_str(),
                )
            })
        })
        .collect::<Vec<_>>();

    // (a) baseline: original segment texts, everything indexed.
    let started = Instant::now();
    let baseline_docs = all_segments
        .iter()
        .map(|(id, _, text)| (*id, *text))
        .collect::<Vec<_>>();
    let baseline = evaluate(&fixture, &all_segments, &baseline_docs, top_k)?;
    let baseline_tokens = count_tokens(baseline_docs.iter().map(|(_, text)| *text));
    let mut modes = vec![mode_report(
        "baseline",
        started,
        all_segments.len(),
        &baseline_docs,
        baseline_tokens,
        baseline,
    )];

    // (b) normalization + dedup, (c) + masks. Each mode includes its own triage time.
    let mut last_triage = None;
    for (name, use_masks) in [("normalizedDedup", false), ("normalizedDedupMasks", true)] {
        let started = Instant::now();
        let mode_config = TriageConfig {
            use_masks,
            ..config.clone()
        };
        let pairs = streams
            .iter()
            .map(|stream| Ok((stream.clone(), fingerprint_stream(stream, &mode_config)?)))
            .collect::<anyhow::Result<Vec<_>>>()?;
        let triage = triage_streams(&pairs, &masks, &mode_config)?;
        let docs = triage
            .candidates()
            .map(|segment| (segment.segment_id.as_str(), segment.view.text.as_str()))
            .collect::<Vec<_>>();
        let evaluation = evaluate(&fixture, &all_segments, &docs, top_k)?;
        modes.push(mode_report(
            name,
            started,
            all_segments.len(),
            &docs,
            baseline_tokens,
            evaluation,
        ));
        last_triage = Some(triage);
    }
    let triage = last_triage.expect("triage modes ran");

    Ok(TriageBenchReport {
        fixture: fixture_path.display().to_string(),
        representation: triage.representation.clone(),
        top_k,
        videos: fixture.videos.len(),
        raw_cues: fixture.videos.iter().map(|video| video.cues.len()).sum(),
        segments: all_segments.len(),
        duplicate_groups: triage.groups.len(),
        originals_recoverable: originals_recoverable(&streams, &triage),
        modes,
        peak_rss_kib: peak_rss_kib(),
    })
}

struct Evaluation {
    relevant_marks: usize,
    recalled_marks: usize,
    false_exclusions: Vec<String>,
}

fn evaluate(
    fixture: &TriageFixture,
    all_segments: &[(&str, &str, &str)],
    docs: &[(&str, &str)],
    top_k: usize,
) -> anyhow::Result<Evaluation> {
    let indexed = docs
        .iter()
        .map(|(id, _)| *id)
        .collect::<std::collections::HashSet<_>>();
    let mut evaluation = Evaluation {
        relevant_marks: 0,
        recalled_marks: 0,
        false_exclusions: Vec::new(),
    };
    for query in &fixture.queries {
        let hits = bm25_rank(docs.iter().copied(), &query.query, top_k)?
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        for (index, mark) in query.relevant.iter().enumerate() {
            let needle = mark.contains.to_lowercase();
            let matching = all_segments
                .iter()
                .filter(|(_, video, text)| {
                    *video == mark.video_id && text.to_lowercase().contains(&needle)
                })
                .map(|(id, _, _)| *id)
                .collect::<Vec<_>>();
            anyhow::ensure!(
                !matching.is_empty(),
                "query {} mark {index} matches no segment of {}",
                query.id,
                mark.video_id
            );
            evaluation.relevant_marks += 1;
            if matching.iter().any(|id| hits.iter().any(|hit| hit == id)) {
                evaluation.recalled_marks += 1;
            }
            if !matching.iter().any(|id| indexed.contains(id)) {
                evaluation
                    .false_exclusions
                    .push(format!("{}#{index}", query.id));
            }
        }
    }
    Ok(evaluation)
}

fn mode_report(
    mode: &str,
    started: Instant,
    segments: usize,
    docs: &[(&str, &str)],
    baseline_tokens: usize,
    evaluation: Evaluation,
) -> ModeReport {
    let elapsed = started.elapsed().as_secs_f64();
    let indexed_tokens = count_tokens(docs.iter().map(|(_, text)| *text));
    ModeReport {
        mode: mode.to_string(),
        elapsed_ms: round3(elapsed * 1000.0),
        segments_per_second: if elapsed > 0.0 {
            round3(segments as f64 / elapsed)
        } else {
            0.0
        },
        indexed_segments: docs.len(),
        indexed_tokens,
        token_reduction: if baseline_tokens == 0 {
            0.0
        } else {
            round3(1.0 - indexed_tokens as f64 / baseline_tokens as f64)
        },
        relevant_marks: evaluation.relevant_marks,
        recalled_marks: evaluation.recalled_marks,
        recall_at_k: if evaluation.relevant_marks == 0 {
            0.0
        } else {
            round3(evaluation.recalled_marks as f64 / evaluation.relevant_marks as f64)
        },
        false_exclusions: evaluation.false_exclusions,
    }
}

fn count_tokens<'a>(texts: impl Iterator<Item = &'a str>) -> usize {
    texts
        .map(|text| text_core::tokenize_words(text).len())
        .sum()
}

fn originals_recoverable(streams: &[TriageStream], triage: &CorpusTriage) -> bool {
    let originals = streams
        .iter()
        .flat_map(|stream| &stream.segments)
        .collect::<Vec<_>>();
    originals.len() == triage.segments.len()
        && originals
            .iter()
            .zip(&triage.segments)
            .all(|(original, triaged)| {
                original.segment_id == triaged.segment_id
                    && original.text == triaged.original_text
                    && triaged.view.pieces.iter().all(|piece| {
                        original
                            .text
                            .get(piece.source_start..piece.source_end)
                            .is_some()
                    })
            })
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn peak_rss_kib() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}
