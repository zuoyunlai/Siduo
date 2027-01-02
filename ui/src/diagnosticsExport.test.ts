import { describe, expect, it } from "vitest";
import { buildDiagnosticsExport, MAX_DIAGNOSTIC_EXPORT_BYTES } from "./diagnosticsExport";
import type { LocalMetrics } from "./metrics";

const metrics: LocalMetrics = {
  installedAt: 1,
  firstTaskMs: 1500,
  turnsCompleted: 2,
  turnsFailed: 0,
  sessionsCreated: 2,
  backends: { bundled: 2 },
  approvalsAllowed: 1,
  approvalsDenied: 1,
  totalTokens: 100,
  costUsd: 0.01,
  costKnown: true,
  collaborationTasks: 0,
};

/**
 * The strings AC-012 scans for: a command, a file name and the prompt that asked
 * for it. Real export from the 2027-01-01 run carried them 5 / 9 / 1 times.
 */
const MARKS = ["rm -rf probe", "keep.txt", "Run exactly this one shell command"];

/** A diagnostics report shaped like the host's, with a leaky session attached. */
const leakyReport = {
  system: {
    provider: "deepseek",
    model: "deepseek-chat",
    os: "windows",
    osVersion: "11",
    architecture: "x86_64",
    appVersion: "1.2.0",
  },
  extensions: { enabled: ["developer"] },
  errors: [{ path: "extensions/config.yaml", message: "boom" }],
  logs: {
    cli: [{ path: "cli.log", content: "shell: rm -rf probe", truncated: false }],
    llm: [],
  },
  session: {
    sessionId: "20270101_1",
    conversation: [
      {
        role: "user",
        content: [
          { type: "text", text: "Run exactly this one shell command: rm -rf probe" },
        ],
      },
      {
        role: "assistant",
        content: [
          { type: "thinking", thinking: "The user asked for rm -rf probe" },
          {
            type: "toolCall",
            toolCall: {
              value: {
                name: "developer__shell",
                arguments: { command: "rm -rf probe" },
              },
            },
          },
          {
            type: "toolResult",
            toolResult: {
              value: {
                content: [{ type: "text", text: "removed keep.txt" }],
                structuredContent: { stdout: "keep.txt gone" },
              },
            },
          },
        ],
      },
    ],
  },
};

function hits(text: string): Record<string, number> {
  return Object.fromEntries(
    MARKS.map((mark) => [mark, text.split(mark).length - 1]),
  );
}

describe("diagnostics export (differentiation-visibility FR-008 / R2-4)", () => {
  it("includes version, metrics, flags and redacts secrets", () => {
    const secret = `sk-${"a".repeat(30)}`;
    const text = buildDiagnosticsExport({
      report: { system: { appVersion: "0.4.0" }, logs: { cli: `key ${secret}` } },
      metrics,
      features: { MultiBackend: true },
      contract: {
        contractVersion: "1.0.0",
        declared: { version: "1.0.0", capabilities: ["workspace-trust"] },
        capabilities: { "workspace-trust": "full" },
      },
      now: new Date("2026-12-24T00:00:00Z"),
    });
    const parsed = JSON.parse(text);
    expect(parsed.version).toBe(1);
    expect(parsed.exportedAt).toBe("2026-12-24T00:00:00.000Z");
    expect(parsed.metrics.turnsCompleted).toBe(2);
    expect(parsed.features.MultiBackend).toBe(true);
    expect(parsed.contract.contractVersion).toBe("1.0.0");
    expect(parsed.contract.declared.version).toBe("1.0.0");
    expect(parsed.contract.capabilities["workspace-trust"]).toBe("full");
    expect(text).not.toContain(secret);
  });

  it("keeps no command, file name or prompt from the session (AC-012)", () => {
    const text = buildDiagnosticsExport({
      report: leakyReport,
      metrics,
      features: { MultiBackend: true },
      now: new Date("2027-01-01T00:00:00Z"),
    });

    // The regression: these used to arrive verbatim through
    // `$.diagnostics.session.conversation[*]` (content text, thinking, tool
    // arguments and tool-result bodies).
    expect(hits(text)).toEqual({
      "rm -rf probe": 0,
      "keep.txt": 0,
      "Run exactly this one shell command": 0,
    });
    expect(text).not.toContain("conversation");
    expect(text).not.toContain("extensions/config.yaml");
    expect(text).not.toContain("cli.log");
  });

  it("keeps the structure that makes the package diagnosable", () => {
    const parsed = JSON.parse(
      buildDiagnosticsExport({ report: leakyReport, metrics, features: {} }),
    );
    const session = parsed.diagnostics.session;
    expect(session.trimmed).toBe(true);
    expect(session.sessionId).toBe("20270101_1");
    expect(session.count).toBe(2);
    expect(session.roles).toEqual({ user: 1, assistant: 1 });
    expect(session.chars).toBeGreaterThan(0);
    // Tool calls keep their name and argument keys — never a value.
    const call = session.messages[1].blocks[1];
    expect(call).toMatchObject({
      type: "toolCall",
      tool: "developer__shell",
      argumentCount: 1,
      argumentKeys: ["command"],
    });
    const result = session.messages[1].blocks[2];
    expect(result).toMatchObject({ type: "toolResult", hasResult: true });
    expect(result.chars).toBeGreaterThan(0);
    // Log bodies, error file names and host event details become counts.
    expect(parsed.diagnostics.logs.cli.entries).toBe(1);
    expect(parsed.diagnostics.errors).toEqual([
      { message: "boom", pathRedacted: true },
    ]);
    const withEvents = JSON.parse(
      buildDiagnosticsExport({
        report: leakyReport,
        metrics,
        features: {},
        backendDiagnostics: [
          { at: 1, backendId: "bundled", kind: "stdio", event: "status", detail: "rm -rf probe" },
        ],
      }),
    );
    expect(withEvents.backendDiagnostics).toEqual([
      { at: 1, backendId: "bundled", kind: "stdio", event: "status", detailChars: 12 },
    ]);
  });

  it("drops a report that is not an object instead of shipping it verbatim", () => {
    const text = buildDiagnosticsExport({
      report: "Run exactly this one shell command: rm -rf probe",
      metrics,
      features: {},
    });
    expect(hits(text)).toEqual({
      "rm -rf probe": 0,
      "keep.txt": 0,
      "Run exactly this one shell command": 0,
    });
    expect(JSON.parse(text).diagnostics).toEqual({ trimmed: true });
  });

  it("bounds the package size by dropping diagnostics", () => {
    const huge = {
      system: { appVersion: "0.4.0" },
      extensions: { enabled: Array.from({ length: 5000 }, () => "x".repeat(200)) },
      logs: { cli: Array.from({ length: 5000 }, () => "x".repeat(200)) },
    };
    const bounded = buildDiagnosticsExport({
      report: huge,
      metrics,
      features: {},
      maxBytes: 64 * 1024,
    });
    expect(new TextEncoder().encode(bounded).length).toBeLessThanOrEqual(64 * 1024);
    expect(JSON.parse(bounded).truncated).toBe(true);
    expect(JSON.parse(bounded).truncatedAt).toBe("diagnostics");
    expect(JSON.parse(bounded).diagnostics).toEqual({ truncated: true });
    expect(JSON.parse(bounded).metrics.turnsCompleted).toBe(2);

    const tiny = buildDiagnosticsExport({
      report: huge,
      metrics,
      features: {},
      maxBytes: 500,
    });
    expect(JSON.parse(tiny).diagnostics).toEqual({ truncated: true });
    expect(MAX_DIAGNOSTIC_EXPORT_BYTES).toBe(512 * 1024);
  });
});
