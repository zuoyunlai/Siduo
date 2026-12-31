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
  attackBaseline: "unknown",
  counters: {
    redaction: 3,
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
    expect(markdown).toContain("脱敏次数：3");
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

  it("says so when nothing was recorded", () => {
    const markdown = buildGovernanceMarkdown(
      { ...report, decisions: [], samples: [] },
      t,
    );
    expect(markdown).toContain("本机尚未记录裁决。");
    expect(markdown).toContain("本次进程内没有记录被阻止的样本");
  });
});
