# Detectors

What each analysis of a video stores, which model it needs and how to correct it. On-screen
text and translation are described in the [README](../README.md#on-screen-text-ocr).

## Detector profiles

The corpus workspace's Detectors panel sets which analyses run: a corpus default, per-source
on/off overrides, and per-video overrides that apply only inside that corpus. A video tracked
through several sources gets every detector any of them requests. Pick a video to see its
effective plan and who requested each detector, then **Run plan**: existing output is reused,
and unavailable inputs or producers are reported explicitly.

In **Videos**, expand **Processing stages** to inspect the effective per-detector state,
retained output and source languages. Translation reports each requested target separately.
Run one stage to retry missing/failed work or reuse identical output; **Refresh** explicitly
reruns that stage. ASR retries retain the tracked source's configured transcriber command,
arguments and timeout. Failed refreshes retain earlier searchable evidence. Changed local
input bytes, executable content, producer revision or relevant settings prevent stale reuse.
Review-first videos must be approved in their source before processing. Interrupted requests
are shown as interrupted rather than remaining running indefinitely. Stages started by an
older binary have no attempt history; only their retained evidence can be reported.

The status API is `GET /api/corpora/{corpusId}/videos/{videoId}/processing-status`.
`POST …/detector-plan/run` accepts `{"detectors":["asr"],"refresh":false}` to target
one enabled stage; omitting `detectors` runs the enabled plan.

## Faces

Enable **Faces and within-video tracks** in a detector profile, retain the video locally,
and run its plan. The detector samples once per second using visual-analysis YuNet and
SFace. It stores frame/time/box/score observations, 128-dimensional embeddings, and inferred
tracks inside one video. Tracks are similarity-based observations, not verified identities
or named people. After face processing, the corpus also checks compatible face evidence
for repeated inferred people; review these associations in **Entities → Face matches**.

The free, revision-pinned YuNet (MIT) and SFace (Apache-2.0) models download on the first
requested run into the configured model cache under `faces/`; opening the app does not
fetch them. Their ONNX files must match recorded SHA-256 checksums. Install ONNX Runtime
1.24 or newer with API 24 support and set `ORT_DYLIB_PATH` to its shared library when it
is outside the normal loader path. Missing media, models or runtime produce a failed stage.
No media is downloaded by this detector. Run provenance records the producer, models,
input bytes, sample interval and tracking settings. Identical successful runs, including
videos with no detected faces, are reused; **Refresh** replaces only the same run's output
atomically. Earlier evidence remains available if a refresh fails.

Face images and embeddings remain local corpus data. Do not commit real biometric fixtures.

## Face matching and corrections

High-confidence, compatible face tracks from separate corpus videos are linked automatically
into an **inferred corpus-local person** after face processing. Existing evidence can be
checked with **Recheck face matches** in Entities. This rechecks stored evidence without
downloading models or processing media. Opening the review only reads existing associations.

Automatic matches require multiple sampled observations, strong detections and mutually
consistent model-compatible embeddings. Ambiguous alternatives, incompatible model versions
and contradictory simultaneous faces stay unresolved. Each association exposes its cosine
similarity, producer/model/input/configuration and matching revision, with links to the exact
video times. Generated “Inferred person …” labels are local handles, not real-world names.

In **Entities → Face matches**, select tracks to **Unlink**, **Split selected into new
person**, or **Link selected** to another corpus person. **Confirm current group** records a
researcher's confirmation of its current associations; it does not verify a real-world name.
Unlink permanently rejects the former association while allowing a different, uniquely supported
automatic match; an explicit researcher link can override that rejection. Corrections persist across
unchanged detector and matcher reruns, update the existing person occurrence counts, and
retain the original observations. Face-to-voice bridges and evidence-based naming remain
separate work.

## Voices

Enable **Voices and within-video speaker tracks** in a detector profile and run its plan
on retained media with an audio stream. The canonical audio-analysis pipeline decodes and
resamples audio, finds energy-based speech spans, produces 256-dimensional WeSpeaker
embeddings for speech windows of at most 3 s, and clusters them per video (average-linkage,
with clusters under 2 s or 5 % of the speech folded into their nearest speaker) into
inferred speaker tracks. Each window is one stored voice observation. Energy activity scores
are kept separately from identity confidence; speaker labels are not verified people.
Short/noisy spans, overlapping speakers and music can make these inferences unreliable.
Cross-video voice matching (#134) and naming from spoken self-introductions (#135) build on
these tracks: a person mention right after "I'm", "my name is" or "Hi, this is" (or "ich bin",
"mein Name ist", "hier ist") in a transcript segment that one voice track clearly speaks names that
voice's corpus person, as an inferred name to confirm in **Entities → Person names**. A host's
"joining me is …" never names the speaker. Voice matching only forms a person once a voice is
heard in two videos; a guest heard in one video who clearly introduces themselves gets a
single-video person for their track (#164), suggested and unverified like any other match, and
a later appearance in another video joins it. Unnamed single-video voices form no person.

The free [WeSpeaker model](https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34-LM)
(CC-BY-4.0, attribution: WeSpeaker) downloads into the configured cache under `voices/`
only on a requested run, at a pinned revision and SHA-256. As with faces, install ONNX
Runtime with API 24 support and set `ORT_DYLIB_PATH` when needed. No fallback spectral
embeddings or pretend successful results are substituted when inference fails. Identical
runs, including no-speech results, are reused; failed refreshes retain prior observations.
Voice embeddings remain local corpus data and must not be committed as real fixtures.

## Entities

Extract people, places and other named entities from each corpus video's transcript and
visible-text (OCR) tracks with the nlp-stack multilingual NER model
(`Davlan/distilbert-base-multilingual-cased-ner-hrl`, AFL-3.0, downloaded once from
Hugging Face into `use-case-output/models`), then explore them in the corpus workspace's
Entities panel:

```bash
cargo run --release -- entities extract --corpus <corpus-id-or-slug>
```

The model covers English, German and Spanish. Each sentence is routed by its detected language
(lingua, through nlp-stack); a sentence too short or ambiguous to decide takes its segment's,
stream's or track's declared language, else the language detected over the whole video.
Sentences in any other language are skipped, not tagged as English.

Mentions keep their modality (spoken or on-screen text), timestamp, source segment/track and
producer run. Labeled corpus people from face/voice matching are listed separately as shown or
heard, never merged with name mentions.
