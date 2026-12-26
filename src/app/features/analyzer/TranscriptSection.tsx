import * as React from "react";

import type { VideoAnalysisSegment } from "../../api";
import { CopyButton } from "./CopyButton";
import {
  clockTime,
  isTimed,
  transcriptFile,
  transcriptFileName,
  type TranscriptFormat,
  type TranscriptMatch,
  type TranscriptQuery,
  type TranscriptSource,
} from "./transcript-tools";

type LineRange = { start: number; end: number; matchIndex: number };

/** The transcript with find-in-page style search, copy and download. */
export function TranscriptSection({
  segments,
  source,
  videoId,
  query,
  matches,
  activeMatch,
  onQueryChange,
  onActiveMatchChange,
}: {
  segments: VideoAnalysisSegment[];
  source: TranscriptSource;
  videoId: string | null;
  query: TranscriptQuery;
  matches: TranscriptMatch[];
  activeMatch: number;
  onQueryChange: (query: TranscriptQuery) => void;
  onActiveMatchChange: (index: number) => void;
}) {
  const list = React.useRef<HTMLDivElement | null>(null);
  const timed = isTimed(segments);
  const formats: TranscriptFormat[] = timed ? ["txt", "srt", "vtt", "json"] : ["txt", "json"];

  const rangesByLine = React.useMemo(() => {
    const byLine = new Map<number, LineRange[]>();
    matches.forEach((match, matchIndex) => {
      for (const { lineIndex, start, end } of match.ranges) {
        const ranges = byLine.get(lineIndex) ?? [];
        ranges.push({ start, end, matchIndex });
        byLine.set(lineIndex, ranges);
      }
    });
    return byLine;
  }, [matches]);

  // Scroll only the transcript's own box, so typing never moves the page.
  React.useEffect(() => {
    const box = list.current;
    const line = matches[activeMatch]?.lineIndex;
    const row = line === undefined ? null : box?.children[line];
    if (!box || !(row instanceof HTMLElement)) return;
    box.scrollTop = row.offsetTop - box.clientHeight / 3;
  }, [matches, activeMatch]);

  function step(by: number) {
    if (matches.length) onActiveMatchChange((activeMatch + by + matches.length) % matches.length);
  }

  function download(format: TranscriptFormat) {
    const url = URL.createObjectURL(
      new Blob([transcriptFile(format, segments, source)], {
        type: format === "json" ? "application/json" : "text/plain;charset=utf-8",
      }),
    );
    const link = document.createElement("a");
    link.href = url;
    link.download = transcriptFileName(source.title, videoId, format);
    link.click();
    // Give the browser time to open the file before its address disappears.
    window.setTimeout(() => URL.revokeObjectURL(url), 10_000);
  }

  return (
    <section id="transcript" aria-labelledby="transcript-heading">
      <div className="section-heading">
        <h2 id="transcript-heading" tabIndex={-1}>
          Transcript
        </h2>
      </div>

      <div className="transcript-tools">
        <form
          className="transcript-search"
          role="search"
          onSubmit={(event) => {
            event.preventDefault();
            step(1);
          }}
        >
          <input
            type="search"
            aria-label="Search the transcript"
            placeholder="Search the transcript"
            value={query.text}
            onChange={(event) => onQueryChange({ text: event.target.value, wholeWords: false })}
            onKeyDown={(event) => {
              if (event.key === "Enter" && event.shiftKey) {
                event.preventDefault();
                step(-1);
              }
            }}
          />
          <button
            type="button"
            className="tool-button"
            aria-label="Previous match"
            disabled={!matches.length}
            onClick={() => step(-1)}
          >
            ↑
          </button>
          <button
            type="submit"
            className="tool-button"
            aria-label="Next match"
            disabled={!matches.length}
          >
            ↓
          </button>
          <span className="match-count" role="status">
            {!query.text.trim()
              ? ""
              : matches.length
                ? `${activeMatch + 1} of ${matches.length}`
                : "Not found"}
          </span>
        </form>
        <div className="transcript-files" role="group" aria-label="Save the transcript">
          <CopyButton label="Copy text" text={() => transcriptFile("txt", segments, source)} />
          <span className="tool-label">Download</span>
          {formats.map((format) => (
            <button
              key={format}
              type="button"
              className="tool-button"
              aria-label={`Download ${format}`}
              onClick={() => download(format)}
            >
              .{format}
            </button>
          ))}
        </div>
      </div>

      <div
        ref={list}
        className="transcript-list transcript-lines"
        tabIndex={0}
        role="region"
        aria-label="Transcript lines"
      >
        {segments.map((segment, index) => {
          const ranges = rangesByLine.get(index);
          return (
            <TranscriptRow
              key={segment.segmentId}
              text={segment.text}
              startSeconds={segment.startSeconds}
              videoUrl={source.url}
              ranges={ranges}
              active={ranges?.some((range) => range.matchIndex === activeMatch) ? activeMatch : -1}
            />
          );
        })}
      </div>
    </section>
  );
}

/** Memoized: a three-hour video has thousands of lines, and a keystroke changes a few of them. */
const TranscriptRow = React.memo(function TranscriptRow({
  text,
  startSeconds,
  videoUrl,
  ranges,
  active,
}: {
  text: string;
  startSeconds: number | null;
  videoUrl: string | null;
  ranges: LineRange[] | undefined;
  active: number;
}) {
  return (
    <div className="transcript-segment">
      <MomentLink seconds={startSeconds} videoUrl={videoUrl} />
      <p>{ranges ? highlighted(text, ranges, active) : text}</p>
    </div>
  );
});

function highlighted(text: string, ranges: LineRange[], active: number) {
  const parts: React.ReactNode[] = [];
  let position = 0;
  for (const { start, end, matchIndex } of ranges) {
    parts.push(text.slice(position, start));
    parts.push(
      <mark key={start} className={matchIndex === active ? "match-active" : undefined}>
        {text.slice(start, end)}
      </mark>,
    );
    position = end;
  }
  parts.push(text.slice(position));
  return parts;
}

/** A time that opens the video at that moment, or plain text when there is no video. */
export function MomentLink({
  seconds,
  videoUrl,
}: {
  seconds: number | null;
  videoUrl: string | null;
}) {
  if (seconds === null) return <span className="timestamp" aria-hidden="true" />;
  const time = clockTime(seconds);
  if (!videoUrl) return <span className="timestamp">{time}</span>;
  return (
    <a
      className="timestamp"
      href={`${videoUrl}&t=${Math.floor(seconds)}s`}
      target="_blank"
      rel="noreferrer"
      title={`Open the video at ${time}`}
    >
      {time}
    </a>
  );
}
