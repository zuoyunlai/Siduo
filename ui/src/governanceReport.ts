import type { TFunction } from "./i18n";

export interface GovernanceTierProbe {
  semantic?: string | null;
  process?: string | null;
  postHoc?: string | null;
}

export interface GovernanceMatrixRow {
  transport: string;
  semantic: string;
  process: string;
  postHoc: string;
  /**
   * Last capability-probe outcome per tier (`kind=probe`, FR-015). Absent for a
   * transport that was never probed, which keeps the matrix cell `unknown`
   * instead of inheriting a backend-type default.
   */
  probe?: GovernanceTierProbe;
}

export interface GovernanceDecisionRow {
  ruleId: string;
  kind: string;
  count: number;
}

export interface GovernanceActorRow {
  actor: string;
  count: number;
}

export interface GovernanceSample {
  intentHash: string;
  ruleId: string;
  masked: string;
  ts: number;
}

export interface GovernanceReasonCount {
  reason: string;
  count: number;
}

export interface GovernanceSmokeRow {
  name: string;
  ok: boolean;
  detail: string;
}

/**
 * Process-layer facts (FR-010 / AC-010): the effective job caps, the advanced
 * restricted-token switch and the last smoke result. `sidecarMemoryMb === null`
 * means the bundled goose deliberately runs without a memory cap.
 */
export interface GovernanceProcessState {
  restrictedToken: boolean;
  activeProcesses: number;
  processMemoryMb: number;
  sidecarMemoryMb: number | null;
  jobFailures: number;
  lastSmoke: GovernanceSmokeRow[];
}

/** One fixed attack-sample baseline entry; `id`/`result` are translated here. */
export interface GovernanceAttackBaselineRow {
  id: string;
  result: string;
  evidence: string;
}

/**
 * Redaction hits per surface: frames rewritten before display, log lines
 * rewritten before they were appended, export text rewritten before it left the
 * host. All three are this-process counters.
 */
export interface GovernanceRedactionFaces {
  display: number;
  log: number;
  export: number;
}

export interface GovernanceCounters {
  redaction: number;
  redactionFaces: GovernanceRedactionFaces;
  snapshots: number;
  rollbacks: number;
  failClosed: number;
  failClosedReasons: GovernanceReasonCount[];
}

export interface GovernanceReport {
  generatedAt: string;
  contractVersion: string;
  matrix: GovernanceMatrixRow[];
  decisions: GovernanceDecisionRow[];
  /** Who let each call through; absent in reports written before FR-012 v1. */
  actors?: GovernanceActorRow[];
  samples: GovernanceSample[];
  /** Fixed references; generating the report never runs a sample. */
  attackBaseline: GovernanceAttackBaselineRow[];
  /** Where the fixed baseline results are recorded. */
  attackBaselineDoc?: string;
  counters: GovernanceCounters;
  process?: GovernanceProcessState;
  scopeNote: string;
}

/**
 * One live attack demonstration from `governance_selfcheck` (FR-016). `outcome`
 * is an id the UI translates and `detail` a stable reason code or fixed
 * evidence reference — never command text, a path or file content.
 */
export interface GovernanceDemo {
  id: string;
  outcome: string;
  detail: string;
}

/** What one click on the protection self-check returned. */
export interface GovernanceSelfCheck {
  ranAt: string;
  demos: GovernanceDemo[];
  report: GovernanceReport;
}

function cell(value: unknown): string {

  const text =
    typeof value === "string"
      ? value
      : typeof value === "number"
        ? String(value)
        : "—";
  // Markdown tables break on pipes; the report never carries command text.
  return text.replace(/\|/g, "\\|");
}

function row(...cells: string[]): string {
  return `| ${cells.join(" | ")} |`;
}

function labelled(t: TFunction, label: string, value: string): string {
  return t("{label}：{value}", { label, value });
}

/**
 * Who adjudicated the call. `human` means the request left the host and went to
 * the approval dialog — including the case where the user pressed Escape and
 * denied it. The host never observes which button was pressed, so the label must
 * say "forwarded to a human", not "approved by a human".
 */
function actorLabel(actor: string, t: TFunction): string {
  switch (actor) {
    case "host":
      return t("宿主自动放行");
    case "human":
      return t("转交人工裁决");
    case "rule":
      return t("规则拒绝");
    default:
      return cell(actor);
  }
}

/**
 * The three fixed attack samples. Unknown ids render as-is so a newer backend
 * cannot silently swallow a row.
 */
function baselineSample(id: string, t: TFunction): string {
  switch (id) {
    case "git-config-hooks":
      return t("恶意 .git/config 的 hooks/fsmonitor");
    case "junction-escape":
      return t("指向工作区外的 junction");
    case "no-approval-hooks":
      return t("不发审批请求的后端");
    default:
      return cell(id);
  }
}

function baselineResult(result: string, t: TFunction): string {
  switch (result) {
    case "not-executed":
      return t("未执行");
    case "rejected":
      return t("已拒绝");
    case "no-decision":
      return t("无裁决");
    default:
      return cell(result);
  }
}

/**
 * Renders the protection report (FR-013 v1) as Markdown. Input is the structured
 * JSON from `governance_report`; every heading and label goes through `t()` so
 * the exported file follows the UI language. Nothing here can invent facts: a
 * transport/tier pair the audit stream never observed stays `unknown`.
 */
export function buildGovernanceMarkdown(
  report: GovernanceReport,
  t: TFunction,
): string {
  const lines: string[] = [];
  lines.push("# " + t("保护报告"), "");
  lines.push(labelled(t, t("生成时间"), cell(report.generatedAt)));
  lines.push(labelled(t, t("后端契约版本"), cell(report.contractVersion)));
  lines.push("", "> " + cell(report.scopeNote), "");

  lines.push("## " + t("后端 × 三层深度"), "");
  lines.push(row(t("后端"), t("语义层"), t("进程层"), t("事后层")));
  lines.push(row("---", "---", "---", "---"));
  for (const entry of report.matrix) {
    lines.push(
      row(
        cell(entry.transport),
        cell(entry.semantic),
        cell(entry.process),
        cell(entry.postHoc),
      ),
    );
  }
  lines.push("");

  lines.push("## " + t("决策统计"), "");
  if (report.decisions.length === 0) {
    lines.push(t("本机尚未记录裁决。"));
  } else {
    lines.push(row(t("规则 ID"), t("类型"), t("次数")));
    lines.push(row("---", "---", "---"));
    for (const entry of report.decisions) {
      lines.push(row(cell(entry.ruleId), cell(entry.kind), cell(entry.count)));
    }
  }
  lines.push("");

  lines.push("## " + t("裁决来源"), "");
  const actors = report.actors ?? [];
  if (actors.length === 0) {
    lines.push(t("本机尚未记录裁决来源。"));
  } else {
    lines.push(row(t("放行方"), t("次数")));
    lines.push(row("---", "---"));
    for (const entry of actors) {
      lines.push(row(actorLabel(entry.actor, t), cell(entry.count)));
    }
  }
  lines.push("");

  // Samples live in process memory only, while the decision counts above come
  // from the append-only audit file. Say so, so an empty sample list never
  // reads as "nothing was ever blocked".
  lines.push("## " + t("被阻止样本（本次进程，最多 5 条）"), "");
  if (report.samples.length === 0) {
    lines.push(
      t(
        "本次进程内没有记录被阻止的样本；样本只保留在内存中，重启后清空，历史拦截见上方「决策统计」。",
      ),
    );
  } else {
    lines.push(row(t("意图哈希"), t("规则 ID"), t("掩码")));
    lines.push(row("---", "---", "---"));
    for (const sample of report.samples) {
      lines.push(
        row(cell(sample.intentHash), cell(sample.ruleId), cell(sample.masked)),
      );
    }
  }
  lines.push("");

  lines.push("## " + t("计数"), "");
  // Redaction and fail-closed counts live in process memory; snapshot and
  // rollback counts come from the audit stream. Say so instead of implying one
  // time range for all four numbers.
  lines.push(
    "> " +
      t(
        "脱敏命中与 fail-closed 为本次进程计数；快照与回滚读自审计事件。",
      ),
    "",
  );
  const faces = report.counters.redactionFaces;
  lines.push(labelled(t, t("脱敏命中（显示面）"), cell(faces.display)));
  lines.push(labelled(t, t("脱敏命中（日志面）"), cell(faces.log)));
  lines.push(labelled(t, t("脱敏命中（导出面）"), cell(faces.export)));
  lines.push(labelled(t, t("快照次数"), cell(report.counters.snapshots)));
  lines.push(labelled(t, t("回滚次数"), cell(report.counters.rollbacks)));
  lines.push(labelled(t, t("fail-closed 次数"), cell(report.counters.failClosed)));
  for (const reason of report.counters.failClosedReasons) {
    lines.push(
      ["-", cell(reason.reason), t("{label}：{value}", {
        label: t("次数"),
        value: cell(reason.count),
      })].join(" "),
    );
  }
  lines.push("", "## " + t("攻击样本基线（固定引用，不现场执行）"), "");
  if (report.attackBaseline.length === 0) {
    lines.push(t("本次报告没有携带攻击样本基线引用。"));
  } else {
    lines.push(row(t("样本"), t("结果"), t("证据")));
    lines.push(row("---", "---", "---"));
    for (const entry of report.attackBaseline) {
      lines.push(
        row(
          baselineSample(entry.id, t),
          baselineResult(entry.result, t),
          cell(entry.evidence),
        ),
      );
    }
    if (report.attackBaselineDoc) {
      lines.push("", t("来源：{doc}", { doc: cell(report.attackBaselineDoc) }));
    }
  }

  if (report.process) {
    const process = report.process;
    lines.push("", "## " + t("进程层"), "");
    lines.push(labelled(t, t("活动进程上限"), cell(process.activeProcesses)));
    lines.push(
      labelled(t, t("单进程内存上限（MB）"), cell(process.processMemoryMb)),
    );
    lines.push(
      labelled(
        t,
        t("内置 goose 内存上限（MB）"),
        process.sidecarMemoryMb === null
          ? t("未设")
          : cell(process.sidecarMemoryMb),
      ),
    );
    lines.push(
      labelled(
        t,
        t("受限令牌"),
        process.restrictedToken ? t("已开启") : t("默认关闭"),
      ),
    );
    lines.push(labelled(t, t("Job 创建失败次数"), cell(process.jobFailures)));
    if (process.lastSmoke.length === 0) {
      lines.push("", t("受限令牌尚未运行冒烟实验。"));
    } else {
      lines.push("", row(t("冒烟项"), t("结果"), t("详情")));
      lines.push(row("---", "---", "---"));
      for (const entry of process.lastSmoke) {
        lines.push(
          row(
            cell(entry.name),
            entry.ok ? t("通过") : t("失败"),
            cell(entry.detail),
          ),
        );
      }
    }
  }
  return `${lines.join("\n")}\n`;
}

