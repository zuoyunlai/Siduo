import { afterEach, describe, expect, it, vi } from "vitest";
import { renderHook, waitFor } from "@testing-library/react";

const { invokeMock, tauriRef } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  tauriRef: { current: true },
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => tauriRef.current,
}));

import { useHostScheduleListener } from "./useHostScheduleListener";
import { useAppStore } from "../state/store";
import type { HostSchedule } from "../hostSchedules";

const listeners: Array<(event: { payload: HostSchedule[] }) => void> = [];

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    async (
      _name: string,
      handler: (event: { payload: HostSchedule[] }) => void,
    ) => {
      listeners.push(handler);
      return () => undefined;
    },
  ),
}));

const plan: HostSchedule = {
  id: "daily-check",
  name: "每日检查",
  prompt: "检查今天的改动",
  workspace: "G:\\work",
  backendId: "codex",
  kind: { type: "daily", time: "08:30" },
  paused: false,
  createdAt: 1_000,
  lastRunAt: null,
  lastRunDay: null,
  claimId: "claim-1",
  claimedAt: 1_300,
};

function mockHostStore(workspace: string, order: string[] = []) {
  const newSession = vi.fn(async () => {
    order.push("newSession");
    return undefined;
  });
  const send = vi.fn(async () => {
    order.push("send");
    return undefined;
  });
  useAppStore.setState({
    workspace,
    newSession: newSession as never,
    send: send as never,
    error: null,
  } as never);
  return { newSession, send };
}

describe("useHostScheduleListener", () => {
  afterEach(() => {
    listeners.length = 0;
    invokeMock.mockReset();
    tauriRef.current = true;
    useAppStore.setState({ error: null } as never);
  });

  it("executes a due plan and confirms its claim afterwards", async () => {
    const order: string[] = [];
    invokeMock.mockImplementation(async (command: string) => {
      order.push(command);
      return true;
    });
    const { newSession, send } = mockHostStore("G:\\work", order);

    const { unmount } = renderHook(() => useHostScheduleListener());
    await waitFor(() => expect(listeners.length).toBeGreaterThan(0));

    listeners[0]({ payload: [plan] });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("host_schedule_confirm_run", {
        id: "daily-check",
        claimId: "claim-1",
      }),
    );
    expect(newSession).toHaveBeenCalledWith(undefined, undefined, "codex");
    expect(send).toHaveBeenCalledWith("检查今天的改动");
    expect(order).toEqual(["newSession", "send", "host_schedule_confirm_run"]);
    expect(invokeMock).not.toHaveBeenCalledWith(
      "host_schedule_release_run",
      expect.anything(),
    );
    unmount();
  });

  it("releases the claim and surfaces a failed run in the store error slot", async () => {
    const order: string[] = [];
    invokeMock.mockImplementation(async (command: string) => {
      order.push(command);
      return true;
    });
    mockHostStore("G:\\other", order);

    const { unmount } = renderHook(() => useHostScheduleListener());
    await waitFor(() => expect(listeners.length).toBeGreaterThan(0));

    listeners[0]({ payload: [plan] });
    await waitFor(() => expect(useAppStore.getState().error).toMatch(/工作区/));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("host_schedule_release_run", {
        id: "daily-check",
        claimId: "claim-1",
      }),
    );
    expect(order).toEqual(["host_schedule_release_run"]);
    expect(invokeMock).not.toHaveBeenCalledWith(
      "host_schedule_confirm_run",
      expect.anything(),
    );
    unmount();
  });

  it("skips confirm and release when a legacy plan has no claim id", async () => {
    const { newSession, send } = mockHostStore("G:\\work");
    const legacy: HostSchedule = { ...plan, claimId: undefined, claimedAt: undefined };

    const { unmount } = renderHook(() => useHostScheduleListener());
    await waitFor(() => expect(listeners.length).toBeGreaterThan(0));

    listeners[0]({ payload: [legacy] });
    await waitFor(() =>
      expect(newSession).toHaveBeenCalledWith(undefined, undefined, "codex"),
    );
    expect(send).toHaveBeenCalledWith("检查今天的改动");
    // Give the confirmation branch a chance to run before asserting silence.
    await Promise.resolve();
    expect(invokeMock).not.toHaveBeenCalled();
    unmount();
  });

  it("skips release when a legacy plan fails without a claim id", async () => {
    mockHostStore("G:\\other");
    const legacy: HostSchedule = { ...plan, claimId: undefined, claimedAt: undefined };

    const { unmount } = renderHook(() => useHostScheduleListener());
    await waitFor(() => expect(listeners.length).toBeGreaterThan(0));

    listeners[0]({ payload: [legacy] });
    await waitFor(() => expect(useAppStore.getState().error).toMatch(/工作区/));
    expect(invokeMock).not.toHaveBeenCalled();
    unmount();
  });

  it("executes a run_now claimed plan dispatched through the same event", async () => {
    const order: string[] = [];
    invokeMock.mockImplementation(async (command: string) => {
      order.push(command);
      return true;
    });
    const { newSession, send } = mockHostStore("G:\\work", order);
    const manual: HostSchedule = {
      ...plan,
      id: "manual-run",
      name: "手动计划",
      claimId: "claim-manual",
      claimedAt: 1_400,
    };

    const { unmount } = renderHook(() => useHostScheduleListener());
    await waitFor(() => expect(listeners.length).toBeGreaterThan(0));

    listeners[0]({ payload: [manual] });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("host_schedule_confirm_run", {
        id: "manual-run",
        claimId: "claim-manual",
      }),
    );
    expect(newSession).toHaveBeenCalledWith(undefined, undefined, "codex");
    expect(send).toHaveBeenCalledWith("检查今天的改动");
    expect(order).toEqual(["newSession", "send", "host_schedule_confirm_run"]);
    unmount();
  });

  it("does not subscribe outside Tauri", async () => {
    tauriRef.current = false;
    renderHook(() => useHostScheduleListener());
    await Promise.resolve();
    expect(listeners.length).toBe(0);
  });
});
