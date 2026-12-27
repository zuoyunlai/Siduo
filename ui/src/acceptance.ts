/**
 * Maps the active session's runtime state to the acceptance sheet payload
 * (FR-010/FR-012). Only metadata leaves the UI: tool titles, statuses and
 * structured outcome codes — never tool output, raw inputs or attachments.
 */

import type { TranscriptItem } from "./acp/transcript";
import { approvalTraceForSession } from "./approvalTrace";
import { configValue } from "./state/storeHelpers";
import { BUNDLED_BACKEND_ID } from "./workspace";

export interface AcceptanceToolEvidence {
  title: string;
  status: string;
  toolKind?: string;
  outcomeCode?: string;
  retryable?: boolean;
}

export interface AcceptanceApprovalEvidence {
  title: string;
  decision: string;
  optionKind?: string;
  at?: string;
}

export interface AcceptanceUsageEvidence {
  inputTokens?: number;
  outputTokens?: number;
  totalTokens?: number;
  cost?: number;
  costKnown?: boolean;
}

export interface AcceptanceEvidencePayload {
  backendId?: string;
  model?: string;
  sessionId?: string;
  tools: AcceptanceToolEvidence[];
  approvals: AcceptanceApprovalEvidence[];
  usage?: AcceptanceUsageEvidence;
  generatedAt: string;
}

export interface AcceptanceSourceState {
  items: TranscriptItem[];
  configOptions: unknown;
  currentId: string | null;
  backendStatus: { activeId?: string } | null;
  usageBySession: Record<
    string,
    | {
        session: {
          input: number;
          output: number;
          total: number;
          cost: number;
          costKnown: boolean;
        };
      }
    | undefined
  >;
}

export function collectAcceptanceEvidence(
  state: AcceptanceSourceState,
  now: Date = new Date(),
): AcceptanceEvidencePayload {
  const backendId = state.backendStatus?.activeId ?? BUNDLED_BACKEND_ID;
  const sessionId = state.currentId ?? undefined;
  const model = configValue(state.configOptions, "model");

  const tools: AcceptanceToolEvidence[] = [];
  for (const item of state.items) {
    if (item.kind !== "tool") continue;
    tools.push({
      title: item.title,
      status: item.status,
      ...(item.toolKind ? { toolKind: item.toolKind } : {}),
      ...(item.outcome?.code ? { outcomeCode: item.outcome.code } : {}),
      ...(typeof item.outcome?.retryable === "boolean"
        ? { retryable: item.outcome.retryable }
        : {}),
    });
  }

  const approvals = sessionId
    ? approvalTraceForSession(sessionId, backendId).map((entry) => ({
        title: entry.title,
        decision: entry.decision,
        ...(entry.optionKind ? { optionKind: entry.optionKind } : {}),
        at: entry.at,
      }))
    : [];

  const usage = sessionId ? state.usageBySession?.[sessionId]?.session : undefined;
  const usagePayload: AcceptanceUsageEvidence | undefined = usage
    ? {
        inputTokens: usage.input,
        outputTokens: usage.output,
        totalTokens: usage.total,
        cost: usage.cost,
        costKnown: usage.costKnown,
      }
    : undefined;

  return {
    backendId,
    ...(model ? { model } : {}),
    ...(sessionId ? { sessionId } : {}),
    tools,
    approvals,
    ...(usagePayload ? { usage: usagePayload } : {}),
    generatedAt: now.toISOString(),
  };
}
