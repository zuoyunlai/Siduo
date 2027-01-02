import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/**
 * Banner the host raises when a `PreToolUse` hook refuses a call (FR-017). The
 * refusal happens before the ACP bridge, so no `_siduo/governance/blocked`
 * frame is produced for it; the payload has the same shape, which keeps one
 * render path for the hook and bridge layers.
 */
export const GOVERNANCE_BLOCKED_EVENT = "governance://blocked";

export async function listenForGovernanceBlocked(
  handler: (payload: unknown) => void,
): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen<unknown>(GOVERNANCE_BLOCKED_EVENT, (event) => {
    handler(event.payload);
  });
}
