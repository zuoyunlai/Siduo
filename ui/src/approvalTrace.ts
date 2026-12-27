/**
 * In-memory approval trace for the acceptance sheet (FR-010/FR-012).
 *
 * Only metadata is kept (tool title, option kind, decision, time) — never raw
 * inputs, tool output or credentials. The buffer is intentionally bounded and
 * never persisted: approval history from before an app restart is reported as
 * unknown by the acceptance sheet instead of being reconstructed.
 */

export type ApprovalDecision = "allowed" | "rejected" | "cancelled";

export interface ApprovalTraceEntry {
  sessionId: string;
  backendId: string;
  title: string;
  optionKind?: string;
  decision: ApprovalDecision;
  at: string;
}

export const MAX_APPROVAL_TRACE_ENTRIES = 200;

const entries: ApprovalTraceEntry[] = [];

export function recordApprovalTrace(
  entry: Omit<ApprovalTraceEntry, "at"> & { at?: string },
): void {
  const title = entry.title.trim().slice(0, 200);
  entries.push({
    sessionId: entry.sessionId,
    backendId: entry.backendId,
    title,
    ...(entry.optionKind
      ? { optionKind: entry.optionKind.slice(0, 60) }
      : {}),
    decision: entry.decision,
    at: entry.at ?? new Date().toISOString(),
  });
  if (entries.length > MAX_APPROVAL_TRACE_ENTRIES) {
    entries.splice(0, entries.length - MAX_APPROVAL_TRACE_ENTRIES);
  }
}

export function approvalTraceForSession(
  sessionId: string,
  backendId: string,
): ApprovalTraceEntry[] {
  return entries.filter(
    (entry) => entry.sessionId === sessionId && entry.backendId === backendId,
  );
}

/** Test hook; the buffer is process-local and has no production reset path. */
export function clearApprovalTrace(): void {
  entries.length = 0;
}
