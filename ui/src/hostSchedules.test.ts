import { afterEach, describe, expect, it, vi } from "vitest";

const { invokeMock, tauriRef } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  tauriRef: { current: true },
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => tauriRef.current,
}));

import {
  deleteHostSchedule,
  describeHostScheduleKind,
  hostSchedulesAvailable,
  listHostSchedules,
  runDueHostSchedule,
  runHostScheduleNow,
  saveHostSchedule,
  schedulesPageDisabled,
  setHostSchedulePaused,
  type HostSchedule,
} from "./hostSchedules";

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

describe("host schedule wrappers", () => {
  afterEach(() => {
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  it("reports Host availability and gates the page honestly", () => {
    expect(hostSchedulesAvailable()).toBe(true);
    tauriRef.current = false;
    expect(hostSchedulesAvailable()).toBe(false);
    expect(schedulesPageDisabled("off", true)).toBe(false);
    expect(schedulesPageDisabled("off", false)).toBe(true);
    expect(schedulesPageDisabled("unknown", false)).toBe(false);
  });

  it("forwards every Host command with the documented arguments", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "host_schedule_list") return [plan];
      if (command === "host_schedule_save") return { id: "daily-check", message: "ok" };
      if (command === "host_schedule_delete") return true;
      if (command === "host_schedule_run_now") return plan;
      return undefined;
    });

    await expect(listHostSchedules()).resolves.toEqual([plan]);
    const saved = await saveHostSchedule({
      name: plan.name,
      prompt: plan.prompt,
      workspace: plan.workspace,
      backendId: plan.backendId,
      kind: plan.kind,
    });
    expect(saved.id).toBe("daily-check");
    expect(invokeMock).toHaveBeenCalledWith("host_schedule_save", {
      name: plan.name,
      prompt: plan.prompt,
      workspace: plan.workspace,
      backendId: "codex",
      kind: { type: "daily", time: "08:30" },
      id: null,
    });
    await expect(deleteHostSchedule("daily-check")).resolves.toBe(true);
    await setHostSchedulePaused("daily-check", true);
    expect(invokeMock).toHaveBeenCalledWith("host_schedule_set_paused", {
      id: "daily-check",
      paused: true,
    });
    await expect(runHostScheduleNow("daily-check")).resolves.toEqual(plan);
  });

  it("describes both cadence kinds", () => {
    const t = (key: string, vars?: Record<string, string | number>) =>
      vars ? `${key}:${JSON.stringify(vars)}` : key;
    expect(describeHostScheduleKind({ type: "interval", minutes: 30 }, t)).toContain(
      "30",
    );
    expect(describeHostScheduleKind({ type: "daily", time: "08:30" }, t)).toContain(
      "08:30",
    );
  });

  it("runs a due plan on its backend and sends the prompt", async () => {
    const newSession = vi.fn(async () => undefined);
    const send = vi.fn(async () => undefined);

    await runDueHostSchedule(plan, {
      workspace: "G:\\work",
      newSession,
      send,
    });

    expect(newSession).toHaveBeenCalledWith(undefined, undefined, "codex");
    expect(send).toHaveBeenCalledWith("检查今天的改动");
  });

  it("refuses to run a plan that targets another workspace", async () => {
    const newSession = vi.fn(async () => undefined);
    const send = vi.fn(async () => undefined);

    await expect(
      runDueHostSchedule(plan, {
        workspace: "G:\\other",
        newSession,
        send,
      }),
    ).rejects.toThrow(/工作区/);
    expect(newSession).not.toHaveBeenCalled();
    expect(send).not.toHaveBeenCalled();
  });
});
