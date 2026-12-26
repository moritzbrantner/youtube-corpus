import * as React from "react";

type CopyState = "idle" | "copied" | "failed";

/** Copies text and says on the button itself whether that worked. */
export function CopyButton({ label, text }: { label: string; text: () => string }) {
  const [state, setState] = React.useState<CopyState>("idle");
  const reset = React.useRef<number | undefined>(undefined);
  React.useEffect(() => () => window.clearTimeout(reset.current), []);

  async function copy() {
    let next: CopyState = "copied";
    try {
      await navigator.clipboard.writeText(text());
    } catch {
      next = "failed";
    }
    setState(next);
    window.clearTimeout(reset.current);
    reset.current = window.setTimeout(() => setState("idle"), 2_500);
  }

  return (
    <button type="button" className="tool-button" onClick={() => void copy()}>
      <span aria-live="polite">
        {state === "copied" ? "Copied" : state === "failed" ? "Copying failed" : label}
      </span>
    </button>
  );
}
