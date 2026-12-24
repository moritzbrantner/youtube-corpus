import { apiFetch } from "../../../api";

export type FaceEvidence = {
  trackId: string;
  videoId: string;
  title: string | null;
  sourceUrl: string;
  startSeconds: number;
  endSeconds: number;
  observations: number;
  detectionScore: number | null;
  processor: string;
  processorVersion: string;
  model: string;
  modelVersion: string;
  inputHash: string;
  producerConfig: unknown;
  similarity: number | null;
  assignmentSource: string | null;
  matchingAlgorithm: string | null;
  matchingVersion: string | null;
  matchingConfiguration: unknown;
  protected: boolean;
  reason: string | null;
};

export type FacePersonGroup = {
  personId: string;
  label: string;
  identitySource: string | null;
  tracks: FaceEvidence[];
};

export type FaceMatchReview = {
  configuration: unknown;
  groups: FacePersonGroup[];
  unresolved: FaceEvidence[];
};

export type FaceCorrection = {
  action: "unlink" | "split" | "link" | "confirm";
  trackIds: string[];
  personId?: string;
};

export function getFaceMatches(corpusId: string) {
  return apiFetch<FaceMatchReview>(`/api/corpora/${corpusId}/face-matches`);
}

export function runFaceMatches(corpusId: string) {
  return apiFetch<FaceMatchReview>(`/api/corpora/${corpusId}/face-matches/run`, { method: "POST" });
}

export function correctFaceMatches(corpusId: string, correction: FaceCorrection) {
  return apiFetch<FaceMatchReview>(`/api/corpora/${corpusId}/face-matches/corrections`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(correction),
  });
}

export type VoiceEvidence = {
  trackId: string;
  videoId: string;
  title: string | null;
  sourceUrl: string;
  startSeconds: number;
  endSeconds: number;
  observations: number;
  speechSeconds: number;
  processor: string;
  processorVersion: string;
  model: string;
  modelVersion: string;
  inputHash: string;
  producerConfig: unknown;
  similarity: number | null;
  /** `suggested` until a researcher confirms or places the track. */
  status: "suggested" | "confirmed" | null;
  assignmentSource: string | null;
  matchingConfiguration: unknown;
  protected: boolean;
  reason: string | null;
  note: string | null;
};

export type VoicePersonGroup = {
  personId: string;
  label: string;
  identitySource: string | null;
  tracks: VoiceEvidence[];
};

export type FaceVoiceLink = {
  facePersonId: string;
  faceLabel: string;
  voicePersonId: string;
  voiceLabel: string;
  status: "unverified";
  sharedVideos: number;
  voiceSeconds: number;
  overlapSeconds: number;
  coverage: number;
  margin: number;
  videos: {
    videoId: string;
    title: string | null;
    sourceUrl: string;
    overlapSeconds: number;
    voiceSeconds: number;
  }[];
};

export type VoiceMatchReview = {
  configuration: unknown;
  groups: VoicePersonGroup[];
  unresolved: VoiceEvidence[];
  faceLinks: FaceVoiceLink[];
};

export type VoiceCorrection = FaceCorrection;

export type FaceLinkReview = {
  action: "confirm" | "reject";
  facePersonId: string;
  voicePersonId: string;
};

export function getVoiceMatches(corpusId: string) {
  return apiFetch<VoiceMatchReview>(`/api/corpora/${corpusId}/voice-matches`);
}

export function runVoiceMatches(corpusId: string) {
  return apiFetch<VoiceMatchReview>(`/api/corpora/${corpusId}/voice-matches/run`, {
    method: "POST",
  });
}

function postVoiceMatches(corpusId: string, path: string, body: unknown) {
  return apiFetch<VoiceMatchReview>(`/api/corpora/${corpusId}/voice-matches/${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
}

export function correctVoiceMatches(corpusId: string, correction: VoiceCorrection) {
  return postVoiceMatches(corpusId, "corrections", correction);
}

export function reviewFaceVoiceLink(corpusId: string, review: FaceLinkReview) {
  return postVoiceMatches(corpusId, "face-links", review);
}

export type PersonNameStatus = "inferred" | "confirmed" | "user_provided";

export type NameEvidence = {
  videoId: string;
  title: string | null;
  sourceUrl: string;
  /** `visible_text`: an on-screen name tag aligned with one face; `spoken`: a self-introduction aligned with one voice. */
  modality: "visible_text" | "spoken";
  startSeconds: number;
  endSeconds: number;
  surfaceText: string;
  sourceText: string;
  byteStart: number;
  byteEnd: number;
  confidence: number | null;
  entityMentionId: string;
  visualTextTrackId: string | null;
  faceTrackId: string | null;
  transcriptSegmentId: string | null;
  voiceTrackId: string | null;
  provenance: unknown;
};

export type PersonNameReview = {
  personId: string;
  label: string;
  name: {
    name: string;
    status: PersonNameStatus;
    confidence: number | null;
    algorithm: string;
    algorithmVersion: string;
    configuration: unknown;
    evidence: NameEvidence[];
  } | null;
  unresolved: { reason: string; candidates: string[] } | null;
  rejectedNames: string[];
};

export type PersonNamesReport = {
  configuration: unknown;
  people: PersonNameReview[];
};

export type PersonNameCorrection = {
  personId: string;
  action: "confirm" | "reject" | "replace";
  name?: string;
};

export function getPersonNames(corpusId: string) {
  return apiFetch<PersonNamesReport>(`/api/corpora/${corpusId}/person-names`);
}

export function runPersonNames(corpusId: string) {
  return apiFetch<PersonNamesReport>(`/api/corpora/${corpusId}/person-names/run`, {
    method: "POST",
  });
}

export function correctPersonName(corpusId: string, correction: PersonNameCorrection) {
  return apiFetch<PersonNamesReport>(`/api/corpora/${corpusId}/person-names/corrections`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(correction),
  });
}
