/**
 * Bounded, in-memory retention of unknown ACP `sessionUpdate` payloads.
 *
 * Unknown update kinds are kept per session (keyed by backend + session id) so
 * protocol additions stay observable for diagnostics without polluting the
 * transcript, exports or persistence. Each kind keeps only its latest payload;
 * at most MAX_RETAINED_PROTOCOL_UPDATES kinds are retained per session.
 */

export const MAX_RETAINED_PROTOCOL_UPDATES = 64;
/** Upper bound on sessions whose unknown updates stay retained (LRU evicted). */
export const MAX_RETAINED_SESSIONS = 32;

export interface RetainedProtocolUpdate {
  kind: string;
  update: unknown;
  receivedAt: number;
}

const retained = new Map<string, Map<string, RetainedProtocolUpdate>>();

function kindOf(update: unknown): string {
  if (update && typeof update === "object") {
    const kind = (update as { sessionUpdate?: unknown }).sessionUpdate;
    if (typeof kind === "string" && kind) return kind;
  }
  return "unknown";
}

export function retainUnknownUpdate(
  sessionKey: string,
  update: unknown,
  now: number = Date.now(),
): void {
  if (!sessionKey) return;
  const kind = kindOf(update);
  let byKind = retained.get(sessionKey);
  if (!byKind) {
    byKind = new Map();
  } else {
    // Refresh recency: re-insert so the map's insertion order stays an LRU.
    retained.delete(sessionKey);
  }
  retained.set(sessionKey, byKind);
  byKind.set(kind, { kind, update, receivedAt: now });
  while (byKind.size > MAX_RETAINED_PROTOCOL_UPDATES) {
    const oldest = byKind.keys().next().value;
    if (oldest === undefined) break;
    byKind.delete(oldest);
  }
  while (retained.size > MAX_RETAINED_SESSIONS) {
    const oldestSession = retained.keys().next().value;
    if (oldestSession === undefined) break;
    retained.delete(oldestSession);
  }
}

export function getRetainedUpdates(
  sessionKey?: string,
): RetainedProtocolUpdate[] {
  if (sessionKey === undefined) {
    return [...retained.values()].flatMap((byKind) => [...byKind.values()]);
  }
  const byKind = retained.get(sessionKey);
  return byKind ? [...byKind.values()] : [];
}

export function clearRetainedUpdates(sessionKey?: string): void {
  if (sessionKey === undefined) retained.clear();
  else retained.delete(sessionKey);
}

/** Clears unknown-update retention for one backend (`<backendId>:*` keys). */
export function clearRetainedUpdatesForBackend(backendId: string): void {
  if (!backendId) return;
  const prefix = `${backendId}:`;
  for (const key of [...retained.keys()]) {
    if (key.startsWith(prefix)) retained.delete(key);
  }
}
