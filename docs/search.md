# Search, citations and statistics

## Search

```bash
cargo run -- search --query "first uploaded youtube video" --top-k 5 --mode hybrid
cargo run -- search --query "rust pipeline" --mode fts
cargo run -- search --query "semantic topic" --mode semantic
```

`--mode` is required: there is no default search mode. Semantic and hybrid search use the pinned multilingual `intfloat/multilingual-e5-base`
model (nlp-stack preset, revision `d128750…`, 768 dimensions): a German query finds English
or Spanish segments. The model bundle (about 1.1 GB) is read from
`TEXT_EMBEDDINGS_MODEL_DIR` (default `use-case-output/models`) as
`<dir>/multilingual-e5-base/<revision>/`; ingest, translation, OCR and search fail with an
error naming that path when it is missing (`YOUTUBE_CORPUS_EMBEDDING_DOWNLOAD=1` lets them
download it). There is no fallback embedder. Full-text search stems per segment language
(German, English, Spanish; other languages are tokenized without stemming).

After upgrading from hashed vectors (migration 0033 drops them), fill the new vectors:

```bash
cargo run --release -- migrate
cargo run --release -- reembed            # all tables; resumable, prints progress
cargo run --release -- reembed --table transcript-segments --limit 500   # trial run
```

`reembed` skips rows already embedded by the same model id, revision and pooling, so an
interrupted run continues where it stopped.

### Corpus stats (#200)

```bash
cargo run --release -- stats                       # JSON on stdout; read-only
cargo run --release -- stats --markdown-out docs/corpus-stats.md --json-out use-case-output/corpus-stats.json
cargo run --release -- stats --sponsorblock missing   # also fetch SponsorBlock for videos without a snapshot
```

`stats` reports storage per artifact (Postgres heap, TOAST and index bytes, plus files under
`--work-dir`), findings per video, averages per video-minute and per length bucket, and the
share of each video SponsorBlock marks as skippable with the storage, transcription and
embedding work skipping it would save. The current numbers are in
[corpus-stats.md](corpus-stats.md).

Search results include the video id, stream id, transcript source, timestamps,
source URL, title, snippet text, and scores. Each CLI hit also carries a
`citation`: the YouTube id, channel, upload date, `transcriptSource`
(`caption_manual`, `caption_auto` or `asr`), a timestamp link, and the raw
labels of stored speaker turns that overlap it (labels, not identities).

### Citation search (#140)

```bash
# Hits of one recording, two segments of context on each side, as plain text
cargo run -- search --query "free will" --mode hybrid --youtube-id dQw4w9WgXcQ --context 2 --format text
# Hits within 30 s of context, limited to a corpus (id or slug) and a diarization label
cargo run -- search --query "free will" --mode hybrid --corpus debates --speaker-label SPEAKER_01 --context 30s
# Pin a citation: the segments overlapping [start, end) and their span_sha256
cargo run -- span --youtube-id dQw4w9WgXcQ --start 754 --end 781 \
  --transcript-source caption_manual --language en --producer-revision "git:$(git rev-parse HEAD)"
```

`--context` returns the neighbouring transcript segments of each hit in time
order with the hit marked (`isHit`, or `>` in text output); a translated hit
shows its original-language context. `--format text` prints
`[mm:ss–mm:ss] speaker: text` lines.

`span` prints, per matching transcript stream, the overlapping segments, the
`segmentCount`, and the `spanSha256` truth-core pins a `media_span` passage
with: the SHA-256 of the canonical JSON list of each segment's `segmentIndex`,
`startSeconds`, `endSeconds` and `textHash`, in time order. It is computed over
the same `source_span_interchange@1` batch `export --format source-span`
writes, so the hash equals the one a whole-corpus export yields; no export file
is needed. `--snapshot FILE` reads a corpus snapshot instead of Postgres.

### Automatic-caption passages (#92)

YouTube automatic captions roll: every cue redisplays the previous line and
~10 ms refresh cues repeat it again, so indexing cues gave stuttering,
duplicated hits. Automatic-caption streams therefore index **passages**: the
cues go through Foundation's `media_core::project_rolling_captions` (each
spoken word once, timed from the caption's inline word timestamps, else
interpolated in its cue), and the words are grouped into passages that close
at a sentence end after 12 words, at 40 words, 30 s, a pause over 2 s, or a
`>>` speaker change. Each passage's `metadata.passage` lists its words with
their timing source and source cue. Manual captions and ASR are unchanged.

The raw cues stay untouched: the caption file on disk, and the normalized cues
in `transcript_source_cues`, which are exactly what the stream indexed before
passages. The stream's `processing_config.segmentation` records the
representation (`rolling-caption-passages@1`) and projection
(`media-core/rolling-captions@1`). Existing corpora get passages by
reprocessing the `segments` stage from the stored caption files
(`POST /api/corpora/{corpus}/videos/{video}/reprocess` with
`{"stage":"segments"}`).

Passage boundaries change span hashes. To verify a citation made before
passages, cut the span from the raw cues:

```bash
cargo run -- span --youtube-id SVJiCL3K0j4 --start 265 --end 275 \
  --producer-revision "git:$(git rev-parse HEAD)" --representation source-cues
```

### Opt-in Tantivy literal search pilot

Postgres stays the default. The pilot (#76) answers `--mode fts` queries with
literal, case-folded substring terms from a local, rebuildable Tantivy index
(no ranking; `planet` also matches `planetary`). See
[architecture.md](architecture.md#opt-in-tantivy-literal-pilot-76)
for semantics and measurements.

```bash
cargo run -- search-index sync --index-dir use-case-output/tantivy-index
cargo run -- search --mode fts --query "free will" --tantivy-index-dir use-case-output/tantivy-index
cargo run -- search-index compare --mode fts --query "free will" --tantivy-index-dir use-case-output/tantivy-index
cargo run -- serve --tantivy-index-dir use-case-output/tantivy-index  # /api/search uses the pilot
```

### Classical transcript triage (#193)

`triage` prepares cheap, inspectable candidate passages before any linguistic
model or LLM runs. It **never modifies stored segments**: it builds a normalized
indexing view per segment (NFKC, `>>`/`♪`/`[Music]`/HTML entities removed,
whitespace collapsed) with a byte map back to the original text. It groups
exact and near-duplicate segments (token-shingle MinHash, verified by
`text-lexical` shingle Jaccard) and applies stored SponsorBlock masks. Then it
ranks the remaining candidates with `text-lexical` BM25. Repeats are
deprioritized only within one channel (rolling overlap, recurring intros).
Repeats across channels stay candidates as independent evidence. Segments under
6 word tokens (answers such as "Nein.", short questions) are never grouped, and
stop words are never stripped. Phrase signals (`because`, `weil`, `porque`, …)
are reported as rule matches, never as claims.

Views and fingerprints are cached per stream in `transcript_triage_views`. Each
cache entry is keyed by the source content, the stream's producer identity
(including the processing revision) and the view configuration, so a
re-transcribed or re-segmented stream is rebuilt on the next run. Use
`--recompute` to rebuild already indexed videos explicitly.

```bash
cargo run -- triage select --query "tariffs importers" --corpus my-corpus --argument-signals
cargo run -- triage select --query "Inflation nicht gesunken" --include-deprioritized --no-masks
cargo run -- triage select --query "..." --video <uuid> --recompute   # reprocess cached views
# Offline benchmark: baseline vs normalization+dedup vs +SponsorBlock masks
cargo run --release -- triage bench --fixture tests/fixtures/triage/multilingual-captions.json --top-k 3
```

The bench reports wall time, throughput, indexed tokens, token reduction
against the baseline, recall@k and the false exclusions of manually marked
relevant passages, plus the process's peak RSS. It sets no pass thresholds.
