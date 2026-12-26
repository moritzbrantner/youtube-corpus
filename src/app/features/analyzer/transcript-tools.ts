// Searching, locating and saving the lines of a transcript.

export interface TranscriptLine {
  startSeconds: number | null;
  endSeconds: number | null;
  text: string;
}

/** One hit; a phrase that runs over a line break has a range in each line it touches. */
export interface TranscriptMatch {
  lineIndex: number;
  startSeconds: number | null;
  ranges: Array<{ lineIndex: number; start: number; end: number }>;
}

export interface TranscriptQuery {
  text: string;
  /** Find the words only as whole words; typed searches also match inside longer words. */
  wholeWords: boolean;
}

export type TranscriptFormat = "txt" | "srt" | "vtt" | "json";

export interface TranscriptSource {
  url: string | null;
  title: string | null;
  channel: string | null;
  language: string | null;
  automatic: boolean | null;
}

export function findMatches(lines: TranscriptLine[], query: TranscriptQuery): TranscriptMatch[] {
  const pattern = queryPattern(query);
  if (!pattern) return [];

  const starts: number[] = [];
  let joined = "";
  for (const line of lines) {
    if (joined) joined += " ";
    starts.push(joined.length);
    joined += line.text;
  }

  const matches: TranscriptMatch[] = [];
  let lineIndex = 0;
  for (const found of joined.matchAll(pattern)) {
    const start = found.index;
    const end = start + found[0].length;
    while (lineIndex + 1 < lines.length && starts[lineIndex + 1]! <= start) lineIndex += 1;

    const ranges: TranscriptMatch["ranges"] = [];
    for (let index = lineIndex; index < lines.length && starts[index]! < end; index += 1) {
      const lineStart = starts[index]!;
      const from = Math.max(0, start - lineStart);
      const to = Math.min(lines[index]!.text.length, end - lineStart);
      if (to > from) ranges.push({ lineIndex: index, start: from, end: to });
    }
    if (ranges.length) {
      matches.push({ lineIndex, startSeconds: lines[lineIndex]!.startSeconds, ranges });
    }
  }
  return matches;
}

function queryPattern({ text, wholeWords }: TranscriptQuery) {
  if (wholeWords) {
    const words = text.match(/[\p{L}\p{N}]+(?:['’][\p{L}\p{N}]+)*/gu) ?? [];
    if (!words.length) return null;
    return new RegExp(
      `(?<![\\p{L}\\p{N}])${words.join("[^\\p{L}\\p{N}]+")}(?![\\p{L}\\p{N}])`,
      "giu",
    );
  }
  const parts = text.trim().split(/\s+/).filter(Boolean);
  if (!parts.length) return null;
  return new RegExp(parts.map(escapePattern).join("\\s+"), "giu");
}

function escapePattern(value: string) {
  return value.replace(/[\\^$.*+?()[\]{}|/]/g, "\\$&");
}

/** Every line has a start, so files with times can be written. */
export function isTimed(lines: TranscriptLine[]) {
  return lines.length > 0 && lines.every((line) => line.startSeconds !== null);
}

export function transcriptFile(
  format: TranscriptFormat,
  lines: TranscriptLine[],
  source: TranscriptSource,
) {
  switch (format) {
    case "txt":
      return `${lines
        .map((line) =>
          line.startSeconds === null ? line.text : `${clockTime(line.startSeconds)}  ${line.text}`,
        )
        .join("\n")}\n`;
    case "srt":
      return `${lines
        .map((line, index) => `${index + 1}\n${cueTimes(lines, index, ",")}\n${line.text}\n`)
        .join("\n")}`;
    case "vtt":
      return `WEBVTT\n\n${lines
        .map((line, index) => `${cueTimes(lines, index, ".")}\n${escapeCue(line.text)}\n`)
        .join("\n")}`;
    case "json":
      return `${JSON.stringify(
        {
          video: { url: source.url, title: source.title, channel: source.channel },
          captions: { language: source.language, automatic: source.automatic },
          lines: lines.map(({ startSeconds, endSeconds, text }) => ({
            startSeconds,
            endSeconds,
            text,
          })),
        },
        null,
        2,
      )}\n`;
  }
}

/** `Me at the zoo` + `jNQXAC9IVRw` + `srt` → `me-at-the-zoo-jNQXAC9IVRw.srt` */
export function transcriptFileName(
  title: string | null,
  videoId: string | null,
  format: TranscriptFormat,
) {
  const slug = (title ?? "")
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, "-")
    .slice(0, 60)
    .replace(/^-+|-+$/g, "");
  return `${[slug, videoId].filter(Boolean).join("-") || "transcript"}.${format}`;
}

/** `65` → `1:05`, `3725` → `1:02:05` */
export function clockTime(seconds: number) {
  const total = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const rest = String(total % 60).padStart(2, "0");
  return hours > 0 ? `${hours}:${String(minutes).padStart(2, "0")}:${rest}` : `${minutes}:${rest}`;
}

function cueTimes(lines: TranscriptLine[], index: number, separator: "," | ".") {
  const { startSeconds, endSeconds } = lines[index]!;
  const start = startSeconds ?? 0;
  const next = lines[index + 1]?.startSeconds ?? null;
  const end = endSeconds ?? (next !== null && next > start ? next : start + 2);
  return `${cueTime(start, separator)} --> ${cueTime(end, separator)}`;
}

function cueTime(seconds: number, separator: "," | ".") {
  const total = Math.round(seconds * 1000);
  const part = (value: number, size = 2) => String(value).padStart(size, "0");
  return `${part(Math.floor(total / 3_600_000))}:${part(Math.floor(total / 60_000) % 60)}:${part(
    Math.floor(total / 1000) % 60,
  )}${separator}${part(total % 1000, 3)}`;
}

function escapeCue(text: string) {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}
