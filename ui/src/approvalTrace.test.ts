import { afterEach, describe, expect, it } from "vitest";
import {
  approvalTraceForSession,
  clearApprovalTrace,
  MAX_APPROVAL_TRACE_ENTRIES,
  recordApprovalTrace,
} from "./approvalTrace";

afterEach(() => {
  clearApprovalTrace();
});

describe("approvalTrace", () => {
  it("filters by session and backend and keeps metadata only", () => {
    recordApprovalTrace({
      sessionId: "s1",
      backendId: "bundled",
      title: "Shell: npm test",
      optionKind: "allow_once",
      decision: "allowed",
      at: "2026-12-26T00:00:00Z",
    });
    recordApprovalTrace({
      sessionId: "s1",
      backendId: "other",
      title: "Shell: git push",
      optionKind: "reject_once",
      decision: "rejected",
    });
    recordApprovalTrace({
      sessionId: "s2",
      backendId: "bundled",
      title: "Write file",
      decision: "cancelled",
    });

    const entries = approvalTraceForSession("s1", "bundled");

    expect(entries).toHaveLength(1);
    expect(entries[0]).toMatchObject({
      title: "Shell: npm test",
      decision: "allowed",
      optionKind: "allow_once",
      at: "2026-12-26T00:00:00Z",
    });
    expect(Object.keys(entries[0]).sort()).toEqual([
      "at",
      "backendId",
      "decision",
      "optionKind",
      "sessionId",
      "title",
    ]);
  });

  it("drops the oldest entries beyond the cap", () => {
    for (let index = 0; index < MAX_APPROVAL_TRACE_ENTRIES + 5; index += 1) {
      recordApprovalTrace({
        sessionId: "s1",
        backendId: "bundled",
        title: `call ${index}`,
        decision: "allowed",
      });
    }

    const entries = approvalTraceForSession("s1", "bundled");

    expect(entries).toHaveLength(MAX_APPROVAL_TRACE_ENTRIES);
    expect(entries[0].title).toBe("call 5");
    expect(entries[entries.length - 1].title).toBe(
      `call ${MAX_APPROVAL_TRACE_ENTRIES + 4}`,
    );
  });
});
