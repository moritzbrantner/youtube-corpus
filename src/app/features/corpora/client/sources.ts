import { apiFetch, type IngestReport, jsonPost } from "../../../api";
import type { CorpusLabel } from "./corpora";

export type CorpusSource = {
  id: string;
  sourceKind: "channel" | "playlist";
  sourceUrl: string;
  name: string | null;
  enabled: boolean;
  lastCheckedAt: string | null;
  lastIngestedAt: string | null;
  lastCheckStatus: string | null;
  lastCheckMessage: string | null;
  /** Automatic check interval while the source is enabled (Atlas 1.18). */
  checkIntervalSeconds: number;
  /** When the running server checks this source next; overdue while in the past. */
  nextCheckAt: string | null;
  /** A check of this source is running. */
  checkInProgress: boolean;
  itemsSeen: number;
  itemsIndexed: number;
  itemsFailed: number;
  processingPolicy: ProcessingPolicy;
  itemsAwaitingReview: number;
  /** User labels assigned to this tracked source. */
  labels: CorpusLabel[];
  /** Background work of this source: newly published uploads vs history (Atlas 1.16). */
  queue: SourceQueueActivity;
  /** Most recent initial-history backfill (Atlas 1.10, 1.14). */
  backfill: BackfillProgress | null;
};

export type SourceQueueActivity = {
  newQueued: number;
  newRunning: number;
  historyQueued: number;
  historyRunning: number;
};

/** Which already-published videos to process when a source is added (Atlas 1.10, 1.12). */
export type HistoryScopeKind = "none" | "recent" | "limited" | "full";

export type HistoryScopeInput = {
  scope: HistoryScopeKind;
  recentDays?: number | null;
  limitCount?: number | null;
};

export type BackfillState =
  | "discovering"
  | "running"
  | "paused"
  | "canceled"
  | "awaiting_review"
  | "completed"
  | "partial"
  | "failed";

export type BackfillProgress = {
  id: string;
  subscriptionId: string;
  corpusId: string | null;
  scope: HistoryScopeKind;
  recentDays: number | null;
  limitCount: number | null;
  state: BackfillState;
  /** Videos listed by the source; null until the listing finished. */
  discoveredCount: number | null;
  reportedCount: number | null;
  discoveryMessage: string | null;
  selected: number;
  notSelected: { reason: string; count: number }[];
  queued: number;
  running: number;
  indexed: number;
  skipped: number;
  failed: number;
  awaitingReview: number;
  filtered: number;
  canceled: number;
  createdAt: string;
  discoveredAt: string | null;
  finishedAt: string | null;
};

export type BackfillEntry = {
  position: number;
  sourceUrl: string;
  youtubeId: string | null;
  title: string | null;
  uploadDate: string | null;
  selected: boolean;
  reason: string | null;
  status: string | null;
};

export type BackfillAction = "pause" | "resume" | "cancel";

export function controlBackfill(
  corpusId: string,
  sourceId: string,
  backfillId: string,
  action: BackfillAction,
) {
  return jsonPost<BackfillProgress>(
    `/api/corpora/${corpusId}/sources/${sourceId}/backfills/${backfillId}/${action}`,
    {},
  );
}

export function listBackfillEntries(corpusId: string, sourceId: string, backfillId: string) {
  return apiFetch<BackfillEntry[]>(
    `/api/corpora/${corpusId}/sources/${sourceId}/backfills/${backfillId}/entries`,
  );
}

export type AddCorpusSourceInput = {
  sourceKind: "channel" | "playlist";
  sourceUrl: string;
  name?: string | null;
  monitor: boolean;
  ingestNow: boolean;
  captionLanguages?: string[];
  autoCaptionsEnabled?: boolean;
  asrEnabled?: boolean;
  transcriberCommand?: string | null;
  transcriberArgs?: string[];
  transcriberTimeoutSeconds?: number | null;
  maxItems?: number | null;
  processingPolicy?: ProcessingPolicy;
  /** Initial history of a monitored source; the server applies full history when omitted. */
  history?: HistoryScopeInput;
  /** Automatic check interval of a monitored source; the server default when omitted. */
  checkIntervalSeconds?: number | null;
};

/** Whether newly discovered videos are analyzed automatically or held for review (Atlas 1.6). */
export type ProcessingPolicy = "automatic" | "review_first";

export type PendingItem = {
  sourceUrl: string;
  youtubeId: string | null;
  title: string | null;
  channel: string | null;
  durationSeconds: number | null;
  uploadDate: string | null;
  firstSeenAt: string;
};

export function setSourcePolicy(corpusId: string, sourceId: string, policy: ProcessingPolicy) {
  return apiFetch<void>(`/api/corpora/${corpusId}/sources/${sourceId}/policy`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ policy }),
  });
}

export function listSourcePending(corpusId: string, sourceId: string) {
  return apiFetch<PendingItem[]>(`/api/corpora/${corpusId}/sources/${sourceId}/pending`);
}

export function approveSourcePending(corpusId: string, sourceId: string, sourceUrls: string[]) {
  return apiFetch<IngestReport>(`/api/corpora/${corpusId}/sources/${sourceId}/pending/approve`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ sourceUrls }),
  });
}

export type SubscriptionCheckItem = {
  subscription: {
    id: string;
    sourceKind: "channel" | "playlist";
    sourceUrl: string;
    name: string | null;
  };
  status: string;
  videosDiscovered: number;
  newVideos: number;
  videosIndexed: number;
  segmentsIndexed: number;
  awaitingReview?: number;
  /** Newly queued for background processing by this check. */
  queued?: number;
  ingest: IngestReport | null;
  message: string | null;
};

export type SubscriptionCheckReport = {
  checkedAt: string;
  subscriptionsChecked: number;
  videosDiscovered: number;
  newVideos: number;
  videosIndexed: number;
  segmentsIndexed: number;
  items: SubscriptionCheckItem[];
};

export type AddCorpusSourceReport = {
  source: CorpusSource | null;
  ingest: IngestReport | null;
  check: SubscriptionCheckReport | null;
  backfill: BackfillProgress | null;
};

export function listCorpusSources(corpusId: string) {
  return apiFetch<CorpusSource[]>(`/api/corpora/${corpusId}/sources`);
}

export function addCorpusSource(corpusId: string, input: AddCorpusSourceInput) {
  return jsonPost<AddCorpusSourceReport>(`/api/corpora/${corpusId}/sources`, input);
}

export function checkCorpusSource(corpusId: string, sourceId: string) {
  return jsonPost<SubscriptionCheckReport>(
    `/api/corpora/${corpusId}/sources/${sourceId}/check`,
    {},
  );
}

export function setCorpusSourceInterval(
  corpusId: string,
  sourceId: string,
  intervalSeconds: number,
) {
  return jsonPost<void>(`/api/corpora/${corpusId}/sources/${sourceId}/interval`, {
    intervalSeconds,
  });
}

export function setCorpusSourceEnabled(corpusId: string, sourceId: string, enabled: boolean) {
  return jsonPost<void>(`/api/corpora/${corpusId}/sources/${sourceId}/enabled`, { enabled });
}
