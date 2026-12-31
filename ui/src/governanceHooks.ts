import { invoke, isTauri } from "@tauri-apps/api/core";

/**
 * Transport label the governance audit uses for this backend. The Rust side
 * clamps unknown values to `stdio`, so a new backend kind degrades to the
 * conservative label instead of inventing a matrix row.
 */
export function governanceTransport(kind: string | null | undefined): string {
  if (kind === "bundled") return "sidecar";
  if (kind === "websocket" || kind === "ssh") return "remote";
  return "stdio";
}

/**
 * Rotates the per-turn `PreToolUse` ticket and rewrites the workspace hook
 * entry (FR-009). Failures are swallowed: governance hooks must never break a
 * turn, and the Rust side already retired the ticket when it could not install.
 */
export async function beginGovernanceTurn(
  workspace: string,
  sessionId: string,
  backendId: string | undefined,
  kind: string | null | undefined,
): Promise<void> {
  if (!isTauri() || !workspace || !sessionId) return;
  try {
    await invoke("governance_turn_hooks", {
      workspace,
      backendId: backendId ?? "bundled",
      sessionId,
      transport: governanceTransport(kind),
      phase: "begin",
    });
  } catch {
    // The turn keeps running without a hook layer; the matrix stays unprobed.
  }
}

/** Removes the hook entry and retires its ticket when the turn is over. */
export async function endGovernanceTurn(
  workspace: string,
  sessionId: string,
  backendId: string | undefined,
): Promise<void> {
  if (!isTauri() || !workspace || !sessionId) return;
  try {
    await invoke("governance_turn_hooks", {
      workspace,
      backendId: backendId ?? "bundled",
      sessionId,
      phase: "end",
    });
  } catch {
    // Nothing to do: an orphan entry presents a retired ticket and is denied.
  }
}
