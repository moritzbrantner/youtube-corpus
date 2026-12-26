import * as React from "react";

import type { VideoAnalysisReport } from "../../api";
import {
  anchorEntities,
  CANONICAL_NER_LANGUAGES,
  loadCanonicalNer,
  modelDownloadBytes,
  nerSegments,
  NLP_STACK_REVISION,
  primaryLanguage,
  type AnchoredEntity,
  type CanonicalNer,
  type CanonicalNerResult,
} from "./canonical-ner";
import { languageName } from "./caption-languages";
import { MomentLink } from "./TranscriptSection";

type NerState =
  | { phase: "idle" }
  | { phase: "running"; loaded: number; total: number; startedAt: number }
  | { phase: "done"; result: CanonicalNerResult; entities: AnchoredEntity[]; elapsedMs: number }
  | { phase: "canceled" }
  | { phase: "error"; message: string };

// One adapter per page, created on the first opt-in run. Its worker keeps the loaded model
// across transcripts: a reload from the browser cache costs 2–5 s, a warm run well under 1 s.
// Aborting a request (cancel, or the panel unmounting for a new transcript) terminates the
// worker inside the adapter, and the next request spawns a fresh one.
let sharedNer: Promise<CanonicalNer> | null = null;

function canonicalNer() {
  sharedNer ??= loadCanonicalNer().catch((error: unknown) => {
    sharedNer = null;
    throw error;
  });
  return sharedNer;
}

/**
 * Opt-in canonical NER from NLP Stack, shown next to (never merged with) the advisory
 * lexical preview. Mount it keyed by report so a new transcript drops stale results.
 */
export function CanonicalNerPanel({ report }: { report: VideoAnalysisReport }) {
  const streamLanguage = primaryLanguage(report.streams[0]?.language);
  const [language, setLanguage] = React.useState(streamLanguage ?? "");
  const [state, setState] = React.useState<NerState>({ phase: "idle" });
  const controller = React.useRef<AbortController | null>(null);

  React.useEffect(() => () => controller.current?.abort(), []);

  async function run() {
    controller.current?.abort();
    const request = new AbortController();
    controller.current = request;
    const files = new Map<string, { loaded: number; total: number }>();
    const startedAt = performance.now();
    setState({ phase: "running", loaded: 0, total: 0, startedAt });

    try {
      const ner = await canonicalNer();
      const result = await ner.analyze(
        { language: language || null, segments: nerSegments(report.segments) },
        {
          signal: request.signal,
          onProgress: ({ detail }) => {
            const file = typeof detail.file === "string" ? detail.file : null;
            const loaded = typeof detail.loaded === "number" ? detail.loaded : null;
            const total = typeof detail.total === "number" ? detail.total : null;
            if (!file || loaded === null || total === null) return;
            files.set(file, { loaded, total });
            if (controller.current !== request) return;
            setState({ phase: "running", ...modelDownloadBytes(files), startedAt });
          },
        },
      );
      if (controller.current !== request) return;
      setState({
        phase: "done",
        result,
        entities: anchorEntities(result, report.segments),
        elapsedMs: performance.now() - startedAt,
      });
    } catch (caught) {
      if (controller.current !== request) return;
      setState(
        request.signal.aborted
          ? { phase: "canceled" }
          : { phase: "error", message: caught instanceof Error ? caught.message : String(caught) },
      );
    }
  }

  function cancel() {
    controller.current?.abort();
  }

  const running = state.phase === "running";

  return (
    <section aria-labelledby="canonical-ner-heading">
      <div className="section-heading">
        <h2 id="canonical-ner-heading">People, places and organizations</h2>
      </div>
      <p className="browser-provenance">
        Finds the names in this transcript with a language model that runs in your browser. The
        first run downloads about 140 MB from Hugging Face and jsDelivr; after that the browser
        keeps it. The transcript is not sent anywhere.
      </p>
      <div className="canonical-ner-controls">
        <label htmlFor="canonical-ner-language">Transcript language</label>
        <select
          id="canonical-ner-language"
          value={language}
          disabled={running}
          onChange={(event) => setLanguage(event.target.value)}
        >
          <option value="">Choose…</option>
          {CANONICAL_NER_LANGUAGES.map((code) => (
            <option key={code} value={code}>
              {languageName(code)}
            </option>
          ))}
          {streamLanguage && !isSupported(streamLanguage) ? (
            <option value={streamLanguage}>{streamLanguage} (unsupported)</option>
          ) : null}
        </select>
        {running ? (
          <button type="button" className="tool-button" onClick={cancel}>
            Cancel
          </button>
        ) : (
          <button
            type="button"
            className="tool-button"
            disabled={!language || report.segments.length === 0}
            onClick={() => void run()}
          >
            {state.phase === "done" || state.phase === "error" || state.phase === "canceled"
              ? "Run again"
              : "Find names"}
          </button>
        )}
      </div>
      <NerStatus state={state} />
      {state.phase === "done" && state.result.status === "completed" ? (
        <NerResults report={report} state={state} />
      ) : null}
    </section>
  );
}

function NerStatus({ state }: { state: NerState }) {
  switch (state.phase) {
    case "idle":
      return null;
    case "running":
      return (
        <p className="browser-provenance" role="status">
          {state.total > 0
            ? `Loading model… ${formatBytes(state.loaded)} of ${formatBytes(state.total)}`
            : "Loading the language model…"}
        </p>
      );
    case "canceled":
      return (
        <p className="browser-provenance" role="status">
          Canceled. No partial result is shown.
        </p>
      );
    case "error":
      return (
        <p className="analysis-error" role="alert">
          The names could not be read. Check your connection and run it again. ({state.message})
        </p>
      );
    case "done":
      return state.result.status === "unsupported-language" ? (
        <p className="browser-provenance" role="status">
          The model does not know the language &quot;{state.result.language ?? "unknown"}&quot;. It
          knows {state.result.model.supportedLanguages.map(languageName).join(", ")}.
        </p>
      ) : null;
  }
}

function NerResults({
  report,
  state,
}: {
  report: VideoAnalysisReport;
  state: Extract<NerState, { phase: "done" }>;
}) {
  const { result, entities } = state;
  const truncated = result.segments.filter((segment) => segment.truncated).length;
  return (
    <>
      <p className="browser-provenance" role="status">
        {entities.length} names in {result.segments.length} lines
        {truncated ? `. ${truncated} lines were too long to read to the end` : ""}
      </p>
      {entities.length ? (
        <ul className="canonical-ner-list">
          {entities.map((entity) => (
            <li key={`${entity.segmentId}:${entity.start}:${entity.end}`}>
              <div className="canonical-ner-entity">
                <strong>{entity.text}</strong>
                <span className="canonical-ner-label">{labelName(entity.label)}</span>
                <span className="muted-label">{Math.round(entity.score * 100)}% sure</span>
                {entity.startSeconds !== null ? (
                  <MomentLink
                    seconds={entity.startSeconds}
                    videoUrl={report.video.sourceUrl || null}
                  />
                ) : null}
              </div>
              <p className="canonical-ner-passage">
                {entity.segmentText.slice(0, entity.start)}
                <mark>{entity.segmentText.slice(entity.start, entity.end)}</mark>
                {entity.segmentText.slice(entity.end)}
              </p>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted-label">The model found no names in this transcript.</p>
      )}
      <details className="panel-details">
        <summary>Which model found these</summary>
        <p className="browser-provenance">
          Producer {result.producer.package}/{result.producer.module} (contract v
          {result.producer.contractVersion}) at nlp-stack {NLP_STACK_REVISION.slice(0, 12)} · model{" "}
          {result.model.id}@{result.model.revision.slice(0, 12)} ({result.model.dtype}, from{" "}
          {result.model.baseModel}) · {(state.elapsedMs / 1000).toFixed(1)} s
        </p>
      </details>
    </>
  );
}

function isSupported(language: string) {
  return (CANONICAL_NER_LANGUAGES as readonly string[]).includes(language);
}

function labelName(label: string) {
  if (label === "PER") return "Person";
  if (label === "LOC") return "Place";
  if (label === "ORG") return "Organization";
  return label;
}

function formatBytes(bytes: number) {
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}
