-- Cached classical triage views and fingerprints per transcript stream (#193).
--
-- Derived data only: normalized indexing views with byte maps back to the original segment
-- text, exact-duplicate keys and MinHash signatures. `cache_key` covers the source content,
-- the stream's producer identity (processing revision included) and the view/fingerprint
-- configuration; a different key is rebuilt on the next triage run. Original segments are
-- never modified.
CREATE TABLE transcript_triage_views (
    stream_id uuid PRIMARY KEY REFERENCES transcript_streams(id) ON DELETE CASCADE,
    cache_key text NOT NULL,
    representation text NOT NULL,
    config jsonb NOT NULL,
    producer jsonb NOT NULL,
    source_sha256 text NOT NULL,
    segments jsonb NOT NULL,
    computed_at timestamptz NOT NULL DEFAULT now()
);
