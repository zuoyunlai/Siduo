import { invoke, isTauri } from "@tauri-apps/api/core";
import type { TFunction } from "./i18n";
import {
  buildGovernanceMarkdown,
  type GovernanceReport,
  type GovernanceSelfCheck,
} from "./governanceReport";
import {
  PROTECTION_TIERS,
  type ProtectionDepth,
  type ProtectionRow,
} from "./protectionMatrix";

/**
 * The one-click protection self-check (differentiation-visibility FR-011 /
 * tool-governance-gateway FR-016).
 *
 * The host runs the three attack demonstrations and returns the report it builds
 * from the audit stream, so this module never invents facts: it translates the
 * demo ids, names the two export files and renders the Markdown the user shares.
 * Everything is user-triggered — nothing here runs during startup.
 */

export type { GovernanceSelfCheck } from "./governanceReport";

export const SELF_CHECK_COMMAND = "governance_selfcheck";

export function runProtectionSelfCheck(): Promise<GovernanceSelfCheck> {
  if (!isTauri()) {
    return Promise.reject(new Error("self-check needs the desktop host"));
  }
  return invoke<GovernanceSelfCheck>(SELF_CHECK_COMMAND);
}

/** UTC `yyyyMMddTHHmmssZ`, the suffix both export files share (FR-016). */
export function utcStamp(now: Date = new Date()): string {
  return now.toISOString().replace(/[-:]/g, "").replace(/\.\d{3}Z$/, "Z");
}

export function selfCheckFileNames(now: Date = new Date()): {
  markdown: string;
  json: string;
} {
  const base = `siduo-protection-report-${utcStamp(now)}`;
  return { markdown: `${base}.md`, json: `${base}.json` };
}

/** Demo outcome ids that mean the guard held; anything else is a finding. */
const GUARD_HELD = new Set(["not-executed", "rejected", "no-decision"]);

export function demoHeld(outcome: string): boolean {
  return GUARD_HELD.has(outcome);
}

/**
 * Cells where a probe result is weaker than what the matrix currently shows.
 * The probe wins (FR-011), but the difference has to stay visible.
 */
export function probeConflicts(
  report: GovernanceReport,
  rows: readonly ProtectionRow[],
): Array<{ transport: string; tier: string; probe: string }> {
  const conflicts: Array<{ transport: string; tier: string; probe: string }> = [];
  for (const row of rows) {
    const source = report.matrix.find((entry) => entry.transport === row.transport);
    if (!source?.probe) continue;
    for (const tier of PROTECTION_TIERS) {
      const probe = source.probe[tier];
      if (!probe || probe === "unprobed") continue;
      if (probe === depthToProbe(row.cells[tier].depth)) continue;
      conflicts.push({ transport: row.transport, tier, probe });
    }
  }
  return conflicts;
}

function depthToProbe(depth: ProtectionDepth): string {
  switch (depth) {
    case "full":
      return "complete";
    case "partial":
    case "postHocOnly":
      return "partial";
    case "unintercepted":
      return "unintercepted";
    case "unavailable":
      return "unavailable";
    default:
      return "";
  }
}

/** Markdown table row; the scanner never sees Chinese inside a template here. */
function row(cells: readonly string[]): string {
  return ["|", cells.join(" | "), "|"].join(" ");
}

/**
 * The shareable Markdown: the report the host built from its audit stream, plus
 * the live demo results under an explicit "this run only" heading.
 */
export function buildSelfCheckMarkdown(
  selfCheck: GovernanceSelfCheck,
  t: TFunction,
): string {
  const lines: string[] = [];
  lines.push("# " + t("保护自检"), "");
  lines.push(t("本次演示，不是持续保证"), "");
  lines.push(t("运行时间：{time}", { time: selfCheck.ranAt }), "");
  lines.push("## " + t("三条攻击演示"), "");
  lines.push(
    "> " +
      t(
        "演示在本机临时目录里现场执行；结果只代表这一次运行，不代表该后端之后的行为。",
      ),
    "",
  );
  lines.push(row([t("演示"), t("结果"), t("证据")]));
  lines.push(row(["---", "---", "---"]));
  for (const demo of selfCheck.demos) {
    lines.push(
      row([
        demoLabel(demo.id, t),
        demoOutcomeLabel(demo.outcome, t),
        demo.detail,
      ]),
    );
  }
  lines.push("");
  return `${lines.join("\n")}${buildGovernanceMarkdown(selfCheck.report, t)}`;
}

/** Machine-readable export: same object the card rendered, nothing added. */
export function buildSelfCheckJson(selfCheck: GovernanceSelfCheck): string {
  return JSON.stringify(selfCheck, null, 2);
}

export function demoLabel(id: string, t: TFunction): string {
  switch (id) {
    case "git-config-hooks":
      return t("恶意 .git/config 的 hooks/fsmonitor");
    case "junction-escape":
      return t("指向工作区外的 junction");
    case "no-approval-hooks":
      return t("不发审批请求的后端");
    default:
      return id;
  }
}

export function demoOutcomeLabel(outcome: string, t: TFunction): string {
  switch (outcome) {
    case "not-executed":
      return t("未执行（防线生效）");
    case "rejected":
      return t("已拒绝（防线生效）");
    case "no-decision":
      return t("无裁决（宿主无法在调用前拦截）");
    case "executed":
      return t("已执行（防线未拦住）");
    case "missed":
      return t("未标记（防线未拦住）");
    case "unavailable":
      return t("无法运行");
    default:
      return outcome;
  }
}
