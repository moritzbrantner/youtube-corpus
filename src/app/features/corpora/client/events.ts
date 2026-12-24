import { apiFetch, jsonPost } from "../../../api";
import type { IdentitySummary } from "./identities";

/** Historical events and their separate source-backed claims (#106, Atlas 7.2-7.3). */
export type EventDate = {
  /** Historical year: negative is BC; there is no year 0. */
  startYear: number;
  startMonth?: number | null;
  startDay?: number | null;
  endYear?: number | null;
  endMonth?: number | null;
  endDay?: number | null;
  approximate: boolean;
};

export type ClaimPredicate = "date" | "participant" | "place";

export type EventSummary = {
  id: string;
  label: string;
  claimCount: number;
  videoCount: number;
  dateReadings: number;
  disputed: boolean;
  earliestYear: number | null;
  latestYear: number | null;
  preferredDate: EventDate | null;
  corpora: { id: string; name: string }[];
};

export type EventClaim = {
  id: string;
  videoId: string;
  videoTitle: string | null;
  modality: "spoken" | "visible";
  evidenceId: string;
  evidenceText: string | null;
  startSeconds: number | null;
  endSeconds: number | null;
  predicate: ClaimPredicate;
  date: EventDate | null;
  identityId: string | null;
  identity: IdentitySummary | null;
  polarity: "affirms" | "denies";
  certainty: "stated" | "hedged" | "inferred";
  qualification: string;
  reviewStatus: "unverified" | "confirmed" | "rejected";
  preferred: boolean;
  sourceUrl: string;
  /** The video's publication date; never the claimed historical date. */
  publicationDate: string | null;
  /** Set for an automatically suggested claim (#107); null when a researcher recorded it. */
  extraction: ClaimExtraction | null;
};

export type ClaimExtraction = {
  runId: string;
  producer: string;
  producerVersion: string;
  /** The matched expression exactly as it appears in the evidence text. */
  sourceText: string;
  sourceByteStart: number;
  sourceByteEnd: number;
  confidence: number;
  extractedAt: string | null;
};

/** Historical (claimed) dates by event, separate from publication dates (#107). */
export type HistoricalTimeline = {
  events: { event: EventSummary; claims: EventClaim[] }[];
  truncated: boolean;
};

export function getHistoricalTimeline(filter: {
  corpusId?: string | null;
  identityId?: string;
  eventId?: string;
}) {
  const params = new URLSearchParams();
  if (filter.corpusId) params.set("corpusId", filter.corpusId);
  if (filter.identityId) params.set("identityId", filter.identityId);
  if (filter.eventId) params.set("eventId", filter.eventId);
  return apiFetch<HistoricalTimeline>(`/api/events/timeline?${params}`);
}

export type EventClaimExtractionReport = {
  producer: string;
  producerVersion: string;
  videosProcessed: number;
  videosWithoutText: number;
  segmentsAnalyzed: number;
  visualTextTracksAnalyzed: number;
  claimsSuggested: number;
  claimsKept: number;
  reviewedSkipped: number;
  staleRemoved: number;
  lowConfidenceDropped: number;
};

export function extractEventClaims(corpusId: string) {
  return apiFetch<EventClaimExtractionReport>(`/api/corpora/${corpusId}/events/extract`, {
    method: "POST",
  });
}

export type EventProfile = {
  requestedId: string;
  event: EventSummary;
  claims: EventClaim[];
  claimsOutsideScope: number;
};

export type ClaimInput = {
  videoId: string;
  modality: "spoken" | "visible";
  evidenceId: string;
  predicate: ClaimPredicate;
  date?: EventDate | null;
  identityId?: string | null;
  polarity?: "affirms" | "denies";
  certainty?: "stated" | "hedged" | "inferred";
  qualification?: string;
};

export type EventCorrection = {
  action: "review" | "prefer" | "unprefer" | "rename" | "merge" | "split";
  claimIds?: string[];
  reviewStatus?: EventClaim["reviewStatus"];
  otherEventId?: string;
  label?: string;
};

export function listEvents(filter: { corpusId?: string | null; q?: string }) {
  const params = new URLSearchParams();
  if (filter.corpusId) params.set("corpusId", filter.corpusId);
  if (filter.q) params.set("q", filter.q);
  return apiFetch<EventSummary[]>(`/api/events?${params}`);
}

export function getEventProfile(eventId: string, corpusId?: string | null) {
  const params = new URLSearchParams();
  if (corpusId) params.set("corpusId", corpusId);
  return apiFetch<EventProfile>(`/api/events/${eventId}?${params}`);
}

export function createEvent(label: string, claim: ClaimInput) {
  return jsonPost<{ id: string }>("/api/events", { label, claim });
}

export function addEventClaim(eventId: string, claim: ClaimInput) {
  return jsonPost<{ id: string }>(`/api/events/${eventId}/claims`, claim);
}

export function correctEvent(eventId: string, correction: EventCorrection) {
  return jsonPost<{ eventId: string; createdEventId: string | null }>(
    `/api/events/${eventId}/corrections`,
    correction,
  );
}
