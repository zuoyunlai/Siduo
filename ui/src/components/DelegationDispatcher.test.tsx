import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { DelegationDispatcher } from "./DelegationDispatcher";
import { useAppStore } from "../state/store";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  isTauri: vi.fn(() => true),
}));

let originalWakes: ReturnType<
  typeof useAppStore.getState
>["deliverDelegationWakes"];
let originalDispatches: ReturnType<
  typeof useAppStore.getState
>["deliverDelegationDispatches"];
let originalSetDelegationState: ReturnType<
  typeof useAppStore.getState
>["setDelegationState"];
let originalSetDelegatedSessions: ReturnType<
  typeof useAppStore.getState
>["setDelegatedSessions"];

beforeEach(() => {
  const state = useAppStore.getState();
  originalWakes = state.deliverDelegationWakes;
  originalDispatches = state.deliverDelegationDispatches;
  originalSetDelegationState = state.setDelegationState;
  originalSetDelegatedSessions = state.setDelegatedSessions;
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(invoke).mockReset();
});

afterEach(() => {
  cleanup();
  useAppStore.setState({
    deliverDelegationWakes: originalWakes,
    deliverDelegationDispatches: originalDispatches,
    setDelegationState: originalSetDelegationState,
    setDelegatedSessions: originalSetDelegatedSessions,
    delegationAsks: [],
    delegationGates: [],
    delegatedSessions: {},
  });
  vi.clearAllMocks();
});

describe("DelegationDispatcher", () => {
  it("delivers wakes and dispatches without any open thread or dock", async () => {
    const wakes = vi.fn(async (..._args: unknown[]) => {});
    const dispatches = vi.fn(async (..._args: unknown[]) => {});
    useAppStore.setState({
      deliverDelegationWakes: wakes,
      deliverDelegationDispatches: dispatches,
    });
    const threads = [
      {
        threadId: "p1",
        backendId: "alpha",
        acpSessionId: "parent-session",
        workspace: "C:\\work",
        workspaceScope: "local",
        hostId: "local",
        title: "Parent",
        relation: "main",
        createdAt: "1",
        updatedAt: "1",
      },
      {
        threadId: "c1",
        backendId: "beta",
        acpSessionId: "child-session",
        workspace: "C:\\work",
        workspaceScope: "local",
        hostId: "beta",
        title: "Child",
        relation: "delegated",
        parentThreadId: "p1",
        createdAt: "1",
        updatedAt: "1",
      },
    ];
    const tasks = [
      {
        taskId: "t1",
        parentThreadId: "p1",
        status: "dispatched",
        spec: "do work",
        currentDispatchId: "d1",
      },
    ];
    const dispatchesList = [
      {
        dispatchId: "d1",
        taskId: "t1",
        backendId: "beta",
        threadId: "c1",
        attempt: 1,
        deliveryState: "pending",
      },
    ];
    vi.mocked(invoke).mockImplementation(async (command: string) => {
      if (command === "thread_list") return { version: 1, threads };
      if (command === "orchestration_list") {
        return {
          tasks,
          dispatches: dispatchesList,
          messages: [
            { messageId: "ask-1", kind: "ask", body: "question" },
            {
              messageId: "w1",
              parentThreadId: "p1",
              kind: "wake",
              body: "done",
              deliveryState: "pending",
            },
            {
              messageId: "m1",
              parentThreadId: "p1",
              kind: "thread_send",
              body: "hello",
              deliveryState: "pending",
            },
            {
              messageId: "i1",
              parentThreadId: "p1",
              kind: "thread_interrupt",
              body: "stop",
              deliveryState: "pending",
            },
          ],
          gates: [],
        };
      }
      return undefined;
    });

    render(<DelegationDispatcher />);

    await waitFor(() => expect(wakes).toHaveBeenCalledTimes(1));
    expect(
      (wakes.mock.calls[0][0] as Array<{ messageId: string }>).map(
        (message) => message.messageId,
      ),
    ).toEqual(["w1", "m1", "i1"]);
    expect(wakes.mock.calls[0][1]).toMatchObject([
      { threadId: "p1", acpSessionId: "parent-session" },
      { threadId: "c1", acpSessionId: "child-session" },
    ]);
    expect(dispatches).toHaveBeenCalledWith(tasks, dispatchesList, threads);
    expect(useAppStore.getState().delegatedSessions).toEqual({
      "beta:child-session": "Child",
    });
    expect(useAppStore.getState().delegationAsks).toEqual([
      {
        messageId: "ask-1",
        taskId: undefined,
        dispatchId: undefined,
        threadId: undefined,
        body: "question",
        answer: undefined,
        answeredBy: undefined,
      },
    ]);
  });

  it("does nothing outside Tauri", async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    render(<DelegationDispatcher />);
    await Promise.resolve();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("gates unchanged writes and uses a 10s fallback poll (C3)", async () => {
    vi.useFakeTimers();
    try {
      const setState = vi.fn((asks, gates) =>
        originalSetDelegationState(asks, gates),
      );
      const setSessions = vi.fn((sessions) =>
        originalSetDelegatedSessions(sessions),
      );
      useAppStore.setState({
        deliverDelegationWakes: vi.fn(async () => {}),
        deliverDelegationDispatches: vi.fn(async () => {}),
        setDelegationState: setState,
        setDelegatedSessions: setSessions,
        delegatedSessions: {},
        // Seed a stale value so the first load writes once and a second
        // unchanged poll is gated.
        delegationAsks: [{ messageId: "stale", body: "stale" }],
        delegationGates: [],
      });
      const threads = [
        {
          threadId: "c1",
          backendId: "beta",
          acpSessionId: "child-session",
          workspace: "C:\\work",
          workspaceScope: "local",
          hostId: "beta",
          title: "Child",
          relation: "delegated",
          parentThreadId: "p1",
          createdAt: "1",
          updatedAt: "1",
        },
      ];
      vi.mocked(invoke).mockImplementation(async (command: string) => {
        if (command === "thread_list") return { version: 1, threads };
        if (command === "orchestration_list") {
          return { tasks: [], dispatches: [], messages: [], gates: [] };
        }
        return undefined;
      });
      render(<DelegationDispatcher />);
      await vi.advanceTimersByTimeAsync(0);
      expect(setSessions).toHaveBeenCalledTimes(1);
      expect(setState).toHaveBeenCalledTimes(1);
      const sessionsRef = useAppStore.getState().delegatedSessions;
      const asksRef = useAppStore.getState().delegationAsks;
      const gatesRef = useAppStore.getState().delegationGates;
      const listCalls = () =>
        vi
          .mocked(invoke)
          .mock.calls.filter(([command]) => command === "orchestration_list")
          .length;
      const initial = listCalls();
      expect(initial).toBeGreaterThanOrEqual(1);
      // The old 3s poll no longer fires.
      await vi.advanceTimersByTimeAsync(3000);
      expect(listCalls()).toBe(initial);
      // At 10s the fallback poll runs, but unchanged values do not write.
      await vi.advanceTimersByTimeAsync(7000);
      expect(listCalls()).toBe(initial + 1);
      expect(setSessions).toHaveBeenCalledTimes(1);
      expect(setState).toHaveBeenCalledTimes(1);
      expect(useAppStore.getState().delegatedSessions).toBe(sessionsRef);
      expect(useAppStore.getState().delegationAsks).toBe(asksRef);
      expect(useAppStore.getState().delegationGates).toBe(gatesRef);
    } finally {
      vi.useRealTimers();
    }
  });
});
