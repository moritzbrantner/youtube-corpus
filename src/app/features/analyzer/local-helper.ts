import * as React from "react";

import { localYtDlpBridgeOrigin } from "./youtube-browser-extractor";

/** `forbidden`: the visitor told the browser not to let this page reach this computer. */
export type HelperState = "unchecked" | "checking" | "running" | "not-running" | "forbidden";

const SILENT_TIMEOUT_MS = 3_000;
// Long enough to read and answer the browser's own permission question.
const ASKED_TIMEOUT_MS = 60_000;

/**
 * Whether a program on this computer may be contacted. Chrome asks the visitor about it, so the
 * page may only look on its own when that question will not appear.
 */
export async function loopbackPermission(): Promise<PermissionState | "not-asked"> {
  for (const name of ["loopback-network", "local-network-access"]) {
    try {
      const status = await navigator.permissions.query({ name: name as PermissionName });
      return status.state;
    } catch {
      // This browser does not know the permission by that name.
    }
  }
  return "not-asked";
}

async function helperAnswers(timeoutMs: number) {
  const origin = localYtDlpBridgeOrigin();
  if (!origin) return false;
  try {
    const response = await fetch(`${origin}/api/database-status`, {
      credentials: "omit",
      signal: AbortSignal.timeout(timeoutMs),
    });
    const body: unknown = response.ok ? await response.json() : null;
    return typeof body === "object" && body !== null && "configured" in body;
  } catch {
    return false;
  }
}

/** Follows whether the helper runs: once on load, on request, and when the visitor comes back. */
export function useLocalHelper() {
  const [state, setState] = React.useState<HelperState>("unchecked");

  const look = React.useCallback(async (asked: boolean) => {
    const permission = await loopbackPermission();
    if (permission === "prompt" && !asked) return;
    if (permission === "denied") {
      setState("forbidden");
      return;
    }
    if (asked) setState("checking");
    const answers = await helperAnswers(asked ? ASKED_TIMEOUT_MS : SILENT_TIMEOUT_MS);
    if (answers) setState("running");
    else setState((await loopbackPermission()) === "denied" ? "forbidden" : "not-running");
  }, []);

  React.useEffect(() => {
    void look(false);
    // The helper is started in another window; notice it when the visitor returns.
    const onFocus = () => void look(false);
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [look]);

  const check = React.useCallback(() => void look(true), [look]);
  /** `report` records what a caption request just learned about the helper. */
  return { state, check, report: setState };
}
