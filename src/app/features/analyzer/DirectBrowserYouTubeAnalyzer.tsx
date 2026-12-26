import * as React from "react";

import type { VideoAnalysisReport } from "../../api";
import { applyBrowserCaptionAcquisition } from "./browser-acquisition-report";
import { buildBrowserVideoAnalysis } from "./browser-analysis";
import { BrowserReport } from "./BrowserReport";
import { languageChoices, languageName, sameLanguage } from "./caption-languages";
import { attemptLines, captionProblem, type CaptionProblem } from "./caption-problem";
import { CopyButton } from "./CopyButton";
import { EXAMPLE_LANGUAGE, EXAMPLE_TITLE, exampleTranscript } from "./example-transcript";
import { HelperSetup } from "./HelperSetup";
import { loopbackPermission, useLocalHelper, type HelperState } from "./local-helper";
import { clockTime, transcriptFile, type TranscriptSource } from "./transcript-tools";
import {
  acquireYouTubeCaptions,
  browserLanguages,
  BrowserYouTubeAcquisitionError,
  type AcquisitionStep,
  type BrowserCaptionAcquisition,
} from "./youtube-browser-extractor";
import { parseYouTubeVideoUrl, videoLinkProblem, type ParsedYouTubeUrl } from "./youtube-url";
import "./browser-analysis.css";

/** A public 75-second video under a Creative Commons licence, with automatic captions. */
const SAMPLE_VIDEO = "https://www.youtube.com/watch?v=7bHleRTEmZ0";

type Origin = "youtube" | "pasted" | "example";

type Result = {
  report: VideoAnalysisReport;
  source: TranscriptSource;
  origin: Origin;
  acquisition: BrowserCaptionAcquisition | null;
  requestedLanguage: string | null;
};

type Work =
  | { status: "idle" }
  | { status: "ready" }
  | { status: "canceled" }
  | { status: "running"; video: ParsedYouTubeUrl; step: AcquisitionStep }
  | {
      status: "failed";
      video: ParsedYouTubeUrl;
      language: string | null;
      problem: CaptionProblem;
      details: string[];
    }
  | { status: "done"; video: ParsedYouTubeUrl | null; result: Result; revision: number };

export function shouldUseDirectBrowserAnalyzer() {
  if (typeof window === "undefined") return false;
  const requestedMode = new URLSearchParams(window.location.search).get("mode");
  return requestedMode === "browser" || window.location.hostname.endsWith("github.io");
}

export function DirectBrowserYouTubeAnalyzer() {
  const [link, setLink] = React.useState(() => linkParameters().url);
  const [linkProblem, setLinkProblem] = React.useState<string | null>(null);
  const [pasted, setPasted] = React.useState("");
  const [pasteProblem, setPasteProblem] = React.useState<string | null>(null);
  const [work, setWork] = React.useState<Work>({ status: "idle" });
  const [setupOpen, setSetupOpen] = React.useState(false);
  const [pasteOpen, setPasteOpen] = React.useState(false);
  const helper = useLocalHelper();

  const linkInput = React.useRef<HTMLInputElement | null>(null);
  const resultHeading = React.useRef<HTMLHeadingElement | null>(null);
  const outcome = React.useRef<HTMLElement | null>(null);
  const request = React.useRef<AbortController | null>(null);
  const revision = React.useRef(0);

  const running = work.status === "running";

  React.useEffect(() => {
    void openSharedLink();
    return () => request.current?.abort();
  }, []);

  // Bring progress and outcome into view: on a phone they are below the form.
  React.useEffect(() => {
    const shown = work.status === "done" || work.status === "failed";
    if (shown) resultHeading.current?.focus({ preventScroll: true });
    outcome.current?.scrollIntoView({ block: work.status === "done" ? "start" : "nearest" });
  }, [work]);

  async function openSharedLink() {
    const { url, language, example } = linkParameters();
    if (example) {
      showExample();
      return;
    }
    const video = parseYouTubeVideoUrl(url);
    if (!video) return;
    // Reading may make the browser ask for permission; wait for the button press in that case.
    if ((await loopbackPermission()) === "prompt") {
      setWork((current) => (current.status === "idle" ? { status: "ready" } : current));
    } else {
      void readCaptions(video, language);
    }
  }

  function abandonRequest() {
    request.current?.abort();
    request.current = null;
  }

  function finish(video: ParsedYouTubeUrl | null, result: Result) {
    revision.current += 1;
    setWork({ status: "done", video, result, revision: revision.current });
  }

  async function readCaptions(video: ParsedYouTubeUrl, language: string | null) {
    abandonRequest();
    const controller = new AbortController();
    request.current = controller;
    setLinkProblem(null);
    setWork({ status: "running", video, step: "direct" });

    try {
      const preferred = browserLanguages();
      const acquisition = await acquireYouTubeCaptions(video, {
        preferredLanguages: language ? [language, ...preferred] : preferred,
        signal: controller.signal,
        onStep: (step) => {
          if (request.current === controller) setWork({ status: "running", video, step });
        },
      });
      if (request.current !== controller) return;
      const report = applyBrowserCaptionAcquisition(
        buildBrowserVideoAnalysis(video, acquisition.transcriptText),
        acquisition,
      );
      if (acquisition.transport === "local-yt-dlp") helper.report("running");
      rememberVideo(video, language);
      finish(video, {
        report,
        source: {
          url: video.canonicalUrl,
          title: report.video.title,
          channel: report.video.channel,
          language: acquisition.track.languageCode,
          automatic: acquisition.track.sourceKind === "caption_auto",
        },
        origin: "youtube",
        acquisition,
        requestedLanguage: language,
      });
    } catch (caught) {
      if (request.current !== controller) return;
      const attempts = caught instanceof BrowserYouTubeAcquisitionError ? caught.attempts : [];
      const problem = captionProblem(attempts, navigator.onLine);
      setWork({
        status: "failed",
        video,
        language,
        problem,
        details: attempts.length
          ? attemptLines(attempts)
          : [caught instanceof Error ? caught.message : String(caught)],
      });
      if (problem.kind === "helper-offline") {
        const forbidden = (await loopbackPermission()) === "denied";
        helper.report(forbidden ? "forbidden" : "not-running");
      }
    }
  }

  function showSetup() {
    setSetupOpen(true);
    // After React has opened the steps.
    window.requestAnimationFrame(() => {
      const steps = document.getElementById("helper-steps");
      steps?.querySelector("summary")?.focus({ preventScroll: true });
      steps?.scrollIntoView({ block: "start" });
    });
  }

  function submitLink(event: React.FormEvent) {
    event.preventDefault();
    const video = parseYouTubeVideoUrl(link);
    if (!video) {
      setLinkProblem(videoLinkProblem(link));
      linkInput.current?.focus();
      return;
    }
    // A shared link names a language for its own video only.
    const shared = linkParameters();
    const sameVideo = parseYouTubeVideoUrl(shared.url)?.videoId === video.videoId;
    void readCaptions(video, sameVideo ? shared.language : null);
  }

  function changeLink(next: string) {
    setLink(next);
    setLinkProblem(null);
    if (running) cancel();
  }

  function cancel() {
    abandonRequest();
    setWork({ status: "canceled" });
  }

  function showExample() {
    abandonRequest();
    const vtt = transcriptFile("vtt", exampleTranscript(), NO_SOURCE);
    const report = buildBrowserVideoAnalysis(NO_VIDEO, vtt);
    rememberExample();
    finish(null, {
      report: withLanguage(report, EXAMPLE_LANGUAGE),
      source: { ...NO_SOURCE, title: EXAMPLE_TITLE, language: EXAMPLE_LANGUAGE },
      origin: "example",
      acquisition: null,
      requestedLanguage: null,
    });
  }

  function changePasted(next: string) {
    setPasted(next);
    setPasteProblem(null);
    // The result on screen no longer belongs to this text.
    if (work.status === "done" && work.result.origin === "pasted") setWork({ status: "idle" });
  }

  function showPasted(event: React.FormEvent) {
    event.preventDefault();
    if (!pasted.trim()) {
      setPasteProblem("Paste a transcript or open a file first.");
      return;
    }
    const video = parseYouTubeVideoUrl(link);
    abandonRequest();
    if (video) rememberVideo(video, null);
    finish(video, {
      report: buildBrowserVideoAnalysis(video ?? NO_VIDEO, pasted),
      source: { ...NO_SOURCE, url: video?.canonicalUrl ?? null },
      origin: "pasted",
      acquisition: null,
      requestedLanguage: null,
    });
  }

  async function openFile(event: React.ChangeEvent<HTMLInputElement>) {
    const input = event.currentTarget;
    const file = input.files?.[0];
    if (!file) return;
    try {
      changePasted(await file.text());
    } catch {
      setPasteProblem(`${file.name} could not be read. Choose it again.`);
    } finally {
      input.value = "";
    }
  }

  return (
    <main className="analyzer-shell caption-reader">
      <header className="analyzer-header">
        <div>
          <h1>Read what is said in a YouTube video</h1>
          <p>
            Get the captions of a video as text you can search, copy and download, and see what it
            talks about and when.
          </p>
        </div>
        <nav className="analyzer-nav" aria-label="Project">
          <a href="https://github.com/moritzbrantner/youtube-corpus">Source on GitHub</a>
        </nav>
      </header>

      <section className="analyzer-input-panel" aria-label="Choose a video">
        <form onSubmit={submitLink} className="analyzer-form" noValidate>
          <label htmlFor="youtube-url">Video link</label>
          <div className="analyzer-input-row">
            <input
              ref={linkInput}
              id="youtube-url"
              type="text"
              inputMode="url"
              autoComplete="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder="https://www.youtube.com/watch?v=…"
              value={link}
              aria-invalid={linkProblem !== null}
              aria-describedby={linkProblem ? "youtube-url-problem" : undefined}
              onChange={(event) => changeLink(event.target.value)}
            />
            <button type="submit" disabled={running}>
              {running ? "Reading captions…" : "Get captions"}
            </button>
          </div>
          {linkProblem ? (
            <p id="youtube-url-problem" className="field-error" role="alert">
              {linkProblem}
            </p>
          ) : null}
          <div className="first-tries">
            <button type="button" className="tool-button" onClick={showExample}>
              See an example result
            </button>
            <button
              type="button"
              className="tool-button"
              onClick={() => {
                changeLink(SAMPLE_VIDEO);
                linkInput.current?.focus();
              }}
            >
              Fill in a sample link
            </button>
          </div>
        </form>

        <HelperSetup
          state={helper.state}
          onCheck={helper.check}
          open={setupOpen}
          onOpenChange={setSetupOpen}
        />

        <details
          className="panel-details"
          open={pasteOpen}
          onToggle={(event) => setPasteOpen(event.currentTarget.open)}
        >
          <summary>Paste a transcript instead</summary>
          <form className="browser-transcript-editor" onSubmit={showPasted}>
            <p>
              On a computer, open the video on YouTube, open its description and choose “Show
              transcript”. Select the lines, copy them and paste them here. With the video link
              filled in above, the times lead back to the video.
            </p>
            <label htmlFor="transcript-input">Transcript text</label>
            <textarea
              id="transcript-input"
              value={pasted}
              onChange={(event) => changePasted(event.target.value)}
              placeholder={"0:00\nWelcome back.\n0:04\nToday we are talking about…"}
              spellCheck={false}
              aria-invalid={pasteProblem !== null}
              aria-describedby={pasteProblem ? "transcript-problem" : undefined}
            />
            {pasteProblem ? (
              <p id="transcript-problem" className="field-error" role="alert">
                {pasteProblem}
              </p>
            ) : null}
            <div className="browser-action-group">
              <button type="submit" className="tool-button">
                Show this transcript
              </button>
              <label className="browser-file-button">
                Open a .vtt, .srt or .txt file
                <input
                  type="file"
                  accept=".vtt,.srt,.txt,text/plain,text/vtt,application/x-subrip"
                  onChange={(event) => void openFile(event)}
                />
              </label>
              <span className="tool-label">The text stays in this browser.</span>
            </div>
          </form>
        </details>
      </section>

      {work.status === "canceled" || work.status === "ready" ? (
        <p className="section-note canceled-note" role="status">
          {work.status === "canceled"
            ? "Canceled. Press “Get captions” to start again."
            : "This link names a video. Press “Get captions” to read it."}
        </p>
      ) : null}

      {work.status === "running" || work.status === "failed" || work.status === "done" ? (
        <section
          ref={outcome}
          className={`preview-grid ${work.video ? "" : "preview-without-video"}`}
          aria-label="Video"
        >
          {work.video ? (
            <div className="video-frame">
              <iframe
                src={work.video.embedUrl}
                title="The video on YouTube"
                referrerPolicy="strict-origin-when-cross-origin"
                allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share"
                allowFullScreen
              />
            </div>
          ) : null}
          <div className="progress-panel">
            {work.status === "running" ? (
              <Progress step={work.step} helperState={helper.state} onCancel={cancel} />
            ) : work.status === "failed" ? (
              <div role="alert">
                <h2 ref={resultHeading} tabIndex={-1}>
                  {work.problem.title}
                </h2>
                <p>{work.problem.advice}</p>
                <div className="browser-action-group">
                  {work.problem.kind === "helper-offline" ||
                  work.problem.kind === "helper-incomplete" ? (
                    <button type="button" className="tool-button" onClick={showSetup}>
                      Show the three steps
                    </button>
                  ) : null}
                  <button
                    type="button"
                    className="tool-button"
                    onClick={() => void readCaptions(work.video, work.language)}
                  >
                    Try again
                  </button>
                  <button type="button" className="tool-button" onClick={showExample}>
                    See an example result
                  </button>
                </div>
                <details className="panel-details">
                  <summary>Technical details</summary>
                  <pre className="attempt-details" tabIndex={0}>
                    {work.details.join("\n")}
                  </pre>
                </details>
              </div>
            ) : (
              <ResultHeader
                headingRef={resultHeading}
                result={work.result}
                onLanguage={(language) =>
                  work.video ? void readCaptions(work.video, language) : undefined
                }
              />
            )}
          </div>
        </section>
      ) : null}

      {work.status === "done" ? (
        <BrowserReport
          // Remounted per result, so a search or a running name search never outlives its text.
          key={work.revision}
          report={work.result.report}
          source={work.result.source}
          videoId={work.video?.videoId ?? null}
        />
      ) : null}
    </main>
  );
}

function Progress({
  step,
  helperState,
  onCancel,
}: {
  step: AcquisitionStep;
  helperState: HelperState;
  onCancel: () => void;
}) {
  const atHelper = step === "helper";
  return (
    <>
      <h2>Reading the captions</h2>
      <p role="status">
        {!atHelper
          ? "Asking YouTube directly…"
          : helperState === "running"
            ? "The helper is reading the captions. This can take a minute."
            : "Asking the helper on this computer. If your browser asks whether this page may contact it, allow it."}
      </p>
      <ol className="pipeline-list">
        <li className="pipeline-active">
          <span aria-hidden="true">{atHelper ? "–" : "…"}</span>
          {atHelper ? "YouTube refused this page, which is usual" : "Ask YouTube directly"}
        </li>
        <li className={atHelper ? "pipeline-active" : ""}>
          <span aria-hidden="true">{atHelper ? "…" : "·"}</span>
          Ask the helper on this computer
        </li>
        <li>
          <span aria-hidden="true">·</span>
          Show the transcript
        </li>
      </ol>
      <div className="browser-action-group">
        <button type="button" className="tool-button" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </>
  );
}

function ResultHeader({
  headingRef,
  result,
  onLanguage,
}: {
  headingRef: React.RefObject<HTMLHeadingElement | null>;
  result: Result;
  onLanguage: (language: string) => void;
}) {
  const { acquisition, origin, report, requestedLanguage, source } = result;
  const duration = report.video.durationSeconds;
  const facts = [
    source.channel,
    source.language ? languageName(source.language) : null,
    source.automatic === null ? null : source.automatic ? "automatic captions" : "captions",
    duration === null ? null : clockTime(duration),
  ].filter(Boolean);

  return (
    <>
      {origin === "example" ? <span className="phase-badge">Example</span> : null}
      <h2 ref={headingRef} tabIndex={-1}>
        {source.title ?? (origin === "pasted" ? "Your transcript" : "Captions of this video")}
      </h2>
      {facts.length ? <p>{facts.join(" · ")}</p> : null}
      {origin === "example" ? (
        <p>
          A short talk written for this page, so there is no video behind its times. A real video
          gives the same view, with times that open it at that moment.
        </p>
      ) : null}
      {source.automatic ? (
        <p>
          Speech recognition wrote these captions, and YouTube may have translated them. Expect
          mistakes, most of all in names.
        </p>
      ) : null}
      {acquisition ? (
        <>
          {requestedLanguage && !sameLanguage(requestedLanguage, acquisition.track.languageCode) ? (
            <p role="status">
              There are no {languageName(requestedLanguage)} captions for this video.
            </p>
          ) : null}
          <div className="language-choice">
            <label htmlFor="caption-language">Caption language</label>
            <select
              id="caption-language"
              value={acquisition.track.languageCode}
              onChange={(event) => onLanguage(event.target.value)}
            >
              {languageChoices(acquisition).map(({ code, name }) => (
                <option key={code} value={code}>
                  {name}
                </option>
              ))}
            </select>
          </div>
        </>
      ) : null}
      {origin === "pasted" ? null : (
        <div className="browser-action-group">
          <CopyButton label="Copy link to this page" text={() => window.location.href} />
        </div>
      )}
    </>
  );
}

const NO_SOURCE: TranscriptSource = {
  url: null,
  title: null,
  channel: null,
  language: null,
  automatic: null,
};

/** Stands in for the video of a transcript that came without a link. */
const NO_VIDEO: ParsedYouTubeUrl = {
  videoId: "transcript",
  canonicalUrl: "",
  embedUrl: "",
  thumbnailUrl: "",
};

function withLanguage(report: VideoAnalysisReport, language: string): VideoAnalysisReport {
  return { ...report, streams: report.streams.map((stream) => ({ ...stream, language })) };
}

function linkParameters() {
  const parameters = new URLSearchParams(
    typeof window === "undefined" ? "" : window.location.search,
  );
  return {
    url: parameters.get("url") ?? "",
    language: parameters.get("lang"),
    example: parameters.has("example"),
  };
}

function rememberVideo(video: ParsedYouTubeUrl, language: string | null) {
  replaceParameters({ url: video.canonicalUrl, lang: language, example: null });
}

function rememberExample() {
  replaceParameters({ url: null, lang: null, example: "1" });
}

function replaceParameters(values: Record<string, string | null>) {
  const url = new URL(window.location.href);
  for (const [name, value] of Object.entries(values)) {
    if (value === null) url.searchParams.delete(name);
    else url.searchParams.set(name, value);
  }
  window.history.replaceState(null, "", url);
}
