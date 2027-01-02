import { describe, expect, it } from "vitest";
import { setLanguage, translate } from "./i18n";
import { buildGovernanceMarkdown, type GovernanceReport } from "./governanceReport";
import {
  buildSelfCheckJson,
  buildSelfCheckMarkdown,
  demoHeld,
  demoLabel,
  demoOutcomeLabel,
  probeConflicts,
  selfCheckFileNames,
  utcStamp,
} from "./protectionSelfCheck";
import { deriveProtectionMatrix } from "./protectionMatrix";

function report(): GovernanceReport {
  return {
    generatedAt: "2027-01-01T08:00:00Z",
    contractVersion: "1.1.0",
    matrix: [
      {
        transport: "sidecar",
        semantic: "observed",
        process: "unknown",
        postHoc: "unknown",
        probe: { semantic: "unintercepted" },
      },
      {
        transport: "stdio",
        semantic: "unknown",
        process: "unknown",
        postHoc: "unknown",
        probe: { semantic: "partial" },
      },
      { transport: "remote", semantic: "unknown", process: "unknown", postHoc: "unknown" },
      { transport: "terminal", semantic: "unknown", process: "unknown", postHoc: "unknown" },
    ],
    decisions: [{ ruleId: "builtin.rm-recursive", kind: "blocked", count: 2 }],
    actors: [],
    samples: [],
    attackBaseline: [],
    counters: {
      redaction: 0,
      redactionFaces: { display: 0, log: 0, export: 0 },
      snapshots: 0,
      rollbacks: 0,
      failClosed: 0,
      failClosedReasons: [],
    },
    scopeNote: "scope",
  };
}

const selfCheck = {
  ranAt: "2027-01-01T08:00:00Z",
  demos: [
    { id: "git-config-hooks", outcome: "not-executed", detail: "fsmonitor-overridden" },
    { id: "junction-escape", outcome: "rejected", detail: "escape-flagged" },
    { id: "no-approval-hooks", outcome: "no-decision", detail: "no-approval-channel" },
  ],
  report: report(),
};

describe("protectionSelfCheck (differentiation FR-011 / AC-015)", () => {
  it("names both export files after the same UTC stamp", () => {
    const names = selfCheckFileNames(new Date("2027-01-01T08:07:09.123Z"));
    expect(names.markdown).toBe("siduo-protection-report-20270101T080709Z.md");
    expect(names.json).toBe("siduo-protection-report-20270101T080709Z.json");
    expect(utcStamp(new Date("2027-01-01T08:07:09.123Z"))).toBe("20270101T080709Z");
  });

  it("labels the three demos and their outcomes in both languages", () => {
    expect(demoLabel("git-config-hooks", translate)).toBe(
      "恶意 .git/config 的 hooks/fsmonitor",
    );
    expect(demoOutcomeLabel("not-executed", translate)).toBe("未执行（防线生效）");
    setLanguage("en");
    expect(demoLabel("git-config-hooks", translate)).toBe(
      "Malicious .git/config hooks/fsmonitor",
    );
    expect(demoOutcomeLabel("executed", translate)).toBe("Executed (guard failed)");
    setLanguage("zh");
  });

  it("counts a demo as held only for the three guard-held outcomes", () => {
    expect(demoHeld("not-executed")).toBe(true);
    expect(demoHeld("rejected")).toBe(true);
    expect(demoHeld("no-decision")).toBe(true);
    expect(demoHeld("executed")).toBe(false);
    expect(demoHeld("missed")).toBe(false);
    expect(demoHeld("unavailable")).toBe(false);
  });

  it("exports the run notice and the demos above the shared report", () => {
    const markdown = buildSelfCheckMarkdown(selfCheck, translate);
    expect(markdown).toContain("# 保护自检");
    expect(markdown).toContain("本次演示，不是持续保证");
    expect(markdown).toContain("三条攻击演示");
    expect(markdown).toContain("未执行（防线生效）");
    // The report body is the same renderer the diagnostics page uses.
    expect(markdown).toContain(buildGovernanceMarkdown(selfCheck.report, translate));
    const json = JSON.parse(buildSelfCheckJson(selfCheck)) as {
      demos: unknown[];
      report: { matrix: unknown[] };
    };
    expect(json.demos).toHaveLength(3);
    expect(json.report.matrix).toHaveLength(4);
  });

  it("points out probe results that disagree with the matrix", () => {
    const rows = deriveProtectionMatrix({});
    const conflicts = probeConflicts(report(), rows);
    // The sidecar ceiling says full (bundled deep contract) while the probe
    // says unintercepted, and the stdio probe agrees with its ceiling.
    expect(conflicts).toEqual([
      { transport: "sidecar", tier: "semantic", probe: "unintercepted" },
    ]);
  });
});
