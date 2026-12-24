# Agent Instructions

## Project Purpose

This repository is a Rust CLI for building a searchable YouTube transcript
corpus in Postgres. Running the binary with no subcommand starts a local browser
UI served by the Rust process. It consumes `nlp-stack`, `moenarch-foundation` and `visual-analysis` through
exact-revision git dependencies on their public repositories (owner decision,
#40) for transcript parsing, embeddings, runtime, and ingest. Bump a `rev` only
to a pushed, reviewed commit; keep the `[patch.crates-io]` foundation/text-core
revisions aligned with what the pinned nlp-stack and visual-analysis declare;
never add sibling `path` dependencies or publish crates to unblock work.

Product intent lives in [docs/DECISION-ATLAS.md](docs/DECISION-ATLAS.md). Read applicable Decisions and open Questions before changing the product; the Atlas does not claim implementation or human acceptance. The roadmap sequences work rather than replacing product intent.

## Authority boundaries

Machine-readable in `.repository.toml` (`[architecture]`); keep both lists identical.

- Owns: `youtube-corpus/media-ingest-orchestration`, `youtube-corpus/corpus-persistence`, `youtube-corpus/corpus-identity`, `youtube-corpus/timeline-alignment`, `youtube-corpus/corpus-retrieval`, `youtube-corpus/subscriptions`
- Adapts: `audio-analysis/transcription`, `audio-analysis/speakers`, `visual-analysis/video-ingest`, `visual-analysis/ocr`, `visual-analysis/scene-detection`, `visual-analysis/faces`, `nlp-stack/text-transcripts`, `nlp-stack/text-embeddings`, `nlp-stack/text-lexical`, `nlp-stack/text-linguistics`, `moenarch-foundation/runtime`
- Non-authoritative: `audio-analysis/transcription`, `audio-analysis/speakers`, `visual-analysis/ocr`, `visual-analysis/scene-detection`, `visual-analysis/faces`, `nlp-stack/text-transcripts`, `nlp-stack/text-embeddings`, `nlp-stack/text-lexical`, `nlp-stack/text-linguistics`

## Local Services

This project uses Docker services for local development or tests: `postgres`.

## Where things go

[docs/architecture.md](docs/architecture.md) maps the modules. The rules that are easy to miss:

- `src/web/` holds one file per HTTP resource. A handler parses the request, calls the library
  module that owns the data, and maps its error through `ApiError`. SQL and domain rules belong
  in the library module, so the CLI and the server share them. Handlers use the pool of
  `WebContext`; they do not open connections.
- Library modules never import `cli` or `web`.
- `src/config.rs` owns every setting and default that more than one module uses, including how
  `DATABASE_URL` is resolved. Name a default there instead of repeating the literal.
- `src/detectors.rs` resolves which detectors apply to a video; `src/detectors/run.rs` runs them.
- The frontend API client is split like `src/web/`: `src/app/features/corpora/client/<resource>.ts`
  (not `api/`: the browser tests mock every URL containing `/api/`, dev-server modules included).
  Its types are written by hand; `api-schema` lists operations and examples, not response types.
- `build.rs` hashes every `.rs` file under `src/` into the processor revision recorded with
  transcripts, so any source edit changes that revision.
- Do not add heuristic language processing or fallbacks: a missing model is an error.
- The README is the entry point. Feature reference goes into `docs/`.

## Commands

```bash
bun install --frozen-lockfile
bun run build
bun run verify
bun run verify:fast
cargo fmt --check
cargo check
cargo test
bun run verify:postgres
```

## Conventions

- Keep generated media and downloaded captions under `use-case-output/`.
- Do not commit local Postgres data, videos, audio, captions, or transcripts.
- Prefer deterministic tests that do not require network access. Mark real
  `yt-dlp`, Postgres, or ASR integration tests as ignored or skip when required
  tools/environment variables are missing.
