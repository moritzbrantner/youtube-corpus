import { browserLanguages, type BrowserCaptionAcquisition } from "./youtube-browser-extractor";

const OFFERED = ["en", "de", "es", "fr", "it", "pt", "nl", "pl", "tr", "ru", "ar", "hi", "id"];
const MORE = ["ja", "ko"];

const names =
  typeof Intl.DisplayNames === "function"
    ? new Intl.DisplayNames(["en"], { type: "language", fallback: "code" })
    : null;

/** `de` → `German`; a code the browser does not know stays as it is. */
export function languageName(code: string) {
  try {
    return names?.of(code) ?? code;
  } catch {
    return code;
  }
}

export function sameLanguage(left: string, right: string) {
  return base(left) === base(right);
}

function base(code: string) {
  return code.toLowerCase().split(/[-_]/, 1)[0];
}

/**
 * Languages to offer for a video. YouTube's own answer lists its caption tracks; the helper
 * returns one track without the list, so common languages are offered and it may have none.
 */
export function languageChoices(acquisition: BrowserCaptionAcquisition) {
  const current = acquisition.track.languageCode;
  const tracks = acquisition.player.captionTracks.map((track) => track.languageCode);
  const codes =
    acquisition.transport === "browser-direct"
      ? tracks
      : [current, ...browserLanguages().map((code) => base(code)!), ...OFFERED, ...MORE];
  const unique = codes.filter(
    (code, index) =>
      codes.findIndex((other) =>
        acquisition.transport === "browser-direct" ? other === code : sameLanguage(other, code),
      ) === index,
  );
  return unique
    .map((code) => ({ code, name: languageName(code) }))
    .sort((left, right) => left.name.localeCompare(right.name));
}
