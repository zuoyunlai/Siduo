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
