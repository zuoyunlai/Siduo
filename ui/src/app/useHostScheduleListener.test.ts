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
};

describe("useHostScheduleListener", () => {
  afterEach(() => {
    listeners.length = 0;
    invokeMock.mockReset();
    tauriRef.current = true;
    useAppStore.setState({ error: null } as never);
  });

  it("executes a due plan through the session machinery", async () => {
    const newSession = vi.fn(async () => undefined);
    const send = vi.fn(async () => undefined);
    useAppStore.setState({
      workspace: "G:\\work",
      newSession: newSession as never,
      send: send as never,
    } as never);

    const { unmount } = renderHook(() => useHostScheduleListener());
    await waitFor(() => expect(listeners.length).toBeGreaterThan(0));

    listeners[0]({ payload: [plan] });
    await waitFor(() =>
      expect(newSession).toHaveBeenCalledWith(undefined, undefined, "codex"),
    );
    expect(send).toHaveBeenCalledWith("检查今天的改动");
    unmount();
  });

  it("surfaces a failed run in the store error slot", async () => {
    useAppStore.setState({
      workspace: "G:\\other",
      newSession: vi.fn(async () => undefined) as never,
      send: vi.fn(async () => undefined) as never,
      error: null,
    } as never);

    const { unmount } = renderHook(() => useHostScheduleListener());
    await waitFor(() => expect(listeners.length).toBeGreaterThan(0));

    listeners[0]({ payload: [plan] });
    await waitFor(() => expect(useAppStore.getState().error).toMatch(/工作区/));
    unmount();
  });

  it("does not subscribe outside Tauri", async () => {
    tauriRef.current = false;
    renderHook(() => useHostScheduleListener());
    await Promise.resolve();
    expect(listeners.length).toBe(0);
  });
});
