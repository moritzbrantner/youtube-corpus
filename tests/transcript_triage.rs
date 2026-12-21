//! Transcript triage benchmark on the en/de/es caption fixture (#193).

use std::collections::HashMap;
use std::path::PathBuf;

use youtube_corpus::transcript_triage::{
    fingerprint_stream, triage_streams, Deprioritization, TriageConfig,
};
use youtube_corpus::transcript_triage_bench::{fixture_streams, load_fixture, run_triage_bench};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/triage/multilingual-captions.json")
}

#[test]
fn bench_reports_all_modes_without_false_exclusions() {
    let report = run_triage_bench(&fixture(), 3, &TriageConfig::default()).unwrap();
    assert!(report.originals_recoverable);
    let modes = report
        .modes
        .iter()
        .map(|mode| (mode.mode.as_str(), mode))
        .collect::<HashMap<_, _>>();
    let baseline = modes["baseline"];
    let dedup = modes["normalizedDedup"];
    let masked = modes["normalizedDedupMasks"];
    assert_eq!(baseline.indexed_segments, report.segments);
    assert!(dedup.indexed_segments < baseline.indexed_segments);
    assert!(masked.indexed_segments < dedup.indexed_segments);
    assert!(masked.token_reduction > dedup.token_reduction);
    for mode in [baseline, dedup, masked] {
        assert!(
            mode.false_exclusions.is_empty(),
            "{}: {:?}",
            mode.mode,
            mode.false_exclusions
        );
        assert!(mode.recall_at_k >= baseline.recall_at_k, "{}", mode.mode);
    }
    eprintln!("{}", serde_json::to_string_pretty(&report).unwrap());
}

#[test]
fn fixture_triage_keeps_independent_sources_and_short_utterances() {
    let fixture = load_fixture(&fixture()).unwrap();
    let (streams, masks) = fixture_streams(&fixture).unwrap();
    let config = TriageConfig::default();
    let pairs = streams
        .iter()
        .map(|stream| (stream.clone(), fingerprint_stream(stream, &config).unwrap()))
        .collect::<Vec<_>>();
    let triage = triage_streams(&pairs, &masks, &config).unwrap();
    let by_text = |video: &str, needle: &str| {
        triage
            .segments
            .iter()
            .find(|segment| segment.video_id == video && segment.original_text.contains(needle))
            .unwrap_or_else(|| panic!("{video}: {needle}"))
    };

    // Same-channel intro repeats are deprioritized, the other channel's copy is independent.
    let repeated_intro = by_text("es-politica-2", "Hola a todos");
    assert!(matches!(
        repeated_intro.deprioritized[0],
        Deprioritization::Repeat { exact: true, .. }
    ));
    assert!(by_text("es-economia-1", "Hola a todos").is_candidate());
    // Auto-caption intro (lowercase, no punctuation) repeats the manual one of its channel.
    assert!(!by_text("de-wirtschaft-2", "herzlich willkommen").is_candidate());

    // Short meaningful utterances and German negation stay candidates.
    for (video, needle) in [
        ("de-wirtschaft-1", "Nein."),
        ("de-wirtschaft-1", "Das stimmt so nicht."),
        ("en-news-1", "No."),
        ("es-politica-1", "¿Por qué?"),
    ] {
        assert!(by_text(video, needle).is_candidate(), "{needle}");
    }

    // Sponsor segments are masked; a 33% overlap is not.
    assert!(matches!(
        &by_text("de-wirtschaft-1", "unterstützt").deprioritized[0],
        Deprioritization::Masked { category, .. } if category == "sponsor"
    ));
    assert!(by_text("de-wirtschaft-1", "Zinsen erhöht").is_candidate());

    // Views drop caption artifacts while the original stays as stored.
    let music = by_text("en-econ-1", "[Music]");
    assert_eq!(music.view.text, "");
    assert_eq!(music.original_text, "[Music]");
}
