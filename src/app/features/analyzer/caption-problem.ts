import type { BrowserAcquisitionAttempt } from "./youtube-browser-extractor";

export type CaptionProblem = {
  kind:
    | "private"
    | "members-only"
    | "age-restricted"
    | "not-started"
    | "robot-check"
    | "unavailable"
    | "helper-incomplete"
    | "no-captions"
    | "helper-offline"
    | "helper-failed"
    | "browser-offline";
  title: string;
  advice: string;
};

const HELPER = "yt-dlp-bridge";

/** What YouTube or yt-dlp said about the video, most specific first. */
const VIDEO_PROBLEMS: Array<{ pattern: RegExp; problem: CaptionProblem }> = [
  {
    pattern: /private video|video is private/i,
    problem: {
      kind: "private",
      title: "This video is private",
      advice: "Only accounts its owner invited can open it. Try a public or unlisted video.",
    },
  },
  {
    pattern: /members[- ]only|join this channel/i,
    problem: {
      kind: "members-only",
      title: "This video is for channel members only",
      advice: "Its captions are not public. If you can open it, copy the transcript from YouTube.",
    },
  },
  {
    pattern: /confirm your age|age[- ]restricted|inappropriate for some users/i,
    problem: {
      kind: "age-restricted",
      title: "This video is age-restricted",
      advice:
        "YouTube shows its captions only to signed-in adults. If you can open it, copy the transcript from YouTube.",
    },
  },
  {
    pattern: /live event will begin|premieres? in|premiere will begin/i,
    problem: {
      kind: "not-started",
      title: "This video has not started yet",
      advice: "Captions exist only after the stream or premiere. Come back when it is over.",
    },
  },
  {
    pattern: /not a bot|http error 429|too many requests/i,
    problem: {
      kind: "robot-check",
      title: "YouTube is refusing your computer for now",
      advice:
        "It takes the helper for a robot, usually after many requests. Wait a while and try again, or copy the transcript from YouTube.",
    },
  },
  {
    pattern:
      /video (?:is )?(?:unavailable|not available)|(?:video|content) (?:isn't|is not) available|has been removed|account .*terminated|does not exist/i,
    problem: {
      kind: "unavailable",
      title: "YouTube has no such video",
      advice:
        "It was deleted, is blocked in your country, or the link is wrong. Open the link on YouTube to check.",
    },
  },
];

/** Turns the failed attempts into one sentence about what happened and one about what to do. */
export function captionProblem(
  attempts: BrowserAcquisitionAttempt[],
  online = true,
): CaptionProblem {
  if (!online) {
    return {
      kind: "browser-offline",
      title: "You are offline",
      advice: "Connect to the internet and try again. The example works without a connection.",
    };
  }

  const said = attempts.map((attempt) => attempt.detail).join("\n");
  const known = VIDEO_PROBLEMS.find(({ pattern }) => pattern.test(said));
  if (known) return known.problem;

  const helper = attempts.find((attempt) => attempt.endpoint === HELPER);
  if (/not found on PATH/i.test(helper?.detail ?? "")) {
    return {
      kind: "helper-incomplete",
      title: "The helper cannot find yt-dlp",
      advice: "Install yt-dlp (step 1 of the three steps), restart the helper and try again.",
    };
  }
  if (
    attempts.some((attempt) => attempt.outcome === "no-captions") ||
    /without a usable|none were usable|captions unavailable: .*(?:no caption|no subtitle)/i.test(
      helper?.detail ?? "",
    )
  ) {
    return {
      kind: "no-captions",
      title: "This video has no captions",
      advice: "Neither its owner nor YouTube wrote any, so there is no text to read. Try another.",
    };
  }
  if (!helper || helper.outcome === "blocked") {
    return {
      kind: "helper-offline",
      title: "The helper is not running",
      advice:
        "YouTube refused this page, as it does for nearly every web page, and no helper answered on your computer. Start it in three steps, or copy the transcript from YouTube.",
    };
  }
  return {
    kind: "helper-failed",
    title: "The helper could not read this video",
    advice:
      "Try again in a minute. If it keeps failing, update yt-dlp, or copy the transcript from YouTube.",
  };
}

export function attemptLines(attempts: BrowserAcquisitionAttempt[]) {
  return attempts.map(
    ({ endpoint, client, stage, detail }) => `${endpoint}/${client}/${stage}: ${detail}`,
  );
}
