//! Reversible classical transcript triage (#193).
//!
//! Before any linguistic model or LLM looks at a transcript, this prepares timestamped candidate
//! passages with cheap, inspectable methods, and never touches the source:
//!
//! - an **indexing view** per segment (NFKC, caption artifacts such as `>>`, `♪`, `[Music]` and
//!   HTML entities removed, whitespace collapsed) that maps every view byte back to the original
//!   segment text, so a citation always resolves to the canonical span and timestamps;
//! - **exact and near-duplicate grouping** (token-shingle MinHash with LSH candidates, verified by
//!   `text_lexical`'s shingle Jaccard) that *deprioritizes* repeats within one channel (rolling
//!   caption overlap, recurring intros) but keeps every member and keeps repeats across channels
//!   as independent evidence;
//! - optional **SponsorBlock masks**, which deprioritize but never delete;
//! - **query-driven passage selection** through the existing `text_lexical` BM25 ranking, with
//!   optional transparent phrase signals for argumentative language. Signals are rule matches,
//!   never verified claims, and never replace model-backed NER/syntax/claim extraction
//!   (nlp-stack#186).
//!
//! Stop words are never stripped from source content, and segments shorter than
//! [`TriageConfig::min_group_tokens`] (brief answers, negations, questions) are never grouped.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use text_core::{normalize_text, segment_graphemes, tokenize, TextProcessingOptions, TokenKind};
use text_lexical::{shingle_jaccard_similarity, token_shingles, Bm25Corpus, Bm25Options};

/// Version of the triage representation. Bump it whenever views or fingerprints built from the
/// same segments can change; it is part of every cache key.
pub const TRIAGE_REPRESENTATION: &str = "classical-triage@1";

/// SponsorBlock categories that deprioritize a segment by default. `filler` (tangents) and
/// `poi_highlight` (a point, not a range) stay candidates.
pub const DEFAULT_MASK_CATEGORIES: &[&str] = &[
    "sponsor",
    "selfpromo",
    "interaction",
    "intro",
    "outro",
    "preview",
    "music_offtopic",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageConfig {
    /// Tokens per shingle for near-duplicate fingerprints.
    pub shingle_size: usize,
    /// MinHash permutations; must be a multiple of `lsh_rows`.
    pub minhash_permutations: usize,
    /// Rows per LSH band (candidate threshold is roughly `(1/bands)^(1/rows)`).
    pub lsh_rows: usize,
    /// Verified shingle Jaccard at or above which two segments are near duplicates.
    pub near_duplicate_jaccard: f32,
    /// Segments with fewer word tokens are never grouped, so short utterances stay candidates.
    pub min_group_tokens: usize,
    /// Apply SponsorBlock masks when a snapshot is available.
    pub use_masks: bool,
    /// SponsorBlock categories that deprioritize an overlapping segment.
    pub mask_categories: Vec<String>,
    /// Share of a segment's duration a mask must cover to deprioritize it.
    pub mask_min_overlap: f64,
}

impl Default for TriageConfig {
    fn default() -> Self {
        Self {
            shingle_size: 3,
            minhash_permutations: 64,
            lsh_rows: 4,
            near_duplicate_jaccard: 0.6,
            min_group_tokens: 6,
            use_masks: true,
            mask_categories: DEFAULT_MASK_CATEGORIES
                .iter()
                .map(|category| (*category).to_string())
                .collect(),
            mask_min_overlap: 0.5,
        }
    }
}

impl TriageConfig {
    /// The parameters that shape cached per-stream views and fingerprints. Grouping thresholds
    /// and masks are applied at selection time, so changing them never invalidates the cache.
    pub fn view_fingerprint_config(&self) -> serde_json::Value {
        serde_json::json!({
            "representation": TRIAGE_REPRESENTATION,
            "shingleSize": self.shingle_size,
            "minhashPermutations": self.minhash_permutations,
        })
    }

    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.shingle_size > 0, "shingle size must be positive");
        anyhow::ensure!(
            self.lsh_rows > 0 && self.minhash_permutations.is_multiple_of(self.lsh_rows),
            "minhash permutations must be a positive multiple of lsh rows"
        );
        Ok(())
    }
}

/// Producer identity of a stream: a change re-triages it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamProducer {
    pub source_kind: String,
    pub processor: Option<String>,
    pub processor_version: Option<String>,
    pub processor_revision: Option<String>,
    pub processing_revision: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageSegment {
    pub segment_id: String,
    pub segment_index: i64,
    pub start_seconds: Option<f64>,
    pub end_seconds: Option<f64>,
    /// Canonical original text; never modified.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageStream {
    pub stream_id: String,
    pub video_id: String,
    /// Channel identity; repeats are only deprioritized within one channel (or one video when
    /// the channel is unknown).
    pub channel_id: Option<String>,
    pub language: Option<String>,
    pub producer: StreamProducer,
    pub segments: Vec<TriageSegment>,
}

impl TriageStream {
    /// SHA-256 over the segment identities, timings and original texts.
    pub fn source_sha256(&self) -> String {
        let mut hasher = Sha256::new();
        for segment in &self.segments {
            hasher.update(segment.segment_id.as_bytes());
            hasher.update([0]);
            hasher.update(segment.segment_index.to_le_bytes());
            hasher.update(format!(
                "{:?}|{:?}",
                segment.start_seconds, segment.end_seconds
            ));
            hasher.update([0]);
            hasher.update(segment.text.as_bytes());
            hasher.update([0xff]);
        }
        hex(&hasher.finalize())
    }

    /// Cache key: source content, producer identity and view/fingerprint configuration.
    pub fn cache_key(&self, config: &TriageConfig) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.source_sha256());
        hasher.update(serde_json::to_vec(&self.producer).unwrap_or_default());
        hasher.update(self.language.as_deref().unwrap_or("").as_bytes());
        hasher.update(config.view_fingerprint_config().to_string());
        hex(&hasher.finalize())
    }
}

/// Mask intervals per video id.
pub type VideoMasks = HashMap<String, Vec<MaskInterval>>;

/// A SponsorBlock (or other) interval that may deprioritize overlapping segments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskInterval {
    pub category: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
    /// Where the mask came from (e.g. the SponsorBlock snapshot id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// One contiguous mapping between the indexing view and the original text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewPiece {
    pub view_start: usize,
    pub view_end: usize,
    pub source_start: usize,
    pub source_end: usize,
}

/// Normalized indexing text of one segment with a byte map back to the original.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexView {
    pub text: String,
    pub pieces: Vec<ViewPiece>,
}

impl IndexView {
    /// Original byte range covering a view byte range.
    pub fn source_range(&self, view: Range<usize>) -> Option<Range<usize>> {
        let mut covering = self
            .pieces
            .iter()
            .filter(|piece| piece.view_start < view.end.max(view.start + 1))
            .filter(|piece| piece.view_end > view.start);
        let first = covering.next()?;
        let last = covering.next_back().unwrap_or(first);
        Some(first.source_start..last.source_end)
    }
}

/// Removable caption artifacts and HTML entities, as `(pattern, replacement)`.
fn artifact_patterns() -> &'static [(regex::Regex, &'static str)] {
    use std::sync::OnceLock;
    static PATTERNS: OnceLock<Vec<(regex::Regex, &'static str)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        let pattern = |source: &str| regex::Regex::new(source).expect("valid artifact pattern");
        vec![
            // Speaker-change markers, raw or escaped.
            (pattern(r"(?:>>|&gt;&gt;)+"), " "),
            // Music notes.
            (pattern(r"[♪♫♬]+"), " "),
            // Short bracketed non-speech annotations: [Music], [Applause], [Musik], [Risas].
            (pattern(r"\[[^\[\]\n]{1,30}\]"), " "),
            // Zero-width and BOM characters.
            (pattern("[\u{200B}\u{200C}\u{200D}\u{2060}\u{FEFF}]"), ""),
            (pattern(r"&amp;"), "&"),
            (pattern(r"&(?:#39|#x27|apos);"), "'"),
            (pattern(r"&quot;"), "\""),
            (pattern(r"&lt;"), "<"),
            (pattern(r"&gt;"), ">"),
            (pattern(r"&nbsp;"), " "),
        ]
    })
}

/// Builds the indexing view of an original segment text.
pub fn build_index_view(source: &str) -> IndexView {
    // Replacements found on the original text, non-overlapping, first pattern wins.
    let mut replacements: Vec<(Range<usize>, &str)> = Vec::new();
    for (pattern, replacement) in artifact_patterns() {
        for found in pattern.find_iter(source) {
            let range = found.range();
            if replacements
                .iter()
                .all(|(taken, _)| taken.end <= range.start || range.end <= taken.start)
            {
                replacements.push((range, replacement));
            }
        }
    }
    replacements.sort_by_key(|(range, _)| range.start);

    // Units: (source range, normalized text), in source order.
    let mut units: Vec<(Range<usize>, String)> = Vec::new();
    let nfkc = TextProcessingOptions {
        lowercase: false,
        normalize_unicode: true,
        ..TextProcessingOptions::default()
    };
    let mut cursor = 0;
    let push_graphemes = |from: usize, to: usize, units: &mut Vec<(Range<usize>, String)>| {
        for grapheme in segment_graphemes(&source[from..to]) {
            let range = from + grapheme.span.byte_start..from + grapheme.span.byte_end;
            units.push((range, normalize_text(&grapheme.text, &nfkc)));
        }
    };
    for (range, replacement) in &replacements {
        push_graphemes(cursor, range.start, &mut units);
        units.push((range.clone(), (*replacement).to_string()));
        cursor = range.end;
    }
    push_graphemes(cursor, source.len(), &mut units);

    // Collapse whitespace runs (including NBSP and removed artifacts) into one space.
    let mut view = IndexView {
        text: String::new(),
        pieces: Vec::new(),
    };
    let mut pending_space: Option<Range<usize>> = None;
    for (range, text) in units {
        if text.is_empty() {
            continue;
        }
        if text.chars().all(char::is_whitespace) {
            pending_space = Some(match pending_space {
                Some(space) => space.start..range.end,
                None => range,
            });
            continue;
        }
        if let Some(space) = pending_space.take() {
            if !view.text.is_empty() {
                push_piece(&mut view, " ", space);
            }
        }
        // A normalized unit may itself contain whitespace (e.g. NFKC of U+2002); collapse it.
        let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
        push_piece(&mut view, &collapsed, range);
    }
    view
}

fn push_piece(view: &mut IndexView, text: &str, source: Range<usize>) {
    let view_start = view.text.len();
    view.text.push_str(text);
    view.pieces.push(ViewPiece {
        view_start,
        view_end: view.text.len(),
        source_start: source.start,
        source_end: source.end,
    });
}

fn word_tokens(text: &str, language: Option<&str>) -> Vec<String> {
    let options = TextProcessingOptions {
        language: language.map(str::to_string),
        ..TextProcessingOptions::default()
    };
    tokenize(text, &options)
        .into_iter()
        .filter(|token| token.kind != TokenKind::Punctuation)
        .map(|token| token.normalized)
        .collect()
}

/// Cached per-segment view and fingerprint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentFingerprint {
    pub segment_id: String,
    pub view: IndexView,
    pub token_count: usize,
    /// SHA-256 of the lowercased token sequence; equal keys are exact duplicates.
    pub exact_key: String,
    /// MinHash signature over token shingles; empty when the segment has no shingle.
    pub minhash: Vec<u64>,
}

/// Cached per-stream triage, keyed by [`TriageStream::cache_key`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamFingerprints {
    pub cache_key: String,
    pub segments: Vec<SegmentFingerprint>,
}

pub fn fingerprint_stream(
    stream: &TriageStream,
    config: &TriageConfig,
) -> anyhow::Result<StreamFingerprints> {
    config.validate()?;
    let language = stream.language.as_deref();
    let segments = stream
        .segments
        .iter()
        .map(|segment| {
            let view = build_index_view(&segment.text);
            let tokens = word_tokens(&view.text, language);
            let exact_key = hex(&Sha256::digest(tokens.join("\u{1f}").as_bytes()));
            let shingles = shingles(&view.text, language, config.shingle_size)?;
            Ok(SegmentFingerprint {
                segment_id: segment.segment_id.clone(),
                token_count: tokens.len(),
                exact_key,
                minhash: minhash(&shingles, config.minhash_permutations),
                view,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    Ok(StreamFingerprints {
        cache_key: stream.cache_key(config),
        segments,
    })
}

fn shingles(
    view: &str,
    language: Option<&str>,
    size: usize,
) -> anyhow::Result<std::collections::BTreeSet<Vec<String>>> {
    let options = TextProcessingOptions {
        language: language.map(str::to_string),
        ..TextProcessingOptions::default()
    };
    token_shingles(view, size, &options).map_err(|error| anyhow::anyhow!("{error:?}"))
}

fn minhash(shingles: &std::collections::BTreeSet<Vec<String>>, permutations: usize) -> Vec<u64> {
    if shingles.is_empty() {
        return Vec::new();
    }
    let bases = shingles
        .iter()
        .map(|shingle| fnv1a(shingle.join("\u{1f}").as_bytes()))
        .collect::<Vec<_>>();
    (0..permutations as u64)
        .map(|seed| {
            let salt = splitmix64(seed.wrapping_add(0x5EED));
            bases
                .iter()
                .map(|base| splitmix64(base ^ salt))
                .min()
                .unwrap_or(u64::MAX)
        })
        .collect()
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

fn splitmix64(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9E3779B97F4A7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

/// Why a segment is not a default candidate. It is still kept, indexed on request and citable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Deprioritization {
    /// Repeats an earlier segment of the same channel (or video).
    Repeat {
        group: usize,
        of_segment_id: String,
        exact: bool,
    },
    /// Covered by a mask interval (e.g. a SponsorBlock sponsor segment).
    Masked {
        category: String,
        source: Option<String>,
        overlap: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriagedSegment {
    pub segment_id: String,
    pub stream_id: String,
    pub video_id: String,
    pub segment_index: i64,
    pub start_seconds: Option<f64>,
    pub end_seconds: Option<f64>,
    pub language: Option<String>,
    pub original_text: String,
    pub view: IndexView,
    pub token_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<usize>,
    pub deprioritized: Vec<Deprioritization>,
}

impl TriagedSegment {
    pub fn is_candidate(&self) -> bool {
        self.deprioritized.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub group: usize,
    pub segment_ids: Vec<String>,
    /// Distinct channels (or videos without a channel) the members come from; each one keeps a
    /// candidate, since separate sources are independent evidence.
    pub independent_sources: usize,
    pub exact: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusTriage {
    pub representation: String,
    pub config: TriageConfig,
    pub segments: Vec<TriagedSegment>,
    pub groups: Vec<DuplicateGroup>,
}

impl CorpusTriage {
    pub fn candidates(&self) -> impl Iterator<Item = &TriagedSegment> {
        self.segments
            .iter()
            .filter(|segment| segment.is_candidate())
    }
}

/// Triage of a set of streams: their cached fingerprints plus optional masks per video id.
pub fn triage_streams(
    streams: &[(TriageStream, StreamFingerprints)],
    masks: &HashMap<String, Vec<MaskInterval>>,
    config: &TriageConfig,
) -> anyhow::Result<CorpusTriage> {
    config.validate()?;
    let mut segments = Vec::new();
    let mut sources = Vec::new();
    let mut fingerprints = Vec::new();
    for (stream, cached) in streams {
        anyhow::ensure!(
            cached.segments.len() == stream.segments.len()
                && cached.cache_key == stream.cache_key(config),
            "stale triage fingerprints for stream {}",
            stream.stream_id
        );
        let source = stream.channel_id.clone().map_or_else(
            || format!("video:{}", stream.video_id),
            |channel| format!("channel:{channel}"),
        );
        for (segment, fingerprint) in stream.segments.iter().zip(&cached.segments) {
            segments.push(TriagedSegment {
                segment_id: segment.segment_id.clone(),
                stream_id: stream.stream_id.clone(),
                video_id: stream.video_id.clone(),
                segment_index: segment.segment_index,
                start_seconds: segment.start_seconds,
                end_seconds: segment.end_seconds,
                language: stream.language.clone(),
                original_text: segment.text.clone(),
                view: fingerprint.view.clone(),
                token_count: fingerprint.token_count,
                group: None,
                deprioritized: Vec::new(),
            });
            sources.push(source.clone());
            fingerprints.push(fingerprint);
        }
    }

    let groups = group_duplicates(&mut segments, &sources, &fingerprints, config)?;
    if config.use_masks {
        apply_masks(&mut segments, masks, config);
    }
    Ok(CorpusTriage {
        representation: TRIAGE_REPRESENTATION.to_string(),
        config: config.clone(),
        segments,
        groups,
    })
}

fn group_duplicates(
    segments: &mut [TriagedSegment],
    sources: &[String],
    fingerprints: &[&SegmentFingerprint],
    config: &TriageConfig,
) -> anyhow::Result<Vec<DuplicateGroup>> {
    let eligible = |index: usize| fingerprints[index].token_count >= config.min_group_tokens;
    let mut parent = (0..segments.len()).collect::<Vec<_>>();
    let mut exact_edge = vec![false; segments.len()];

    // Exact duplicates.
    let mut by_key: HashMap<&str, usize> = HashMap::new();
    for index in (0..segments.len()).filter(|index| eligible(*index)) {
        match by_key.get(fingerprints[index].exact_key.as_str()) {
            Some(&first) => {
                union(&mut parent, first, index);
                exact_edge[index] = true;
            }
            None => {
                by_key.insert(&fingerprints[index].exact_key, index);
            }
        }
    }

    // Near duplicates: LSH candidates, verified by shingle Jaccard.
    let mut buckets: HashMap<(usize, u64), Vec<usize>> = HashMap::new();
    for index in (0..segments.len()).filter(|index| eligible(*index)) {
        let signature = &fingerprints[index].minhash;
        if signature.len() != config.minhash_permutations {
            continue;
        }
        for (band, rows) in signature.chunks(config.lsh_rows).enumerate() {
            let key = rows.iter().fold(0u64, |hash, row| splitmix64(hash ^ row));
            buckets.entry((band, key)).or_default().push(index);
        }
    }
    let mut shingle_cache = HashMap::new();
    let mut checked = std::collections::HashSet::new();
    for members in buckets.values() {
        for (position, &left) in members.iter().enumerate() {
            for &right in &members[position + 1..] {
                if find(&mut parent, left) == find(&mut parent, right)
                    || !checked.insert((left, right))
                {
                    continue;
                }
                let similarity = {
                    let left_set = cached_shingles(&mut shingle_cache, segments, left, config)?;
                    let right_set = cached_shingles(&mut shingle_cache, segments, right, config)?;
                    shingle_jaccard_similarity(&left_set, &right_set).jaccard
                };
                if similarity >= config.near_duplicate_jaccard {
                    union(&mut parent, left, right);
                }
            }
        }
    }

    // Groups in input order; within a group, the first member of each source stays a candidate.
    let mut members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..segments.len() {
        let root = find(&mut parent, index);
        members.entry(root).or_default().push(index);
    }
    let mut groups = Vec::new();
    for indices in members.into_values().filter(|indices| indices.len() > 1) {
        let group = groups.len();
        let mut kept_by_source: HashMap<&str, usize> = HashMap::new();
        for &index in &indices {
            segments[index].group = Some(group);
            match kept_by_source.get(sources[index].as_str()) {
                Some(&kept) => {
                    let of_segment_id = segments[kept].segment_id.clone();
                    let exact = fingerprints[kept].exact_key == fingerprints[index].exact_key;
                    segments[index]
                        .deprioritized
                        .push(Deprioritization::Repeat {
                            group,
                            of_segment_id,
                            exact,
                        });
                }
                None => {
                    kept_by_source.insert(&sources[index], index);
                }
            }
        }
        groups.push(DuplicateGroup {
            group,
            segment_ids: indices
                .iter()
                .map(|index| segments[*index].segment_id.clone())
                .collect(),
            independent_sources: kept_by_source.len(),
            exact: indices[1..].iter().all(|index| exact_edge[*index]),
        });
    }
    Ok(groups)
}

fn cached_shingles(
    cache: &mut HashMap<usize, std::collections::BTreeSet<Vec<String>>>,
    segments: &[TriagedSegment],
    index: usize,
    config: &TriageConfig,
) -> anyhow::Result<std::collections::BTreeSet<Vec<String>>> {
    if let Some(found) = cache.get(&index) {
        return Ok(found.clone());
    }
    let segment = &segments[index];
    let set = shingles(
        &segment.view.text,
        segment.language.as_deref(),
        config.shingle_size,
    )?;
    cache.insert(index, set.clone());
    Ok(set)
}

fn find(parent: &mut [usize], index: usize) -> usize {
    let mut root = index;
    while parent[root] != root {
        root = parent[root];
    }
    let mut current = index;
    while parent[current] != root {
        let next = parent[current];
        parent[current] = root;
        current = next;
    }
    root
}

fn union(parent: &mut [usize], left: usize, right: usize) {
    let (left, right) = (find(parent, left), find(parent, right));
    // The earliest index is the root, so groups keep input order.
    let (root, child) = if left < right {
        (left, right)
    } else {
        (right, left)
    };
    parent[child] = root;
}

fn apply_masks(
    segments: &mut [TriagedSegment],
    masks: &HashMap<String, Vec<MaskInterval>>,
    config: &TriageConfig,
) {
    for segment in segments.iter_mut() {
        let (Some(start), Some(end)) = (segment.start_seconds, segment.end_seconds) else {
            continue;
        };
        let duration = end - start;
        if duration <= 0.0 {
            continue;
        }
        let Some(intervals) = masks.get(&segment.video_id) else {
            continue;
        };
        let best = intervals
            .iter()
            .filter(|mask| config.mask_categories.contains(&mask.category))
            .map(|mask| {
                let covered = (end.min(mask.end_seconds) - start.max(mask.start_seconds)).max(0.0);
                (mask, covered / duration)
            })
            .filter(|(_, overlap)| *overlap >= config.mask_min_overlap)
            .max_by(|left, right| left.1.total_cmp(&right.1));
        if let Some((mask, overlap)) = best {
            segment.deprioritized.push(Deprioritization::Masked {
                category: mask.category.clone(),
                source: mask.source.clone(),
                overlap: (overlap.min(1.0) * 1000.0).round() / 1000.0,
            });
        }
    }
}

/// A transparent phrase match. Never a verified claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhraseSignal {
    pub category: String,
    pub phrase: String,
}

/// `(language, category, phrases)`; matched on word boundaries of the lowercased view.
const ARGUMENT_PHRASES: &[(&str, &str, &[&str])] = &[
    (
        "en",
        "causal",
        &[
            "because",
            "therefore",
            "that's why",
            "which means",
            "as a result",
        ],
    ),
    (
        "en",
        "contrast",
        &["however", "on the other hand", "although"],
    ),
    ("en", "conditional", &["if", "unless"]),
    (
        "en",
        "evidential",
        &["evidence", "according to", "study", "data show"],
    ),
    (
        "en",
        "stance",
        &["i think", "i believe", "i argue", "we know"],
    ),
    (
        "de",
        "causal",
        &["weil", "deshalb", "daher", "deswegen", "denn"],
    ),
    (
        "de",
        "contrast",
        &["jedoch", "allerdings", "obwohl", "andererseits"],
    ),
    ("de", "conditional", &["wenn", "falls"]),
    (
        "de",
        "evidential",
        &["laut", "studie", "beweis", "belege", "daten zeigen"],
    ),
    (
        "de",
        "stance",
        &["ich glaube", "ich denke", "meiner meinung nach"],
    ),
    (
        "es",
        "causal",
        &["porque", "por lo tanto", "por eso", "así que"],
    ),
    ("es", "contrast", &["sin embargo", "aunque", "en cambio"]),
    ("es", "conditional", &["si", "a menos que"]),
    (
        "es",
        "evidential",
        &["según", "estudio", "evidencia", "los datos"],
    ),
    ("es", "stance", &["creo que", "pienso que", "en mi opinión"]),
];

/// Argument phrase signals in a view text. Unknown languages use every list.
pub fn argument_signals(view: &str, language: Option<&str>) -> Vec<PhraseSignal> {
    let lowered = format!(" {} ", word_tokens(view, language).join(" "));
    let primary = language.map(|tag| tag.split(['-', '_']).next().unwrap_or(tag));
    ARGUMENT_PHRASES
        .iter()
        .filter(|(lang, _, _)| primary.is_none_or(|primary| primary.eq_ignore_ascii_case(lang)))
        .flat_map(|(_, category, phrases)| {
            phrases
                .iter()
                .filter(|phrase| {
                    let normalized = word_tokens(phrase, language).join(" ");
                    lowered.contains(&format!(" {normalized} "))
                })
                .map(|phrase| PhraseSignal {
                    category: (*category).to_string(),
                    phrase: (*phrase).to_string(),
                })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectOptions {
    pub limit: usize,
    /// Also rank deprioritized (repeated or masked) segments.
    pub include_deprioritized: bool,
    /// Multiply the BM25 score by `1 + 0.1 × min(signals, 3)`.
    pub boost_argument_signals: bool,
}

impl Default for SelectOptions {
    fn default() -> Self {
        Self {
            limit: 10,
            include_deprioritized: false,
            boost_argument_signals: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedPassage {
    pub segment_id: String,
    pub stream_id: String,
    pub video_id: String,
    pub segment_index: i64,
    pub start_seconds: Option<f64>,
    pub end_seconds: Option<f64>,
    pub score: f32,
    pub bm25_score: f32,
    pub original_text: String,
    pub view_text: String,
    pub signals: Vec<PhraseSignal>,
    pub deprioritized: Vec<Deprioritization>,
}

/// Ranks candidate passages for a query with the existing `text_lexical` BM25 (no stop words
/// removed).
pub fn select_passages(
    triage: &CorpusTriage,
    query: &str,
    options: &SelectOptions,
) -> anyhow::Result<Vec<SelectedPassage>> {
    let pool = triage
        .segments
        .iter()
        .filter(|segment| options.include_deprioritized || segment.is_candidate())
        .collect::<Vec<_>>();
    let ranked = bm25_rank(
        pool.iter()
            .map(|segment| (segment.segment_id.as_str(), segment.view.text.as_str())),
        query,
        pool.len(),
    )?;
    let by_id = pool
        .iter()
        .map(|segment| (segment.segment_id.as_str(), *segment))
        .collect::<HashMap<_, _>>();
    let mut selected = ranked
        .into_iter()
        .filter_map(|(id, bm25_score)| {
            let segment = by_id.get(id.as_str())?;
            let signals = argument_signals(&segment.view.text, segment.language.as_deref());
            let score = if options.boost_argument_signals {
                bm25_score * (1.0 + 0.1 * signals.len().min(3) as f32)
            } else {
                bm25_score
            };
            Some(SelectedPassage {
                segment_id: segment.segment_id.clone(),
                stream_id: segment.stream_id.clone(),
                video_id: segment.video_id.clone(),
                segment_index: segment.segment_index,
                start_seconds: segment.start_seconds,
                end_seconds: segment.end_seconds,
                score,
                bm25_score,
                original_text: segment.original_text.clone(),
                view_text: segment.view.text.clone(),
                signals,
                deprioritized: segment.deprioritized.clone(),
            })
        })
        .collect::<Vec<_>>();
    selected.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.segment_id.cmp(&right.segment_id))
    });
    selected.truncate(options.limit);
    Ok(selected)
}

/// BM25 over `(id, text)` documents; returns `(id, score)` best first.
pub fn bm25_rank<'a>(
    documents: impl Iterator<Item = (&'a str, &'a str)>,
    query: &str,
    limit: usize,
) -> anyhow::Result<Vec<(String, f32)>> {
    let mut corpus = Bm25Corpus::new(Bm25Options::default());
    for (id, text) in documents {
        corpus
            .add_document(id, text)
            .map_err(|error| anyhow::anyhow!("bm25 index failed: {error:?}"))?;
    }
    if corpus.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    Ok(corpus
        .search(query, limit)
        .map_err(|error| anyhow::anyhow!("bm25 search failed: {error:?}"))?
        .into_iter()
        .filter(|hit| hit.score > 0.0)
        .map(|hit| (hit.id, hit.score))
        .collect())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(id: &str, video: &str, channel: Option<&str>, texts: &[&str]) -> TriageStream {
        TriageStream {
            stream_id: id.to_string(),
            video_id: video.to_string(),
            channel_id: channel.map(str::to_string),
            language: Some("en".to_string()),
            producer: StreamProducer {
                source_kind: "caption_manual".to_string(),
                processor: None,
                processor_version: None,
                processor_revision: None,
                processing_revision: 1,
            },
            segments: texts
                .iter()
                .enumerate()
                .map(|(index, text)| TriageSegment {
                    segment_id: format!("{id}:{index}"),
                    segment_index: index as i64,
                    start_seconds: Some(index as f64 * 5.0),
                    end_seconds: Some(index as f64 * 5.0 + 5.0),
                    text: (*text).to_string(),
                })
                .collect(),
        }
    }

    fn triage(
        streams: Vec<TriageStream>,
        masks: HashMap<String, Vec<MaskInterval>>,
    ) -> CorpusTriage {
        let config = TriageConfig::default();
        let pairs = streams
            .into_iter()
            .map(|stream| {
                let fingerprints = fingerprint_stream(&stream, &config).unwrap();
                (stream, fingerprints)
            })
            .collect::<Vec<_>>();
        triage_streams(&pairs, &masks, &config).unwrap()
    }

    #[test]
    fn view_strips_artifacts_and_maps_back_to_the_original() {
        let source = ">> [Music]  Tom &amp; Jerry\u{00A0}don&#39;t   stop ♪";
        let view = build_index_view(source);
        assert_eq!(view.text, "Tom & Jerry don't stop");
        let jerry = view.text.find("Jerry").unwrap();
        let range = view.source_range(jerry..jerry + 5).unwrap();
        assert_eq!(&source[range], "Jerry");
        let amp = view.text.find('&').unwrap();
        assert_eq!(&source[view.source_range(amp..amp + 1).unwrap()], "&amp;");
        let dont = view.text.find("don't").unwrap();
        assert_eq!(
            &source[view.source_range(dont..dont + 5).unwrap()],
            "don&#39;t"
        );
    }

    #[test]
    fn view_applies_nfkc_without_touching_the_source() {
        let source = "ﬁnal ２０ Prozent";
        let view = build_index_view(source);
        assert_eq!(view.text, "final 20 Prozent");
        assert_eq!(source, "ﬁnal ２０ Prozent");
    }

    #[test]
    fn repeats_within_a_channel_are_deprioritized_but_kept() {
        let intro = "welcome back to the channel and do not forget to subscribe today";
        let result = triage(
            vec![
                stream(
                    "a",
                    "v1",
                    Some("c1"),
                    &[intro, "the tariff raised prices for everyone"],
                ),
                stream("b", "v2", Some("c1"), &[intro, "nein"]),
            ],
            HashMap::new(),
        );
        assert_eq!(result.segments.len(), 4);
        assert!(result.segments[0].is_candidate());
        assert!(matches!(
            result.segments[2].deprioritized[0],
            Deprioritization::Repeat { exact: true, .. }
        ));
        assert_eq!(result.groups.len(), 1);
        assert_eq!(result.groups[0].independent_sources, 1);
        assert_eq!(result.segments[2].original_text, intro);
    }

    #[test]
    fn repeats_across_channels_stay_independent_evidence() {
        let quote = "the central bank said inflation will fall below two percent next year";
        let result = triage(
            vec![
                stream("a", "v1", Some("c1"), &[quote]),
                stream("b", "v2", Some("c2"), &[quote]),
            ],
            HashMap::new(),
        );
        assert!(result.segments.iter().all(TriagedSegment::is_candidate));
        assert_eq!(result.groups[0].independent_sources, 2);
    }

    #[test]
    fn near_duplicates_group_and_short_utterances_never_do() {
        let result = triage(
            vec![stream(
                "a",
                "v1",
                None,
                &[
                    "so the main point here is that the policy did not work at all",
                    "the main point here is that the policy did not work at all",
                    "No.",
                    "No.",
                ],
            )],
            HashMap::new(),
        );
        assert!(matches!(
            result.segments[1].deprioritized[0],
            Deprioritization::Repeat { exact: false, .. }
        ));
        assert!(result.segments[2].is_candidate());
        assert!(result.segments[3].is_candidate());
    }

    #[test]
    fn masks_deprioritize_overlapping_segments_only() {
        let mut masks = HashMap::new();
        masks.insert(
            "v1".to_string(),
            vec![
                MaskInterval {
                    category: "sponsor".to_string(),
                    start_seconds: 0.0,
                    end_seconds: 6.0,
                    source: Some("snap".to_string()),
                },
                MaskInterval {
                    category: "filler".to_string(),
                    start_seconds: 5.0,
                    end_seconds: 15.0,
                    source: None,
                },
            ],
        );
        let result = triage(
            vec![stream(
                "a",
                "v1",
                None,
                &["buy now", "real content", "more content"],
            )],
            masks,
        );
        assert!(matches!(
            &result.segments[0].deprioritized[0],
            Deprioritization::Masked { category, .. } if category == "sponsor"
        ));
        assert!(result.segments[1].is_candidate());
        assert!(result.segments[2].is_candidate());
    }

    #[test]
    fn selection_ranks_candidates_and_reports_signals_without_stop_word_stripping() {
        let result = triage(
            vec![stream(
                "a",
                "v1",
                None,
                &[
                    "prices rose because the tariff was not paid by foreign firms",
                    "the weather was nice today",
                ],
            )],
            HashMap::new(),
        );
        let selected = select_passages(
            &result,
            "tariff not paid",
            &SelectOptions {
                boost_argument_signals: true,
                ..SelectOptions::default()
            },
        )
        .unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].segment_index, 0);
        assert_eq!(selected[0].signals[0].phrase, "because");
        assert!(selected[0].score > selected[0].bm25_score);
    }

    #[test]
    fn german_signals_and_negation_survive() {
        let signals = argument_signals("Das stimmt nicht, weil die Daten fehlen.", Some("de"));
        assert_eq!(signals[0].phrase, "weil");
        assert!(build_index_view("Das stimmt nicht.").text.contains("nicht"));
    }

    #[test]
    fn cache_key_tracks_content_producer_and_config() {
        let base = stream("a", "v1", None, &["hello world"]);
        let config = TriageConfig::default();
        let key = base.cache_key(&config);
        let mut edited = base.clone();
        edited.segments[0].text.push('!');
        assert_ne!(edited.cache_key(&config), key);
        let mut reprocessed = base.clone();
        reprocessed.producer.processing_revision = 2;
        assert_ne!(reprocessed.cache_key(&config), key);
        let mut shingles = config.clone();
        shingles.shingle_size = 4;
        assert_ne!(base.cache_key(&shingles), key);
        let mut threshold = config.clone();
        threshold.near_duplicate_jaccard = 0.9;
        assert_eq!(base.cache_key(&threshold), key);
    }
}
