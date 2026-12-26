import { describe, expect, test } from "bun:test";

import { parseTranscript } from "../../src/app/features/analyzer/browser-analysis";
import { captionProblem } from "../../src/app/features/analyzer/caption-problem";
import {
  findMatches,
  transcriptFile,
  transcriptFileName,
} from "../../src/app/features/analyzer/transcript-tools";
import type { BrowserAcquisitionAttempt } from "../../src/app/features/analyzer/youtube-browser-extractor";
import {
  parseYouTubeVideoUrl,
  videoLinkProblem,
} from "../../src/app/features/analyzer/youtube-url";

const SOURCE = { url: null, title: null, channel: null, language: "en", automatic: false };

describe("video links", () => {
  test.each([
    "jNQXAC9IVRw",
    "youtube.com/watch?v=jNQXAC9IVRw&list=PL1&t=4s",
    "https://m.youtube.com/watch?v=jNQXAC9IVRw",
    "https://youtu.be/jNQXAC9IVRw?si=share",
    " https://www.youtube.com/shorts/jNQXAC9IVRw ",
    "https://www.youtube.com/live/jNQXAC9IVRw?feature=share",
  ])("accepts %s", (link) => {
    expect(parseYouTubeVideoUrl(link)?.videoId).toBe("jNQXAC9IVRw");
    expect(videoLinkProblem(link)).toBeNull();
  });

  test.each([
    ["", "Paste the link"],
    ["cats", "not a video link"],
    ["https://youtu.be/short", "incomplete"],
    ["https://www.youtube.com/@blender/videos", "channel"],
    ["https://www.youtube.com/playlist?list=PL1", "playlist"],
    ["https://example.com/watch?v=jNQXAC9IVRw", "example.com"],
    ["https://www.youtube.com/", "does not lead to a video"],
  ])("explains %s", (link, reason) => {
    expect(parseYouTubeVideoUrl(link)).toBeNull();
    expect(videoLinkProblem(link)).toContain(reason);
  });
});

describe("transcript formats", () => {
  test("reads the lines copied from YouTube's transcript panel", () => {
    expect(parseTranscript("0:00\nWelcome back.\n1:04\n1 minute, 4 seconds\nToday\nbread")).toEqual(
      [
        { startSeconds: 0, endSeconds: 64, text: "Welcome back." },
        { startSeconds: 64, endSeconds: null, text: "Today bread" },
      ],
    );
  });

  test("lists each line of scrolling automatic captions once", () => {
    const vtt = [
      "WEBVTT\n",
      "00:00:00.000 --> 00:00:02.000\n \none<00:00:00.500><c> two</c>\n",
      "00:00:02.000 --> 00:00:02.010\none two\n \n",
      "00:00:02.010 --> 00:00:04.000\none two\nthree<00:00:03.000><c> four</c>\n",
      "00:00:04.000 --> 00:00:04.010\nthree four\n \n",
    ].join("\n");
    expect(parseTranscript(vtt).map(({ startSeconds, text }) => [startSeconds, text])).toEqual([
      [0, "one two"],
      [2.01, "three four"],
    ]);
  });

  test("saved files keep times and text", () => {
    const lines = [
      { startSeconds: 0, endSeconds: null, text: "a < b" },
      { startSeconds: 3725.5, endSeconds: 3727, text: "end" },
    ];
    const srt = transcriptFile("srt", lines, SOURCE);
    expect(srt).toContain("2\n01:02:05,500 --> 01:02:07,000\nend\n");
    expect(transcriptFile("txt", lines, SOURCE)).toBe("0:00  a < b\n1:02:05  end\n");
    const vtt = transcriptFile("vtt", lines, SOURCE);
    expect(parseTranscript(vtt).map((line) => line.text)).toEqual(["a < b", "end"]);
    expect(transcriptFileName("Me at the zoo!", "jNQXAC9IVRw", "vtt")).toBe(
      "me-at-the-zoo-jNQXAC9IVRw.vtt",
    );
    expect(transcriptFileName(null, null, "txt")).toBe("transcript.txt");
  });
});

describe("search", () => {
  const lines = ["Start the art", "class. Art, class (one)"].map((text, index) => ({
    startSeconds: index * 5,
    endSeconds: null,
    text,
  }));

  test("finds text across line breaks and treats symbols literally", () => {
    const [match, ...rest] = findMatches(lines, { text: "art class", wholeWords: false });
    expect(rest).toEqual([]);
    expect(match?.ranges).toEqual([
      { lineIndex: 0, start: 10, end: 13 },
      { lineIndex: 1, start: 0, end: 5 },
    ]);
    expect(findMatches(lines, { text: "(one)", wholeWords: false })).toHaveLength(1);
    expect(findMatches(lines, { text: "  ", wholeWords: false })).toEqual([]);
  });

  test("whole words skip longer words and allow punctuation between words", () => {
    expect(findMatches(lines, { text: "art", wholeWords: false })).toHaveLength(3);
    expect(findMatches(lines, { text: "art", wholeWords: true })).toHaveLength(2);
    expect(findMatches(lines, { text: "art class", wholeWords: true })).toHaveLength(2);
  });
});

describe("why captions could not be read", () => {
  const youtubeRefused: BrowserAcquisitionAttempt = {
    client: "ios",
    endpoint: "release",
    stage: "player",
    outcome: "blocked",
    detail: "Failed to fetch",
  };
  const helper = (outcome: BrowserAcquisitionAttempt["outcome"], detail: string) => [
    youtubeRefused,
    { client: "local", endpoint: "yt-dlp-bridge", stage: "captions", outcome, detail } as const,
  ];

  test.each([
    ["helper-offline", "blocked", "Failed to fetch"],
    ["private", "http-error", "HTTP 502: ERROR: [youtube] x: Private video. Sign in if"],
    ["age-restricted", "http-error", "HTTP 502: Sign in to confirm your age. This video may be"],
    ["robot-check", "http-error", "HTTP 502: HTTP Error 429: Too Many Requests"],
    ["unavailable", "http-error", "HTTP 502: ERROR: [youtube] x: This video is unavailable"],
    [
      "helper-incomplete",
      "http-error",
      "HTTP 503: required command `yt-dlp` was not found on PATH",
    ],
    ["no-captions", "http-error", "HTTP 502: yt-dlp completed without a usable manual or auto"],
    ["helper-failed", "http-error", "HTTP 502: something new"],
  ] as const)("%s", (kind, outcome, detail) => {
    expect(captionProblem(helper(outcome, detail)).kind).toBe(kind);
  });

  test("offline comes first", () => {
    expect(captionProblem([youtubeRefused], false).kind).toBe("browser-offline");
  });
});
