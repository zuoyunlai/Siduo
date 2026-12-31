export interface BridgePolicyNotice {
  /** Stable reason key (`governance.reason.*`); falls back to the legacy reason. */
  reasonKey?: string;
  /** Legacy shape, kept for one contract version (bridge < 1.1.0). */
  reason?: string;
  /** `allow` | `prompt` | `forbidden`, when the bridge sent a decision. */
  decision?: string;
  matched?: string;
}

function record(value: unknown): Record<string, unknown> | undefined {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : undefined;
}

function bounded(value: unknown): string | undefined {
  return typeof value === "string" && value ? value.slice(0, 64) : undefined;
}

/**
 * Reads the non-blocking governance hint the Rust bridge adds to
 * `session/request_permission` requests. The 1.1.0 contract writes
 * `_meta.siduo.governance`; `_meta.siduo.bridgePolicy` is the legacy shape kept
 * for one contract version. Unknown shapes are ignored so malformed payloads
 * never break the dialog.
 */
export function bridgePolicyNotice(
  request: unknown,
): BridgePolicyNotice | undefined {
  const siduo = record(record(record(request)?._meta)?.siduo);
  if (!siduo) return undefined;

  const governance = record(siduo.governance);
  if (governance) {
    // An `allow` decision needs no warning line in the dialog.
    if (governance.decision === "allow") return undefined;
    const reasonKey = bounded(governance.reasonKey);
    const decision = bounded(governance.decision);
    const matched = bounded(governance.matched);
    if (reasonKey || decision) {
      return {
        ...(reasonKey ? { reasonKey } : {}),
        ...(decision ? { decision } : {}),
        ...(matched ? { matched } : {}),
      };
    }
  }

  const policy = record(siduo.bridgePolicy);
  if (!policy) return undefined;
  const reason = bounded(policy.reason);
  if (!reason) return undefined;
  const matched = bounded(policy.matched);
  return matched ? { reason, matched } : { reason };
}
