import { CopyButton } from "./CopyButton";
import type { HelperState } from "./local-helper";

const COMMANDS = {
  check: "git --version\ncargo --version\nyt-dlp --version",
  download: "git clone https://github.com/moritzbrantner/youtube-corpus.git",
  start: "cd youtube-corpus\ncargo run --release -- --no-open",
};

const STATUS: Record<HelperState, string> = {
  unchecked: "Helper: not checked yet. Your browser may ask whether this page may contact it.",
  checking: "Looking for the helper… If your browser asks, allow the connection.",
  running: "The helper is running on this computer.",
  "not-running": "No helper is running on this computer.",
  forbidden:
    "Your browser blocks this page from reaching the helper. Allow access to this device or the local network in the site settings, next to the address bar.",
};

/** Says up front what reading a video takes, shows whether the helper runs, and how to start it. */
export function HelperSetup({
  state,
  onCheck,
  open,
  onOpenChange,
}: {
  state: HelperState;
  onCheck: () => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const running = state === "running";
  return (
    <div className="helper-setup">
      {running ? null : (
        <p>
          <strong>YouTube refuses nearly every web page that asks for captions.</strong> To read a
          video you choose, this page needs a small helper program on your computer. Without it, you
          can paste a transcript copied from YouTube.
        </p>
      )}
      <div className="helper-status">
        <span className={`runtime-dot ${running ? "runtime-dot-ready" : ""}`} aria-hidden="true" />
        <span role="status">{STATUS[state]}</span>
        {running ? null : (
          <button
            type="button"
            className="tool-button"
            disabled={state === "checking"}
            onClick={onCheck}
          >
            {state === "unchecked" ? "Look for the helper" : "Look again"}
          </button>
        )}
      </div>

      {running ? null : (
        <details
          id="helper-steps"
          className="panel-details"
          open={open}
          onToggle={(event) => onOpenChange(event.currentTarget.open)}
        >
          <summary>Start the helper in three steps</summary>
          <ol className="helper-steps">
            <li>
              <p>
                Install <a href="https://git-scm.com/downloads">Git</a>,{" "}
                <a href="https://rustup.rs">Rust</a> and{" "}
                <a href="https://github.com/yt-dlp/yt-dlp/wiki/Installation">yt-dlp</a>, the program
                that reads the captions. In a terminal, each of these must print a version:
              </p>
              <Command text={COMMANDS.check} />
            </li>
            <li>
              <p>Download the helper:</p>
              <Command text={COMMANDS.download} />
            </li>
            <li>
              <p>
                Start it and leave the terminal open. The first start builds the program and can
                take many minutes.
              </p>
              <Command text={COMMANDS.start} />
              <p>
                It is ready when it prints “serving YouTube Corpus at http://127.0.0.1:1420”. Come
                back here and press “{state === "unchecked" ? "Look for the helper" : "Look again"}
                ”.
              </p>
            </li>
          </ol>
          <p>
            The helper runs on a computer, not on a phone. If Safari cannot reach it, use Chrome,
            Edge or Firefox. Captions go from YouTube to your computer; no other server is involved.
          </p>
        </details>
      )}
    </div>
  );
}

function Command({ text }: { text: string }) {
  return (
    <div className="command">
      <pre tabIndex={0}>
        <code>{text}</code>
      </pre>
      <CopyButton label="Copy" text={() => text} />
    </div>
  );
}
