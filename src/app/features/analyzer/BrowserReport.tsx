import * as React from "react";

import type { VideoAnalysisReport } from "../../api";
import { CanonicalNerPanel } from "./CanonicalNerPanel";
import { MomentLink, TranscriptSection } from "./TranscriptSection";
import {
  clockTime,
  findMatches,
  type TranscriptMatch,
  type TranscriptQuery,
  type TranscriptSource,
} from "./transcript-tools";

type Topic = { text: string; matches: TranscriptMatch[] };

const MAX_WORDS = 8;
const MAX_PHRASES = 6;

/** What is talked about first, then the transcript, then what most visitors do not need. */
export function BrowserReport({
  report,
  source,
  videoId,
}: {
  report: VideoAnalysisReport;
  source: TranscriptSource;
  videoId: string | null;
}) {
  const { segments } = report;
  const [query, setQuery] = React.useState<TranscriptQuery>({ text: "", wholeWords: false });
  const [activeMatch, setActiveMatch] = React.useState(0);
  const matches = React.useMemo(() => findMatches(segments, query), [segments, query]);

  const { words, phrases, sentences } = React.useMemo(() => overview(report), [report]);
  const duration = report.video.durationSeconds;

  function search(next: TranscriptQuery) {
    setQuery(next);
    setActiveMatch(0);
  }

  function showInTranscript(text: string, match = 0) {
    setQuery({ text, wholeWords: true });
    setActiveMatch(match);
    const heading = document.getElementById("transcript-heading");
    heading?.focus({ preventScroll: true });
    heading?.scrollIntoView({ block: "start" });
  }

  return (
    <div className="report-stack">
      <section aria-labelledby="topics-heading">
        <div className="section-heading">
          <h2 id="topics-heading">What it is about</h2>
        </div>
        {words.length ? (
          <>
            <p className="section-note">
              The words and phrases said most often
              {duration ? ", with a mark at each moment they are said" : ""}. Choose one to find it
              in the transcript.
            </p>
            <div className="topic-columns">
              <TopicList
                title="Words"
                topics={words}
                duration={duration}
                onChoose={showInTranscript}
              />
              {phrases.length ? (
                <TopicList
                  title="Phrases"
                  topics={phrases}
                  duration={duration}
                  onChoose={showInTranscript}
                />
              ) : null}
            </div>
          </>
        ) : (
          <p className="section-note">The transcript is too short to pick out topics.</p>
        )}
        {sentences.length ? (
          <div className="key-sentences">
            <h3>Key sentences</h3>
            <p className="section-note">
              Copied from the transcript: the sentences that use the most frequent words.
            </p>
            <ul>
              {sentences.map(({ text, seconds }) => (
                <li key={text}>
                  <MomentLink seconds={seconds} videoUrl={source.url} />
                  <span>{text}</span>
                </li>
              ))}
            </ul>
          </div>
        ) : null}
      </section>

      <TranscriptSection
        segments={segments}
        source={source}
        videoId={videoId}
        query={query}
        matches={matches}
        activeMatch={activeMatch}
        onQueryChange={search}
        onActiveMatchChange={setActiveMatch}
      />

      <CanonicalNerPanel report={report} />

      {report.video.description ? (
        <section>
          <details className="panel-details">
            <summary>Video description</summary>
            <p className="video-description">{report.video.description}</p>
          </details>
        </section>
      ) : null}
    </div>
  );
}

function TopicList({
  title,
  topics,
  duration,
  onChoose,
}: {
  title: string;
  topics: Topic[];
  duration: number | null;
  onChoose: (text: string) => void;
}) {
  return (
    <div>
      <h3>{title}</h3>
      <ul className="topic-list">
        {topics.map(({ text, matches }) => {
          const first = matches[0]?.startSeconds ?? null;
          return (
            <li key={text}>
              <button type="button" onClick={() => onChoose(text)}>
                <span className="topic-text">{text}</span>
                <span className="topic-count">
                  {matches.length}×{first === null ? "" : `, first at ${clockTime(first)}`}
                </span>
                {duration ? (
                  <span className="topic-marks" aria-hidden="true">
                    {matches.map((match, index) =>
                      match.startSeconds === null ? null : (
                        <span
                          key={index}
                          style={{
                            left: `${Math.min(100, (match.startSeconds / duration) * 100)}%`,
                          }}
                        />
                      ),
                    )}
                  </span>
                ) : null}
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function overview(report: VideoAnalysisReport) {
  const { segments, lexicalAnalysis } = report;
  const locate = (text: string): Topic => ({
    text,
    matches: findMatches(segments, { text, wholeWords: true }),
  });
  return {
    words: texts(lexicalAnalysis?.keywords).slice(0, MAX_WORDS).map(locate),
    phrases: texts(lexicalAnalysis?.phraseKeywords)
      .map(locate)
      .filter((topic) => topic.matches.length > 1)
      .slice(0, MAX_PHRASES),
    sentences: texts(lexicalAnalysis?.extractiveSummary).map((text) => ({
      text,
      seconds: findMatches(segments, { text, wholeWords: false })[0]?.startSeconds ?? null,
    })),
  };
}

function texts(value: unknown) {
  if (!Array.isArray(value)) return [];
  return value.flatMap((item: unknown) =>
    typeof item === "object" && item !== null && "text" in item && typeof item.text === "string"
      ? [item.text]
      : [],
  );
}
