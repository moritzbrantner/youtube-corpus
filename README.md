# youtube-corpus

`youtube-corpus` is a Rust CLI for building and searching a local YouTube
transcript corpus in Postgres. Running the program with no subcommand starts a
local browser UI backed by the same Rust library and HTTP API. It is not a
Tauri desktop app.

The corpus stores transcript rows in Postgres and uses Postgres full-text
search plus `pgvector` for semantic search.

## Prerequisites

- Rust stable
- Bun
- Docker, for the local Postgres service
- `yt-dlp`, for YouTube discovery, metadata, captions, and media downloads
- Optional CUDA toolkit, to build ASR for the GPU (`--features cuda`)

Binary release users only need the downloadable CLI archive with its embedded
browser UI.

Source builds fetch the capability crates (`nlp-stack`, `moenarch-foundation`,
`visual-analysis`) from exact public git revisions pinned in `Cargo.toml`, so a
plain clone builds without sibling checkouts:

```bash
git clone https://github.com/moritzbrantner/youtube-corpus.git
cd youtube-corpus
bun install --frozen-lockfile
bun run build
cargo build --release --locked
```

This source graph does not depend on `rust-packages` or on publishing a new
crate version before ordinary development can proceed.

## Quick Start

```bash
./scripts/start.sh
```

This creates `.env` only when missing, starts or reuses Compose Postgres, installs
frontend dependencies (including wasm-pack when missing), builds the app,
applies migrations, then opens
`http://127.0.0.1:1420`. The server stays in the foreground; press Ctrl+C to stop it.
A repeated start preserves your configuration and data and reuses a valid frontend
build. The repository keeps Bun's isolated package links project-local because the
global virtual store hides companion React declaration types from TypeScript.
This project setting leaves your global Bun configuration unchanged. Starting the app downloads build dependencies when needed, but no media or
analysis models.

`bun run start` is an alias. The shell entrypoint can also diagnose a missing Bun
installation. Docker Compose or Podman Compose supplies local Postgres; set
`DATABASE_URL` in `.env` to use an existing database instead. Startup's database
setting overrides `youtube-corpus.conf`; explicit startup flags take precedence.

```bash
./scripts/start.sh --port 1421 --no-open
```

## Web UI

Start the local web UI with defaults:

```bash
cargo run
```

Use another port without opening a browser:

```bash
cargo run -- --port 1421 --no-open
```

Use the explicit serve command:

```bash
cargo run -- serve --host 0.0.0.0 --port 1420
```

The web server reads `DATABASE_URL` from the process environment, or from
`--database-url`. The browser UI cannot override the database URL per request.

If the current directory contains `youtube-corpus.conf`, the CLI reads it before
parsing command-line arguments. Put the same arguments in this file that you
would pass to `youtube-corpus`; quoting and `#` comments use shell-style syntax.
Arguments typed on the command line are applied after the config file, so scalar
flags such as `--port` or `--database-url` can be overridden per run.

```conf
--database-url postgres://postgres:postgres@localhost:5432/youtube_corpus
--port 1420
--no-open
--yt-dlp-cookies-from-browser brave
--yt-dlp-retries 5
--yt-dlp-fragment-retries 5
```

Settings an operator may need to change:

| Setting                           | Default                            | Meaning                                                                                                     |
| --------------------------------- | ---------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| `--database-url` / `DATABASE_URL` | none                               | Postgres to use; the flag wins, and a blank value counts as not set                                         |
| `--host`, `--port`                | `127.0.0.1`, `1420`                | Address of the local server                                                                                 |
| `--allowed-origin`                | `https://moritzbrantner.github.io` | Origin of the hosted frontend that may call this server from the browser                                    |
| `serve --work-dir`                | `use-case-output/youtube-corpus`   | Media, captions and output of requests that name no directory; commands that write there take the same flag |
| `serve --model-dir`               | `use-case-output/models`           | Model cache for faces, voices, OCR, entities and translation                                                |
| `TEXT_EMBEDDINGS_MODEL_DIR`       | `use-case-output/models`           | Embedding model bundle, see [search](docs/search.md)                                                        |

`bun dev` starts the Rust process the same way, so it also picks up
`youtube-corpus.conf` from the repository root.

For frontend development, run the Rust API and Vite separately:

```bash
cargo run -- --no-open
bun run dev:frontend
```

Vite runs on `http://127.0.0.1:5173` and proxies `/api` to the Rust server on
`http://127.0.0.1:1420`, or on `YOUTUBE_CORPUS_SERVER` when that is set.

## Using the corpus

```bash
cargo run -- ingest --url "https://www.youtube.com/watch?v=jNQXAC9IVRw" --migrate
cargo run -- search --query "first uploaded youtube video" --mode hybrid
cargo run -- status
```

`cargo run -- --help` lists every command. The details are in `docs/` (from a release archive,
read them [on GitHub](https://github.com/moritzbrantner/youtube-corpus/tree/main/docs)):

| Topic                                                                         | Document                                                   |
| ----------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Ingest, workflow plans, media extracts, subscriptions, ingest jobs, benchmark | [docs/ingest.md](docs/ingest.md)                           |
| Detector profiles, faces, voices, entities                                    | [docs/detectors.md](docs/detectors.md)                     |
| Search modes, citations, triage, corpus statistics                            | [docs/search.md](docs/search.md)                           |
| Downstream export formats                                                     | [docs/exports.md](docs/exports.md)                         |
| Module boundaries, data flow, generated data                                  | [docs/architecture.md](docs/architecture.md)               |
| Development setup and tests                                                   | [docs/development.md](docs/development.md)                 |
| Discovery frontier and external workflows                                     | [docs/discovery-workflows.md](docs/discovery-workflows.md) |
| Product intent                                                                | [docs/DECISION-ATLAS.md](docs/DECISION-ATLAS.md)           |

## On-screen text (OCR)

Enable **On-screen text (OCR)** in a detector profile and run the video plan. The
corpus acquires 720p video as needed, detects content scenes through its pinned
`visual-analysis` adapter and recognizes text in representative scene frames using
the upstream TrOCR printed-text ONNX model. The upstream tracker groups repeated
observations into time-aligned visual-text tracks. The corpus stores both raw
observations and independently searchable tracks, with frame/time, scene, model,
input and configuration provenance. A completed scan with no recognized text is
recorded distinctly from a video that has not been scanned.

The model bundle downloads into the configured model cache under `ocr/` only on a
requested run; opening the app does not download it. ONNX Runtime 1.24 (API 24)
is required; set `ORT_DYLIB_PATH` when its shared library is outside the loader
path. The printed-text recognizer is line-oriented: dense slide layouts and
complex multilingual text still need real-video quality acceptance, and no
language is inferred when the producer does not supply one. An inference or
download failure leaves earlier evidence intact and is reported as failed.
OCR media is managed by the same acquire-on-demand, release-after-processing
policy as the other media detectors.

## Translated text

Translation is opt-in per detector profile, separately for **spoken transcripts**
(`translate_spoken`) and **on-screen text** (`translate_ocr`), with one or more target languages
per corpus default, source and video override. Running the stage translates the video's
preferred transcript stream or its OCR tracks with the native-whisperx planner and its
Marian/OPUS-MT provider (en, de, fr, es, it, pt, nl, pl; other pairs pivot through English).
The pinned free models download into `use-case-output/models/translation` on first use.

Translations are stored beside the original spans with source/target language, modality,
timestamps and provider/model/configuration provenance, and are indexed for corpus search: a
translated hit is marked **Translated** with its languages and original text, and links to the
original time in the video. Unchanged translations are reused per span and target; adding a
target generates only that language. Unsupported languages, missing source evidence and failed
targets are reported per target and never appear translated. Search does not translate queries.

## Diagnostics

Check local prerequisites without requiring a configured database:

```bash
cargo run -- diagnostics
cargo run -- diagnostics --transcriber-command /opt/whisper/bin/whisper
```

The report includes database reachability and migration readiness when
`DATABASE_URL` is configured, plus availability/version checks for `yt-dlp`,
`ffmpeg`, `ffprobe`, the native-whisperx revision and device, and a configured
transcriber command.

## API Schema

The HTTP API surface is exposed without requiring a database connection:

```bash
cargo run -- api-schema
cargo run -- api-schema --typescript
```

The same contract is available from the web server at `GET /api/schema`. Treat
the schema output as the source of truth for operation ids, example requests,
and execution-plan metadata.

## Verification

Canonical validation:

```bash
bun install --frozen-lockfile
bun run verify
```

Expanded validation:

```bash
bun run build
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
bun run verify:postgres
```

`bun run verify:fast` runs the deterministic checks without Docker. `bun run
verify:postgres` starts the local Postgres service when `DATABASE_URL` is unset
and uses a disposable `youtube_corpus_verify` database. Network-backed `yt-dlp`
tests are intentionally separate under `bun run verify:yt-dlp`.

`bun run verify:startup` exercises the one-command launch in a temporary clone
against a uniquely named disposable database on Compose Postgres. It checks
missing-tool diagnostics, HTTP/schema readiness, preserved configuration and a
second start without rebuilding unchanged frontend output. It leaves existing
corpus databases and the running local server alone.

See [docs/architecture.md](docs/architecture.md) and
[docs/development.md](docs/development.md) for implementation details.
