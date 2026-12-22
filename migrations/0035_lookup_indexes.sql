-- Lookups that had no index to use.

-- Re-ingesting a transcript or re-running OCR deletes its segments/tracks; every deleted row
-- cascades here, which scanned the whole table once per deleted row.
CREATE INDEX entity_mentions_transcript_segment_idx
  ON entity_mentions(transcript_segment_id) WHERE transcript_segment_id IS NOT NULL;
CREATE INDEX entity_mentions_visual_text_track_idx
  ON entity_mentions(visual_text_track_id) WHERE visual_text_track_id IS NOT NULL;
CREATE INDEX person_name_evidence_mention_idx
  ON person_name_evidence(entity_mention_id);
CREATE INDEX person_name_evidence_transcript_segment_idx
  ON person_name_evidence(transcript_segment_id) WHERE transcript_segment_id IS NOT NULL;
CREATE INDEX person_name_evidence_visual_text_track_idx
  ON person_name_evidence(visual_text_track_id) WHERE visual_text_track_id IS NOT NULL;

-- Admission, corpus membership and the video list find a video across all sources.
CREATE INDEX corpus_subscription_items_source_url_idx
  ON corpus_subscription_items(source_url);
CREATE INDEX corpus_subscription_items_youtube_idx
  ON corpus_subscription_items(youtube_id) WHERE youtube_id IS NOT NULL;
