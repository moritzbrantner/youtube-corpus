import { apiFetch, type IngestReport, jsonPost } from "../../../api";

export type ReprocessStage = "metadata" | "captions" | "asr" | "segments" | "embeddings" | "all";

export type ReprocessReport = {
  videoId: string;
  stage: ReprocessStage;
  ingest: IngestReport | null;
  segmentsResegmented: number;
  segmentsReembedded: number;
  metadataProcessingRevision: number;
  streamProcessingRevision: number | null;
};

export type ReprocessVideoInput = {
  stage: ReprocessStage;
  captionLanguages?: string[];
  transcriberCommand?: string | null;
  transcriberArgs?: string[];
  transcriberTimeoutSeconds?: number | null;
};

export function reprocessCorpusVideo(
  corpusId: string,
  videoId: string,
  input: ReprocessVideoInput,
) {
  return jsonPost<ReprocessReport>(`/api/corpora/${corpusId}/videos/${videoId}/reprocess`, input);
}

/** A detector this corpus can request (Atlas 2.3); unavailable ones explain why. */
export type DetectorInfo = {
  id: string;
  label: string;
  producer: string;
  available: boolean;
  note: string | null;
  takesLanguages: boolean;
};

export type DetectorSetting = {
  detector: string;
  enabled: boolean;
  targetLanguages: string[];
};

export type CorpusDetectorProfiles = {
  detectors: DetectorInfo[];
  corpus: DetectorSetting[];
  sources: {
    sourceId: string;
    name: string | null;
    sourceUrl: string;
    settings: DetectorSetting[];
  }[];
};

export type PlanContributor = {
  kind: "corpus" | "source";
  id: string;
  name: string | null;
  explicit: boolean;
};

export type VideoDetectorPlan = {
  corpusId: string;
  videoId: string;
  addedDirectly: boolean;
  sources: PlanContributor[];
  detectors: {
    detector: string;
    label: string;
    available: boolean;
    note: string | null;
    inherited: boolean;
    videoOverride: boolean | null;
    enabled: boolean;
    contributors: PlanContributor[];
    targetLanguages: string[];
  }[];
  videoOverrides: DetectorSetting[];
};

export type PlanRunReport = {
  videoId: string;
  stages: {
    detector: string;
    outcome: "reused" | "completed" | "skipped" | "failed" | "unavailable";
    message: string | null;
  }[];
};

export function getDetectorProfiles(corpusId: string) {
  return apiFetch<CorpusDetectorProfiles>(`/api/corpora/${corpusId}/detector-profiles`);
}

function putSettings(path: string, settings: DetectorSetting[]) {
  return apiFetch<void>(path, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ settings }),
  });
}

export function setCorpusDetectors(corpusId: string, settings: DetectorSetting[]) {
  return putSettings(`/api/corpora/${corpusId}/detector-profiles/corpus`, settings);
}

export function setSourceDetectors(
  corpusId: string,
  sourceId: string,
  settings: DetectorSetting[],
) {
  return putSettings(`/api/corpora/${corpusId}/detector-profiles/sources/${sourceId}`, settings);
}

export function setVideoDetectorOverrides(
  corpusId: string,
  videoId: string,
  settings: DetectorSetting[],
) {
  return putSettings(`/api/corpora/${corpusId}/videos/${videoId}/detector-overrides`, settings);
}

export function getVideoDetectorPlan(corpusId: string, videoId: string) {
  return apiFetch<VideoDetectorPlan>(`/api/corpora/${corpusId}/videos/${videoId}/detector-plan`);
}

export function runVideoDetectorPlan(
  corpusId: string,
  videoId: string,
  refresh: boolean,
  detectors?: string[],
) {
  return apiFetch<PlanRunReport>(`/api/corpora/${corpusId}/videos/${videoId}/detector-plan/run`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ refresh, detectors }),
  });
}

export type VideoProcessingStatus = {
  videoId: string;
  stages: {
    detector: string;
    label: string;
    targetLanguage: string | null;
    sourceLanguages: string[];
    state:
      | "disabled"
      | "awaiting_review"
      | "missing"
      | "missing_source"
      | "running"
      | "completed"
      | "skipped"
      | "failed"
      | "unavailable"
      | "interrupted";
    outputCount: number;
    message: string | null;
    startedAt: string | null;
    finishedAt: string | null;
  }[];
};

export function getVideoProcessingStatus(corpusId: string, videoId: string) {
  return apiFetch<VideoProcessingStatus>(
    `/api/corpora/${corpusId}/videos/${videoId}/processing-status`,
  );
}

export type StageState = VideoProcessingStatus["stages"][number]["state"];

/** States a recorded attempt can be in; `interrupted` is a running row without a live owner. */
export const attemptStates = [
  "running",
  "interrupted",
  "completed",
  "skipped",
  "failed",
  "unavailable",
] as const;

export type AttemptState = (typeof attemptStates)[number];

export type DetectorAttempt = {
  id: string;
  videoId: string;
  videoTitle: string | null;
  videoSourceUrl: string;
  detector: string;
  label: string;
  state: AttemptState;
  message: string | null;
  startedAt: string;
  finishedAt: string | null;
  /** Newest attempt of its video stage; older attempts are superseded. */
  latest: boolean;
};

export type DetectorAttemptDetail = DetectorAttempt & {
  identity: unknown;
  history: DetectorAttempt[];
};

export type DetectorAttemptFilter = {
  videoId?: string;
  detector?: string;
  state?: string;
  latest?: boolean;
  limit?: number;
};

export function listDetectorAttempts(corpusId: string, filter: DetectorAttemptFilter = {}) {
  const params = new URLSearchParams();
  if (filter.videoId) params.set("videoId", filter.videoId);
  if (filter.detector) params.set("detector", filter.detector);
  if (filter.state) params.set("state", filter.state);
  if (filter.latest) params.set("latest", "true");
  if (filter.limit) params.set("limit", String(filter.limit));
  const query = params.toString();
  return apiFetch<DetectorAttempt[]>(
    `/api/corpora/${corpusId}/detector-attempts${query ? `?${query}` : ""}`,
  );
}

export function getDetectorAttempt(corpusId: string, attemptId: string) {
  return apiFetch<DetectorAttemptDetail>(
    `/api/corpora/${corpusId}/detector-attempts/${encodeURIComponent(attemptId)}`,
  );
}
