import { governanceReasonText, translate } from "./i18n";

function text(value: unknown): string | undefined {
  return typeof value === "string" && value ? value : undefined;
}

/**
 * Banner copy for `_siduo/governance/blocked`. The bridge already answered the
 * upstream request (reject option or JSON-RPC error), so this is a
 * non-blocking notice: the reason comes from `reasonKey`, unknown keys fall
 * back to the generic sentence, and the command itself is never part of the
 * payload — only the rule id and the rule's own pattern (`matched`).
 */
export function governanceBlockedNotice(params: unknown): string {
  const record =
    params && typeof params === "object" && !Array.isArray(params)
      ? (params as Record<string, unknown>)
      : {};
  const template = governanceReasonText(text(record.reasonKey));
  const reason = template
    ? translate(template, { matched: text(record.matched) ?? "—" })
    : translate("该请求命中了保护规则，司舵已按规则阻止本次调用。");
  const ruleId = text(record.ruleId);
  return ruleId
    ? translate("已阻止一次工具调用（规则 {ruleId}）：{reason}", {
        ruleId,
        reason,
      })
    : translate("已阻止一次工具调用：{reason}", { reason });
}

/**
 * Whether a denied call belongs to the conversation on screen. A refusal in a
 * background session must not cover the visible one (FR-017); a payload that
 * names no session (a ticket that resolved to nothing) is still shown, since it
 * belongs to no other conversation either.
 */
export function governanceBlockedTargetsSession(
  params: unknown,
  currentSessionId: string | null | undefined,
): boolean {
  const record =
    params && typeof params === "object" && !Array.isArray(params)
      ? (params as Record<string, unknown>)
      : {};
  const sessionId = text(record.sessionId);
  if (!sessionId || !currentSessionId) return true;
  return sessionId === currentSessionId;
}
