# Ingest and processing

How videos get into the corpus: single videos, playlists, whole workflow plans, media
extracts and monitored sources.

## Ingest

```bash
cargo run -- ingest \
  --url "https://www.youtube.com/watch?v=jNQXAC9IVRw" \
  --work-dir use-case-output/youtube-corpus \
  --migrate
```

For playlists:

```bash
cargo run -- ingest --playlist-url "https://www.youtube.com/playlist?list=..." --max-items 10
```

For local media:

```bash
cargo run -- ingest --input ./lecture.mp4
```

Common `yt-dlp` reliability options have typed flags, including
`--yt-dlp-cookies-from-browser`, `--yt-dlp-retries`,
`--yt-dlp-fragment-retries`, `--yt-dlp-sleep-interval-seconds`,
`--yt-dlp-max-sleep-interval-seconds`, `--yt-dlp-socket-timeout-seconds`,
and `--yt-dlp-user-agent`. Pass emergency compatibility
arguments with repeated `--yt-dlp-arg` flags. Each raw flag is passed as one argv
entry after the typed options to every `yt-dlp` call used by ingest, caption
download, metadata download, media download, benchmark ingest, and saved
subscription checks.

```bash
cargo run -- ingest --url "$URL" --caption-language de --transcriber-command /opt/whisper/bin/whisper
cargo run -- ingest --url "$URL" --yt-dlp-cookies-from-browser brave
cargo run -- ingest --url "$URL" --yt-dlp-timeout-seconds 120 --transcriber-timeout-seconds 1800
cargo run -- ingest --url "$URL" --no-asr
```

By default the tool requests manual and auto captions in English and transcribes
the audio with [native-whisperx](https://github.com/moritzbrantner/native-whisperx),
linked as a library at the exact revision pinned in `Cargo.toml` (Whisper `small`,
no word alignment). It detects the spoken language from the first 30 s of audio
(Whisper language ID) and decodes in it. One transcription session keeps
the model loaded across videos; it downloads into the Hugging Face cache on first
use. Build with `--features cuda` to run it on the GPU when one is present; a
failed GPU run is retried on the CPU. Every ASR stream records the producer
(`asrProducer`: provider, revision, model config) and the run (`asrRun`: model,
device, CPU fallback) in its `processing_config`.

VAD is selected automatically. A cached Silero VAD model that loads with ONNX
Runtime 1.24 or newer (the Torch Hub copy under `$TORCH_HOME`, with
`ORT_DYLIB_PATH` pointing at the runtime library) is preferred; then
music-only audio stores no ASR text. Without it, energy VAD runs and can still
store words decoded from music. `asrRun.selectedVad` and
`asrRun.speechEvidence` record which VAD ran and the speech evidence behind the
text. Nothing is downloaded for this. The opt-in
`tests/asr_music_only_db.rs` checks the behavior on real audio.

`--transcriber-command` selects an explicit Whisper-CLI-compatible command
instead (called as `<command> <media> <args…> --output_dir <dir> --output_format json`).
Nothing is looked up on `PATH`. `--transcriber-timeout-seconds` applies to that
command only.

For YouTube sources, ingest downloads normalized video metadata with `yt-dlp`
into each item's `metadata/` work-dir folder. The corpus stores common filter
fields such as channel/uploader ids, thumbnails, counts, categories, tags, live
status, availability, and age limit alongside the full normalized metadata JSON.

Source media is acquired only for the enabled stages that still need to run.
Captions, metadata, entities and translations download no media blob. ASR and
voices fetch an audio-only stream (`ba/wa*`; yt-dlp's default `lang` sort picks
the original-language track over auto-dubs). Scenes request video capped at
360p, faces and OCR at 720p (`bv*[height<=H]+ba/b[height<=H]/wv*+ba/w`); one
video download serves every stage. Each acquisition is recorded in
`videos.media_acquisition` with the yt-dlp format ids, the audio track's
language, the file's byte size and its SHA-256. A later plan that needs more
(video after audio, or a higher cap) acquires again, as does a plan whose
recorded file was removed. Local `--input` files are used as they are and never
re-acquired.

Downloaded media is temporary by default. Once every enabled stage that needs it
(ASR, voices, scenes, faces, OCR) in every corpus plan containing the video has
committed current output, the file and its yt-dlp info JSON are deleted,
`local_video_path` is cleared and the acquisition record keeps `deletedAt`,
`deletionReason` and the scene fingerprint, so captions, transcripts, search,
exports and stage reuse keep working without the file. Media stays while a stage
is unavailable, failed, interrupted or still running, or while another run holds
it. Files a later acquisition superseded (audio after video was fetched) are
deleted at the same point. Only files proven to be this corpus's downloads are
touched: a recorded acquisition of a remote source inside its own
`<item>/media/` directory, not a symlink, with the recorded size and SHA-256.
Local `--input` files and media downloaded before acquisitions were recorded are
never deleted. Pass `ingest --keep-media` (or `keepMedia: true` when running a
plan through the API) to keep the media of that run. A later plan that needs the
media again acquires it again.

## Process a list of videos (workflow plan)

`process` takes a list of videos from ingest to citable export in one command. A
plan file names the corpus, the videos and the stages:

```bash
cargo run -- process --plan workflows/cc-by-sample.plan.json \
  --out-dir use-case-output/cc-by-sample --migrate
```

For every video it downloads the metadata, and drops the video unless its stated
YouTube licence contains `requireLicense` (default `Creative Commons`; `""`
accepts any). It then ingests the captions, adds the video to the corpus and runs
the corpus plan: the detectors listed under `detectors` become the corpus default,
media is acquired once for the stages that run, and it is deleted after they stored
their output. Finally it writes the corpus's exports (`source-span.json`,
`corpus-core.jsonl`, `belief-evidence.json`) and `workflow-report.json` into
`--out-dir`. The report lists each video's licence, every stage outcome, the
deleted or retained media, and each export's SHA-256. The command exits non-zero
when a video or an enabled stage failed. A missing OCR model, ONNX Runtime or video
decoder is a failed stage, not a successful scan with no on-screen text.

| Plan field         | Default            | Meaning                                                                                         |
| ------------------ | ------------------ | ----------------------------------------------------------------------------------------------- |
| `corpus`           | required           | Corpus slug; created on first use                                                               |
| `corpusName`       | the slug           | Name of a newly created corpus                                                                  |
| `videos`           | required           | YouTube video URLs                                                                              |
| `detectors`        | required           | Enabled detectors, as ids or `{"detector": "translate_spoken", "targetLanguages": ["de"]}`      |
| `requireLicense`   | `Creative Commons` | Text the video's YouTube licence must contain                                                   |
| `captionLanguages` | `["en"]`           | Caption languages to fetch                                                                      |
| `transcriber`      | native-whisperx    | `{"command": "...", "args": [...], "timeoutSeconds": n}` for ASR of videos no source configures |
| `exports`          | all three          | `source-span`, `corpus-core`, `belief-evidence`                                                 |
| `keepMedia`        | `false`            | Keep downloaded media after processing                                                          |
| `extracts`         | none               | Media extracts to cut before the media is released (see below)                                  |

Running the same plan again reuses every stored stage, downloads nothing and
writes byte-identical exports. If a stage has to run again (for example after a
transcriber change) and the media must be downloaded again, every enabled media
stage runs on the new file, and that file is deleted afterwards. `--refresh`
re-ingests and reruns every stage. `export --corpus <slug>` writes one corpus's
exports later without a plan.

## Media extracts (clips, audio excerpts, keyframes)

Downstream tools can bundle small, verifiable extracts of a span instead of a whole
video:

```bash
cargo run -- extract --youtube-id BnY2JdBrvaI --start 10 --end 14 \
  --out-dir use-case-output/extracts
```

This writes `<out-dir>/<youtube id>/span-<start ms>-<end ms>/` (or
`scenes-<digest>/` for `--scene <id>` selections) with:

- `clip.mp4`: the stored scenes the span overlaps, cut at their boundaries
  (H.264 + AAC);
- `audio.m4a`: the same range, audio only (AAC);
- `keyframe-<scene index>.png`: the midpoint frame of each covering scene;
- `manifest.json` (`media_extract@1`): each file's SHA-256, size, range and scene
  ids; the source media's SHA-256 and yt-dlp format ids; the video's stated
  licence; the producer revision, the ffmpeg version, the cutter config and its
  hash; and the scene run's detector revision and config hash.

A span without scene evidence gets only the audio excerpt of exactly the span; the
manifest lists the clip and keyframes as skipped. Videos whose licence is not
Creative Commons are refused unless you pass `--allow-non-cc`. `--kind
clip,audio,keyframes` selects what to cut, and `--max-height` (default 360, the
height scenes are detected at) caps the source video. If the media was already
released, `extract` downloads it again and deletes it after cutting
(`--keep-media` keeps it). The same inputs give byte-identical files, and an
existing extract whose files still match its manifest is reused without media.

In a plan, `extracts` entries are cut from the media the stages used, before it is
released, into `<out-dir>/extracts/`, and `workflow-report.json` lists each
manifest's SHA-256:

```json
"extracts": [{ "video": "https://www.youtube.com/watch?v=BnY2JdBrvaI",
               "startSeconds": 10, "endSeconds": 14 }]
```

Fields: `video` (one of the plan's URLs), `startSeconds`/`endSeconds` or
`sceneIds`, `kinds` (default all three) and `maxHeight` (default 360). The plan's
`requireLicense` applies.

## Subscriptions

Store channels or playlists and check them later for new videos:

```bash
cargo run -- subscribe \
  --channel-url "https://www.youtube.com/@Distinguo/videos" \
  --name "Distinguo" \
  --max-items 20 \
  --no-asr \
  --migrate

cargo run -- subscriptions add --playlist-url "https://www.youtube.com/playlist?list=..."
cargo run -- subscriptions list
cargo run -- subscriptions check
cargo run -- status
```

`subscriptions check` discovers videos with `yt-dlp`, remembers which videos
were already seen for each subscription, and ingests only newly discovered
items.

While the local server runs (`cargo run` without a subcommand), every enabled
monitored source is checked automatically on its own interval (default 6 hours,
set with `subscriptions add --check-interval-seconds` or edited per source in the
Sources view, which also shows the last check result and the next or overdue
check). After a restart, each overdue source gets one prompt catch-up check and
then resumes its interval. Check now remains available and joins a check of the
same source that is already running. Checks while the server is stopped do not
happen. The CLI watch mode remains for use without the server:

```bash
cargo run -- subscriptions check --watch --interval-seconds 3600
```

Use `status` to see both monitored sources and videos already known to the
corpus:

```bash
cargo run -- status
cargo run -- videos --parsed
cargo run -- videos --downloaded --limit 25
```

## Review-first sources

A tracked channel or playlist analyzes newly discovered videos automatically by default. Set it
to **Hold for review first** (`--processing-policy review-first` on `subscribe`, or in the Sources
panel) to only register new videos; approve them from the source's "Awaiting review" list. A
video that an automatic source also tracks is analyzed without approval, once.

## Web API Ingest Jobs

The browser UI submits ingest work as a background job by default. `POST
/api/sources` accepts `"async": true` and returns `202 Accepted` with `jobId`
and the initial `ingestRun`. Poll `GET /api/ingest-runs/{id}` for status and
`GET /api/ingest-runs?limit=20` for recent runs. Omitting `"async"` keeps the
older synchronous response behavior.

The persistent `ingest_runs.status` values remain `running`, `completed`, and
`failed`. Responses also include the corpus-owned `ingestRun.job.status`
projection: `running`, `succeeded`, or `failed`. The web/API layer owns this
small lifecycle directly instead of depending on a generic job framework.

## Benchmark

```bash
cargo run -- ingest \
  --channel-url "https://www.youtube.com/@Distinguo/videos" \
  --max-items 3 \
  --no-asr \
  --migrate

cargo run -- benchmark --max-items 3 --migrate
```

The benchmark preset uses Distinguo long-form videos, indexes captions by
default, skips ASR unless `--with-asr` is passed, stores files under
`use-case-output/youtube-corpus-benchmarks/distinguo`, and returns a JSON report
with ingest and search timings.
