import { afterEach, describe, expect, it } from "vitest";
import { collectAcceptanceEvidence } from "./acceptance";
import type { TranscriptItem } from "./acp/transcript";
import { clearApprovalTrace, recordApprovalTrace } from "./approvalTrace";

const items: TranscriptItem[] = [
  { kind: "user", id: "u1", text: "fix the bug" },
  {
    kind: "tool",
    id: "t1",
    toolCallId: "call-1",
    title: "Shell: npm test -- --run",
    status: "completed",
    output: "secret tool output body",
    outcome: { code: "ok", retryable: false },
    toolKind: "execute",
    rawInput: { secret: "raw-input-secret" },
  },
  {
    kind: "tool",
    id: "t2",
    toolCallId: "call-2",
    title: "Write file",
    status: "failed",
    output: "another secret",
  },
  { kind: "assistant", id: "a1", text: "done" },
  { kind: "error", id: "e1", text: "boom" },
];

afterEach(() => {
  clearApprovalTrace();
});

describe("collectAcceptanceEvidence", () => {
  it("maps tool metadata without carrying output or raw inputs", () => {
    const evidence = collectAcceptanceEvidence(
      {
        items,
        configOptions: [
          { id: "model", currentValue: "deepseek-chat", options: [] },
        ],
        currentId: "s1",
        backendStatus: { activeId: "bundled" },
        usageBySession: {
          s1: {
            session: {
              input: 10,
              output: 20,
              total: 30,
              cost: 0.5,
              costKnown: true,
            },
          },
        },
      },
      new Date("2026-12-26T00:00:00.000Z"),
    );

    expect(evidence.backendId).toBe("bundled");
    expect(evidence.model).toBe("deepseek-chat");
    expect(evidence.sessionId).toBe("s1");
    expect(evidence.generatedAt).toBe("2026-12-26T00:00:00.000Z");
    expect(evidence.tools).toEqual([
      {
        title: "Shell: npm test -- --run",
        status: "completed",
        toolKind: "execute",
        outcomeCode: "ok",
        retryable: false,
      },
      { title: "Write file", status: "failed" },
    ]);
    const serialized = JSON.stringify(evidence);
    expect(serialized).not.toContain("secret tool output body");
    expect(serialized).not.toContain("another secret");
    expect(serialized).not.toContain("raw-input-secret");
    expect(serialized).not.toContain("rawInput");
    expect(evidence.usage).toEqual({
      inputTokens: 10,
      outputTokens: 20,
      totalTokens: 30,
      cost: 0.5,
      costKnown: true,
    });
  });

  it("falls back to the bundled backend and filters approvals by session and backend", () => {
    recordApprovalTrace({
      sessionId: "s1",
      backendId: "bundled",
      title: "Shell: cargo test",
      decision: "allowed",
      optionKind: "allow_once",
      at: "2026-12-26T00:00:00Z",
    });
    recordApprovalTrace({
      sessionId: "s1",
      backendId: "other",
      title: "Shell: git push",
      decision: "rejected",
    });

    const evidence = collectAcceptanceEvidence(
      {
        items: [],
        configOptions: null,
        currentId: "s1",
        backendStatus: null,
        usageBySession: {},
      },
      new Date("2026-12-26T00:00:00.000Z"),
    );

    expect(evidence.backendId).toBe("bundled");
    expect(evidence.model).toBeUndefined();
    expect(evidence.usage).toBeUndefined();
    expect(evidence.approvals).toEqual([
      {
        title: "Shell: cargo test",
        decision: "allowed",
        optionKind: "allow_once",
        at: "2026-12-26T00:00:00Z",
      },
    ]);
  });

  it("returns no approvals without a current session", () => {
    recordApprovalTrace({
      sessionId: "s1",
      backendId: "bundled",
      title: "Shell: cargo test",
      decision: "allowed",
    });

    const evidence = collectAcceptanceEvidence({
      items: [],
      configOptions: null,
      currentId: null,
      backendStatus: { activeId: "bundled" },
      usageBySession: {},
    });

    expect(evidence.approvals).toEqual([]);
    expect(evidence.sessionId).toBeUndefined();
  });
});
