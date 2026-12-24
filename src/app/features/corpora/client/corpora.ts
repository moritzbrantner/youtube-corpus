import { apiFetch, jsonPost, type SearchResult, type SourceKind } from "../../../api";

export type Corpus = {
  id: string;
  slug: string;
  name: string;
  description: string | null;
  isDefault: boolean;
  videoCount: number;
  sourceCount: number;
  createdAt: string;
  updatedAt: string;
};

/** A user-defined label owned by one corpus; distinct from YouTube categories/tags. */
export type CorpusLabel = {
  id: string;
  name: string;
};

export type CorpusVideoSource = {
  id: string;
  sourceKind: "channel" | "playlist";
  name: string | null;
};

/** A YouTube channel recognized from corpus video metadata (its YouTube channel id). */
export type CorpusChannel = {
  channelId: string;
  name: string | null;
  channelUrl: string | null;
  videoCount: number;
  latestUploadDate: string | null;
  /** Tracked sources of this corpus that discovered the channel's videos; empty = untracked. */
  sources: CorpusVideoSource[];
};

export type CorpusChannelDirectory = {
  channels: CorpusChannel[];
  /** Corpus videos whose metadata names no channel yet. */
  videosWithoutChannel: number;
};

export type CorpusVideo = {
  id: string;
  youtubeId: string | null;
  sourceUrl: string;
  title: string | null;
  channel: string | null;
  /** YouTube channel id; null while the channel metadata is unknown. */
  channelId: string | null;
  channelUrl: string | null;
  thumbnailUrl: string | null;
  durationSeconds: number | null;
  uploadDate: string | null;
  transcriptStreams: number;
  transcriptSegments: number;
  transcriptSourceKinds: string[];
  /** Local media file recorded for the video; null when no media was downloaded. */
  localVideoPath: string | null;
  /** Transcript streams parsed from a downloaded caption or transcript file. */
  transcriptFiles: number;
  processingRevision: number | null;
  lastRetrievedAt: string | null;
  updatedAt: string;
  /** User labels assigned directly to the video. */
  labels: CorpusLabel[];
  /** Tracked sources of this corpus that discovered the video. */
  sources: CorpusVideoSource[];
  addedDirectly: boolean;
  youtubeCategories: string[];
  youtubeTags: string[];
};

export type CreateCorpusInput = {
  name: string;
  slug?: string | null;
  description?: string | null;
};

export function listCorpora() {
  return apiFetch<Corpus[]>("/api/corpora");
}

export function createCorpus(input: CreateCorpusInput) {
  return jsonPost<Corpus>("/api/corpora", input);
}

export type CorpusVideoFilter = {
  labelId?: string | null;
  sourceId?: string | null;
  channelId?: string | null;
};

export function listCorpusVideos(corpusId: string, limit = 100, filter: CorpusVideoFilter = {}) {
  const query = new URLSearchParams({ limit: String(limit) });
  for (const key of ["labelId", "sourceId", "channelId"] as const) {
    const value = filter[key];
    if (value) {
      query.set(key, value);
    }
  }
  return apiFetch<CorpusVideo[]>(`/api/corpora/${corpusId}/videos?${query}`);
}

/** One retained transcript stream of a video with all its timed segments. */
export type TranscriptStreamEvidence = {
  streamId: string;
  sourceKind: SourceKind;
  language: string | null;
  status: string;
  isPreferred: boolean;
  processor: string;
  processorVersion: string;
  retrievedAt: string;
  processingRevision: number;
  segments: {
    segmentId: string;
    segmentIndex: number;
    startSeconds: number | null;
    endSeconds: number | null;
    text: string;
  }[];
};

/** A video's own page: catalog metadata plus separate speech and on-screen text evidence. */
export type VideoInspection = {
  video: CorpusVideo;
  description: string | null;
  transcriptStreams: TranscriptStreamEvidence[];
  ocrStatus: "unprocessed" | "attempted_without_tracks" | "indexed";
  /** OCR tracks in time order with producer/run/observation provenance. */
  visualText: SearchResult[];
};

export function getVideoInspection(corpusId: string, videoId: string) {
  return apiFetch<VideoInspection>(`/api/corpora/${corpusId}/videos/${videoId}`);
}

export function listCorpusChannels(corpusId: string) {
  return apiFetch<CorpusChannelDirectory>(`/api/corpora/${corpusId}/channels`);
}

export function listCorpusLabels(corpusId: string) {
  return apiFetch<CorpusLabel[]>(`/api/corpora/${corpusId}/labels`);
}

export function createCorpusLabel(corpusId: string, input: { name: string }) {
  return jsonPost<CorpusLabel>(`/api/corpora/${corpusId}/labels`, input);
}

export function renameCorpusLabel(corpusId: string, labelId: string, name: string) {
  return apiFetch<CorpusLabel>(`/api/corpora/${corpusId}/labels/${labelId}`, {
    method: "PATCH",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name }),
  });
}

export function deleteCorpusLabel(corpusId: string, labelId: string) {
  return apiFetch<void>(`/api/corpora/${corpusId}/labels/${labelId}`, {
    method: "DELETE",
  });
}

function labelAssignment(
  corpusId: string,
  target: "sources" | "videos",
  targetId: string,
  labelId: string,
  method: "PUT" | "DELETE",
) {
  return apiFetch<void>(`/api/corpora/${corpusId}/${target}/${targetId}/labels/${labelId}`, {
    method,
  });
}

export function assignSourceLabel(corpusId: string, sourceId: string, labelId: string) {
  return labelAssignment(corpusId, "sources", sourceId, labelId, "PUT");
}

export function removeSourceLabel(corpusId: string, sourceId: string, labelId: string) {
  return labelAssignment(corpusId, "sources", sourceId, labelId, "DELETE");
}

export function assignVideoLabel(corpusId: string, videoId: string, labelId: string) {
  return labelAssignment(corpusId, "videos", videoId, labelId, "PUT");
}

export function removeVideoLabel(corpusId: string, videoId: string, labelId: string) {
  return labelAssignment(corpusId, "videos", videoId, labelId, "DELETE");
}
