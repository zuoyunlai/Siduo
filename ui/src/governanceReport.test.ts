import { describe, expect, it } from "vitest";
import { setLanguage, translate } from "./i18n";
import { buildGovernanceMarkdown, type GovernanceReport } from "./governanceReport";

const report: GovernanceReport = {
  generatedAt: "2026-12-31T08:00:00Z",
  contractVersion: "1.1.0",
  matrix: [
    { transport: "sidecar", semantic: "observed", process: "unknown", postHoc: "unknown" },
    { transport: "stdio", semantic: "unknown", process: "unknown", postHoc: "unknown" },
    { transport: "remote", semantic: "unknown", process: "unknown", postHoc: "unknown" },
    { transport: "terminal", semantic: "unknown", process: "unknown", postHoc: "unknown" },
  ],
  decisions: [
    { ruleId: "builtin.rm-recursive", kind: "blocked", count: 2 },
    { ruleId: "builtin.allow", kind: "decision", count: 5 },
  ],
  actors: [
    { actor: "host", count: 5 },
    { actor: "human", count: 1 },
    { actor: "rule", count: 2 },
  ],
  samples: [
    { intentHash: "0123456789abcdef", ruleId: "builtin.rm-recursive", masked: "rm", ts: 1798690000 },
  ],
  attackBaseline: [
    {
      id: "git-config-hooks",
      result: "not-executed",
      evidence: "workspace::tests::git_panel_commands_cannot_execute_repo_configured_fsmonitor",
    },
    {
      id: "junction-escape",
      result: "rejected",
      evidence: "snapshots::tests::escaped_links_reports_junctions_leaving_the_workspace",
    },
    {
      id: "no-approval-hooks",
      result: "no-decision",
      evidence: "governance::bridge::tests::a_backend_without_approval_requests_produces_no_decision",
    },
  ],
  attackBaselineDoc: "docs/evaluation/governance-attack-baseline-2027-01-01.md",
  counters: {
    redaction: 3,
    redactionFaces: { display: 2, log: 1, export: 0 },
    snapshots: 0,
    rollbacks: 0,
    failClosed: 1,
    failClosedReasons: [{ reason: "policy-load-error", count: 1 }],
  },
  scopeNote: "scope",
  process: {
    restrictedToken: true,
    activeProcesses: 128,
    processMemoryMb: 4096,
    sidecarMemoryMb: null,
    jobFailures: 2,
    lastSmoke: [
      { name: "node", ok: true, detail: "ok" },
      { name: "npx", ok: false, detail: "exit=1" },
    ],
  },
};

const t = (text: string, params?: Record<string, string | number>) =>
  translate(text, params);

describe("buildGovernanceMarkdown", () => {
  it("renders the matrix, stats and samples", () => {
    const markdown = buildGovernanceMarkdown(report, t);
    expect(markdown).toContain("# 保护报告");
    expect(markdown).toContain("| sidecar | observed | unknown | unknown |");
    expect(markdown).toContain("| builtin.rm-recursive | blocked | 2 |");
    expect(markdown).toContain("| 0123456789abcdef | builtin.rm-recursive | rm |");
    expect(markdown).toContain("脱敏命中（显示面）：2");
    expect(markdown).toContain("脱敏命中（日志面）：1");
    expect(markdown).toContain("脱敏命中（导出面）：0");
    expect(markdown).toContain("- policy-load-error 次数：1");
  });

  it("answers who adjudicated each call without naming the command", () => {
    const markdown = buildGovernanceMarkdown(report, t);
    expect(markdown).toContain("## 裁决来源");
    expect(markdown).toContain("| 宿主自动放行 | 5 |");
    expect(markdown).toContain("| 转交人工裁决 | 1 |");
    expect(markdown).toContain("| 规则拒绝 | 2 |");
    expect(markdown).not.toContain("rm -rf");
  });

  it("says so when no actor was recorded yet", () => {
    const markdown = buildGovernanceMarkdown({ ...report, actors: [] }, t);
    expect(markdown).toContain("本机尚未记录裁决来源。");
  });

  it("scopes the sample list to this process instead of contradicting the counts", () => {
    // A decision was blocked earlier (audit file) but no sample survived this
    // process: the report must not read as "nothing was ever blocked".
    const markdown = buildGovernanceMarkdown({ ...report, samples: [] }, t);
    expect(markdown).toContain("被阻止样本（本次进程，最多 5 条）");
    expect(markdown).toContain("重启后清空");
    expect(markdown).toContain("| 规则拒绝 | 2 |");
    expect(markdown).not.toContain("本次会话没有被阻止的调用");
  });

  it("follows the UI language for headings and labels", () => {
    setLanguage("en");
    const markdown = buildGovernanceMarkdown(report, t);
    expect(markdown).toContain("# Protection report");
    expect(markdown).toContain("Backend × three-tier depth");
    expect(markdown).toContain("Who adjudicated");
    expect(markdown).toContain("Forwarded to a human");
    expect(markdown).toContain("Blocked samples (this process, up to 5)");
    expect(markdown).toContain("Host auto-allow");
    expect(markdown).toContain("Attack-sample baseline");
    setLanguage("zh");
  });

  it("keeps unknown states and never invents command text", () => {
    const markdown = buildGovernanceMarkdown(report, t);
    expect(markdown).toContain("| terminal | unknown | unknown | unknown |");
    expect(markdown).not.toContain("rm -rf");
  });

  it("renders no command or file name even when the host hands one over (AC-012)", () => {
    // The `.md` sibling of the diagnostic package: a host that stuffs command
    // text, a file name or a whole conversation into the report must not get any
    // of it onto the exported page — only the fields this renderer knows.
    const leaky = {
      ...report,
      samples: [
        {
          intentHash: "0123456789abcdef",
          ruleId: "builtin.rm-recursive",
          masked: "rm",
          ts: 1798690000,
        },
      ],
      session: { conversation: [{ role: "user", content: "keep.txt" }] },
    } as GovernanceReport;
    const markdown = buildGovernanceMarkdown(leaky, t);
    for (const mark of ["rm -rf probe", "keep.txt", "Run exactly this one shell command"]) {
      expect(markdown.split(mark).length - 1).toBe(0);
    }
    expect(markdown).toContain("| 0123456789abcdef | builtin.rm-recursive | rm |");
  });

  it("reports the process layer and the restricted-token smoke rows", () => {
    const markdown = buildGovernanceMarkdown(report, t);
    expect(markdown).toContain("## 进程层");
    expect(markdown).toContain("活动进程上限：128");
    expect(markdown).toContain("内置 goose 内存上限（MB）：未设");
    expect(markdown).toContain("受限令牌：已开启");
    expect(markdown).toContain("Job 创建失败次数：2");
    expect(markdown).toContain("| node | 通过 | ok |");
    expect(markdown).toContain("| npx | 失败 | exit=1 |");
  });

  it("escapes table-breaking characters instead of corrupting the report", () => {
    const markdown = buildGovernanceMarkdown(
      { ...report, scopeNote: "a | b" },
      t,
    );
    expect(markdown).toContain("a \\| b");
  });

  it("renders the fixed attack baseline with its evidence", () => {
    const markdown = buildGovernanceMarkdown(report, t);
    expect(markdown).toContain("## 攻击样本基线（固定引用，不现场执行）");
    expect(markdown).toContain(
      "| 恶意 .git/config 的 hooks/fsmonitor | 未执行 | workspace::tests::git_panel_commands_cannot_execute_repo_configured_fsmonitor |",
    );
    expect(markdown).toContain("| 指向工作区外的 junction | 已拒绝 |");
    expect(markdown).toContain("| 不发审批请求的后端 | 无裁决 |");
    expect(markdown).toContain("来源：docs/evaluation/governance-attack-baseline-2027-01-01.md");
  });

  it("translates the baseline rows and says so when none travelled along", () => {
    setLanguage("en");
    const markdown = buildGovernanceMarkdown(report, t);
    expect(markdown).toContain("Attack-sample baseline (fixed references, nothing executed)");
    expect(markdown).toContain("| Backend that sends no approval requests | No decision |");
    setLanguage("zh");
    const empty = buildGovernanceMarkdown({ ...report, attackBaseline: [] }, t);
    expect(empty).toContain("本次报告没有携带攻击样本基线引用。");
  });

  it("scopes the counters to the audit stream versus this process", () => {
    const markdown = buildGovernanceMarkdown(report, t);
    expect(markdown).toContain("脱敏命中与 fail-closed 为本次进程计数");
    expect(markdown).toContain("快照次数：0");
    expect(markdown).toContain("回滚次数：0");
  });

  it("says so when nothing was recorded", () => {
    const markdown = buildGovernanceMarkdown(
      { ...report, decisions: [], samples: [] },
      t,
    );
    expect(markdown).toContain("本机尚未记录裁决。");
    expect(markdown).toContain("本次进程内没有记录被阻止的样本");
  });
});
