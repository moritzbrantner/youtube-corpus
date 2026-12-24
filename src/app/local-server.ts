/** Where `youtube-corpus` listens unless `--host` or `--port` says otherwise (`src/cli.rs`). */
export const DEFAULT_LOCAL_SERVER_ORIGIN = "http://127.0.0.1:1420";

/** The server the Vite dev proxy forwards `/api` to: `YOUTUBE_CORPUS_SERVER` or the default. */
export function devProxyTarget(configured: string | undefined) {
  if (!configured) return DEFAULT_LOCAL_SERVER_ORIGIN;
  const url = URL.canParse(configured) ? new URL(configured) : null;
  if (url?.protocol !== "http:" && url?.protocol !== "https:") {
    throw new Error(`YOUTUBE_CORPUS_SERVER must be an http(s) URL, not "${configured}".`);
  }
  return url.origin;
}
