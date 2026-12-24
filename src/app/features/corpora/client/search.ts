import {
  getTranscriptContext,
  jsonPost,
  type SearchReport,
  type SearchTranscriptsInput,
  type TranscriptContextReport,
} from "../../../api";

export function searchWithinCorpus(corpusId: string, input: SearchTranscriptsInput) {
  return jsonPost<SearchReport>(`/api/corpora/${corpusId}/preferred-search`, input);
}

export function loadTranscriptContext(segmentId: string): Promise<TranscriptContextReport> {
  return getTranscriptContext({ segmentId, before: 4, after: 6 });
}
