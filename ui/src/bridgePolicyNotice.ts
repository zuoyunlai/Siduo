export interface BridgePolicyNotice {
  reason: string;
  matched?: string;
}

/**
 * Reads the non-blocking bridge policy hint added by the Rust bridge to
 * `session/request_permission` requests (ADR 0008 / R3-3). Unknown shapes are
 * ignored so older backends and malformed payloads never break the dialog.
 */
export function bridgePolicyNotice(
  request: unknown,
): BridgePolicyNotice | undefined {
  if (!request || typeof request !== "object" || Array.isArray(request)) {
    return undefined;
  }
  const meta = (request as Record<string, unknown>)._meta;
  if (!meta || typeof meta !== "object" || Array.isArray(meta)) return undefined;
  const siduo = (meta as Record<string, unknown>).siduo;
  if (!siduo || typeof siduo !== "object" || Array.isArray(siduo)) {
    return undefined;
  }
  const policy = (siduo as Record<string, unknown>).bridgePolicy;
  if (!policy || typeof policy !== "object" || Array.isArray(policy)) {
    return undefined;
  }
  const record = policy as Record<string, unknown>;
  if (typeof record.reason !== "string" || !record.reason) return undefined;
  const matched =
    typeof record.matched === "string" && record.matched
      ? record.matched.slice(0, 64)
      : undefined;
  return matched ? { reason: record.reason, matched } : { reason: record.reason };
}
