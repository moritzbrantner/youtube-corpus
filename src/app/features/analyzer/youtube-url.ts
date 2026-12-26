export interface ParsedYouTubeUrl {
  videoId: string;
  canonicalUrl: string;
  embedUrl: string;
  thumbnailUrl: string;
}

const VIDEO_ID = /^[A-Za-z0-9_-]{11}$/;
const YOUTUBE_HOST = /(^|\.)(youtube\.com|youtube-nocookie\.com|youtu\.be)$/;

/** Accepts a full link, a link without `https://`, or a bare video id. */
export function parseYouTubeVideoUrl(input: string): ParsedYouTubeUrl | null {
  const trimmed = input.trim();
  if (VIDEO_ID.test(trimmed)) return parsedVideo(trimmed);

  const url = webUrl(trimmed);
  if (!url) return null;

  const host = bareHost(url);
  let videoId: string | null = null;

  if (host === "youtu.be") {
    videoId = firstPathSegment(url.pathname);
  } else if (host === "youtube.com" || host.endsWith(".youtube.com")) {
    if (url.pathname === "/watch") {
      videoId = url.searchParams.get("v");
    } else {
      const [kind, id] = pathSegments(url.pathname);
      if (["embed", "live", "shorts"].includes(kind ?? "")) {
        videoId = id ?? null;
      }
    }
  } else if (host === "youtube-nocookie.com" || host.endsWith(".youtube-nocookie.com")) {
    const [kind, id] = pathSegments(url.pathname);
    if (kind === "embed") {
      videoId = id ?? null;
    }
  }

  return videoId && VIDEO_ID.test(videoId) ? parsedVideo(videoId) : null;
}

/** Why the text does not lead to one video, in words for the visitor; null when it does. */
export function videoLinkProblem(input: string): string | null {
  const trimmed = input.trim();
  if (!trimmed) return "Paste the link of a YouTube video first.";
  if (parseYouTubeVideoUrl(trimmed)) return null;

  const url = webUrl(trimmed);
  if (!url || !url.hostname.includes(".")) {
    return "This is not a video link. Open the video on YouTube and copy its address.";
  }
  const host = bareHost(url);
  if (!YOUTUBE_HOST.test(host)) {
    return `This link leads to ${host}. Only YouTube videos work here.`;
  }
  const kind = firstPathSegment(url.pathname);
  if (kind === "playlist") {
    return "This link leads to a playlist. Open one of its videos and copy that link.";
  }
  if (kind?.startsWith("@") || ["channel", "c", "user"].includes(kind ?? "")) {
    return "This link leads to a channel. Open one of its videos and copy that link.";
  }
  if (host === "youtu.be" || ["watch", "shorts", "live", "embed"].includes(kind ?? "")) {
    return "This link is incomplete: the video id must have 11 characters. Copy the link again.";
  }
  return "This YouTube link does not lead to a video. Open the video and copy its address.";
}

function parsedVideo(videoId: string): ParsedYouTubeUrl {
  return {
    videoId,
    canonicalUrl: `https://www.youtube.com/watch?v=${videoId}`,
    embedUrl: `https://www.youtube-nocookie.com/embed/${videoId}`,
    thumbnailUrl: `https://i.ytimg.com/vi/${videoId}/hqdefault.jpg`,
  };
}

function webUrl(input: string) {
  if (/\s/.test(input)) return null;
  const withScheme = /^[a-z][a-z0-9+.-]*:/i.test(input) ? input : `https://${input}`;
  if (!URL.canParse(withScheme)) return null;
  const url = new URL(withScheme);
  return url.protocol === "https:" || url.protocol === "http:" ? url : null;
}

function bareHost(url: URL) {
  return url.hostname.toLowerCase().replace(/^www\./, "");
}

function firstPathSegment(pathname: string) {
  return pathSegments(pathname)[0] ?? null;
}

function pathSegments(pathname: string) {
  return pathname.split("/").filter(Boolean);
}
