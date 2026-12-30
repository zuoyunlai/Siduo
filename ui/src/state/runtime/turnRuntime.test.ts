import { describe, expect, it } from "vitest";
import type { AppState } from "../store";
import { TurnRuntime } from "./turnRuntime";

function makeRuntime(initial: Partial<AppState> = {}) {
  let state = {
    running: [] as string[],
    currentId: null as string | null,
    status: "ready" as AppState["status"],
    ...initial,
  } as AppState;
  const scope = { current: "bundled" };
  const runtime = new TurnRuntime({
    get: () => state,
    set: (partial) => {
      const patch = typeof partial === "function" ? partial(state) : partial;
      state = { ...state, ...patch };
    },
    backendScope: () => scope.current,
    scopedKey: (sessionId, backendId = scope.current) =>
      `${backendId}:${sessionId}`,
  });
  return {
    runtime,
    state: () => state,
    scope,
  };
}

describe("TurnRuntime", () => {
  it("issues generations and marks only superseded tokens stale", () => {
    const { runtime } = makeRuntime();
    const first = runtime.beginTurn("b:s1");
    expect(first).toEqual({ key: "b:s1", value: 1 });
    expect(runtime.isStale(first)).toBe(false);

    const second = runtime.beginTurn("b:s1");
    expect(second.value).toBe(2);
    expect(runtime.isStale(first)).toBe(true);
    expect(runtime.isStale(second)).toBe(false);

    // A late finish of the superseded generation must not clear the new one.
    runtime.finishGeneration(first);
    expect(runtime.generation("b:s1")).toBe(2);
    runtime.finishGeneration(second);
    expect(runtime.generation("b:s1")).toBe(0);
  });

  it("bumping a generation cancels an in-flight turn's ownership", () => {
    const { runtime } = makeRuntime();
    const token = runtime.beginTurn("b:s1");
    runtime.bumpGeneration("b:s1");
    expect(runtime.isStale(token)).toBe(true);
  });

  it("projects the active backend's running sessions sorted and deduped via the set", () => {
    const { runtime, state } = makeRuntime();
    runtime.markRunning("bundled:s2");
    runtime.markRunning("bundled:s1");
    runtime.markRunning("other:s3");
    runtime.syncRunning();
    expect(state().running).toEqual(["s1", "s2"]);

    const before = state().running;
    runtime.syncRunning();
    expect(state().running).toBe(before);

    runtime.clearActive("bundled:s2");
    runtime.endTurn("bundled:s2");
    runtime.syncRunning();
    expect(state().running).toEqual(["s1"]);
  });

  it("clears only the requested backend's running/active entries", () => {
    const { runtime } = makeRuntime();
    runtime.markRunning("bundled:s1");
    runtime.markActive("bundled:s1", "run-1");
    runtime.markRunning("other:s2");
    runtime.markActive("other:s2", "run-2");

    expect(runtime.clearBackendRunning("bundled")).toEqual(["s1"]);
    expect(runtime.activeRunBySession.has("bundled:s1")).toBe(false);
    expect(runtime.runningSessions.has("bundled:s1")).toBe(false);
    expect(runtime.activeRunBySession.get("other:s2")).toBe("run-2");
    expect(runtime.runningSessionIds("other")).toEqual(["s2"]);
  });

  it("drops failure markers for the cleared backend and for a new turn", () => {
    const { runtime } = makeRuntime();
    runtime.markFailed("bundled:s1");
    runtime.markFailed("other:s2");
    expect(runtime.clearBackendRunning("bundled")).toEqual([]);
    expect(runtime.failedSessions.has("bundled:s1")).toBe(false);
    expect(runtime.failedSessions.has("other:s2")).toBe(true);

    runtime.markFailed("other:s2");
    runtime.beginTurn("other:s2");
    expect(runtime.failedSessions.has("other:s2")).toBe(false);
  });

  it("forgets all runtime state for a deleted session without touching others", () => {
    const { runtime } = makeRuntime();
    runtime.beginTurn("bundled:s1");
    runtime.markRunning("bundled:s1");
    runtime.markActive("bundled:s1", "run-1");
    runtime.markFailed("bundled:s1");
    runtime.markFailed("bundled:s2");
    runtime.markRunning("bundled:s2");

    runtime.forgetSession("bundled:s1");

    expect(runtime.promptGenerations.has("bundled:s1")).toBe(false);
    expect(runtime.activeRunBySession.has("bundled:s1")).toBe(false);
    expect(runtime.runningSessions.has("bundled:s1")).toBe(false);
    expect(runtime.failedSessions.has("bundled:s1")).toBe(false);
    expect(runtime.failedSessions.has("bundled:s2")).toBe(true);
    expect(runtime.runningSessions.has("bundled:s2")).toBe(true);
  });

  it("treats a current streaming session and active runs as busy", () => {
    const { runtime, state } = makeRuntime({
      currentId: "s1",
      status: "streaming",
    });
    expect(runtime.isIdleSession("s1")).toBe(false);
    state().status = "ready";
    expect(runtime.isIdleSession("s1")).toBe(true);
    runtime.markActive("bundled:s1", "run-1");
    expect(runtime.isIdleSession("s1")).toBe(false);
    // Another backend's active run does not make the bundled session busy.
    runtime.markActive("other:s2", "run-2");
    expect(runtime.isIdleSession("s2", "other")).toBe(false);
    expect(runtime.isIdleSession("s2", "bundled")).toBe(true);
    runtime.clearActive("bundled:s1");
    expect(runtime.isIdleSession("s1")).toBe(true);
  });
});
