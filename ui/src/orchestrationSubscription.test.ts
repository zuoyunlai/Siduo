import { describe, expect, it } from "vitest";
import {
  EMPTY_ORCHESTRATION,
  fetchOrchestrationUpdate,
  isOrchestrationChanges,
  mergeOrchestrationChanges,
} from "./orchestrationSubscription";
import type { OrchestrationFile } from "./delegationRuntime";

describe("orchestrationSubscription", () => {
  it("merges delta entities by id and advances the revision", () => {
    const current: OrchestrationFile = {
      revision: 4,
      tasks: [
        { taskId: "t1", status: "dispatched", spec: "old" },
        { taskId: "t2", status: "pending", spec: "keep" },
      ],
      dispatches: [{ dispatchId: "d1", taskId: "t1", backendId: "goose", threadId: "c1", attempt: 1 }],
      messages: [{ messageId: "m1", kind: "ask", body: "old" }],
      gates: [{ gateId: "g1", taskId: "t1", question: "old", options: [] }],
    };
    const merged = mergeOrchestrationChanges(current, {
      revision: 7,
      reset: false,
      tasks: [
        { taskId: "t1", status: "completed", spec: "new" },
        { taskId: "t3", status: "pending", spec: "added" },
      ],
      dispatches: [{ dispatchId: "d2", taskId: "t1", backendId: "goose", threadId: "c1", attempt: 2 }],
      messages: [{ messageId: "m1", kind: "ask", body: "new" }],
      gates: [],
    });
    expect(merged.revision).toBe(7);
    expect(merged.tasks.map((task) => task.taskId)).toEqual(["t1", "t2", "t3"]);
    expect(merged.tasks[0]).toMatchObject({ status: "completed", spec: "new" });
    expect(merged.tasks[1]).toMatchObject({ status: "pending", spec: "keep" });
    expect(merged.dispatches.map((item) => item.dispatchId)).toEqual(["d1", "d2"]);
    expect(merged.messages).toEqual([{ messageId: "m1", kind: "ask", body: "new" }]);
    expect(merged.gates).toHaveLength(1);
  });

  it("replaces everything when a reset snapshot arrives", () => {
    const current: OrchestrationFile = {
      revision: 3,
      tasks: [{ taskId: "old", status: "failed" }],
      dispatches: [{ dispatchId: "d1", taskId: "old", backendId: "goose", threadId: "c1", attempt: 1 }],
      messages: [],
      gates: [],
    };
    const merged = mergeOrchestrationChanges(current, {
      revision: 9,
      reset: true,
      tasks: [{ taskId: "fresh", status: "pending" }],
      dispatches: [],
      messages: [],
      gates: [],
    });
    expect(merged.revision).toBe(9);
    expect(merged.tasks).toEqual([{ taskId: "fresh", status: "pending" }]);
    expect(merged.dispatches).toEqual([]);
  });

  it("adopts prunedAtRevision from a reset payload and never lowers it on deltas", () => {
    const current: OrchestrationFile = {
      ...EMPTY_ORCHESTRATION,
      revision: 3,
      prunedAtRevision: 1,
      tasks: [{ taskId: "old", status: "failed" }],
    };
    const reset = mergeOrchestrationChanges(current, {
      revision: 9,
      prunedAtRevision: 8,
      reset: true,
      tasks: [],
      dispatches: [],
      messages: [],
      gates: [],
    });
    expect(reset.revision).toBe(9);
    expect(reset.prunedAtRevision).toBe(8);

    const delta = mergeOrchestrationChanges(
      { ...reset, revision: 9 },
      { revision: 11, prunedAtRevision: 10, reset: false, tasks: [] },
    );
    expect(delta.revision).toBe(11);
    expect(delta.prunedAtRevision).toBe(10);

    const older = mergeOrchestrationChanges(delta, {
      revision: 12,
      prunedAtRevision: 2,
      reset: false,
      tasks: [],
    });
    expect(older.prunedAtRevision).toBe(10);
  });

  it("keeps the old revision for an empty delta and recognises payload shapes", () => {
    const merged = mergeOrchestrationChanges(
      { ...EMPTY_ORCHESTRATION, revision: 5 },
      { revision: 5, reset: false },
    );
    expect(merged.revision).toBe(5);
    expect(merged.tasks).toEqual([]);
    expect(isOrchestrationChanges({ revision: 1, reset: false })).toBe(true);
    expect(isOrchestrationChanges({ tasks: [] })).toBe(false);
  });

  it("loads a snapshot first, then changes since the revision, falling back on errors", async () => {
    let listCalls = 0;
    let changeCalls = 0;
    const list = async () => {
      listCalls += 1;
      return {
        revision: 5,
        tasks: [{ taskId: "t1", status: "dispatched" }],
        dispatches: [],
        messages: [],
        gates: [],
      } satisfies OrchestrationFile;
    };
    const first = await fetchOrchestrationUpdate(
      EMPTY_ORCHESTRATION,
      list,
      async () => {
        changeCalls += 1;
        return { revision: 5, reset: false };
      },
    );
    expect(listCalls).toBe(1);
    expect(changeCalls).toBe(0);
    expect(first.revision).toBe(5);

    const second = await fetchOrchestrationUpdate(first, list, async (since) => {
      changeCalls += 1;
      expect(since).toBe(5);
      return {
        revision: 6,
        reset: false,
        tasks: [{ taskId: "t1", status: "completed" }],
      };
    });
    expect(listCalls).toBe(1);
    expect(changeCalls).toBe(1);
    expect(second.revision).toBe(6);
    expect(second.tasks[0].status).toBe("completed");

    const fallback = await fetchOrchestrationUpdate(second, list, async () => {
      throw new Error("older backend");
    });
    expect(listCalls).toBe(2);
    expect(fallback.tasks).toHaveLength(1);
  });
});
