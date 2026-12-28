import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";

const { storeState, tauriRef, invokeMock, capState } = vi.hoisted(() => ({
  storeState: {
    listSchedules: vi.fn(),
    createSchedule: vi.fn(),
    updateSchedule: vi.fn(),
    deleteSchedule: vi.fn(),
    pauseSchedule: vi.fn(),
    unpauseSchedule: vi.fn(),
    runScheduleNow: vi.fn(),
    listScheduleSessions: vi.fn(),
    workspace: "G:\\work",
  },
  tauriRef: { current: false },
  invokeMock: vi.fn(),
  capState: { schedules: "unknown" as "off" | "on" | "unknown" },
}));

vi.mock("../../state/store", () => {
  const useAppStore = (selector: (state: typeof storeState) => unknown) =>
    selector(storeState);
  useAppStore.getState = () => storeState;
  return { useAppStore };
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => tauriRef.current,
}));

vi.mock("../../backendCapabilities", () => ({
  useCapability: () => capState.schedules,
}));

import { ScheduleSettings } from "./ScheduleSettings";

const job = {
  id: "每日代码巡检",
  source: "每日代码巡检.yaml",
  cron: "0 9 * * *",
  lastRun: null,
  currentlyRunning: false,
  paused: false,
};

describe("ScheduleSettings", () => {
  beforeEach(() => {
    tauriRef.current = false;
    invokeMock.mockReset();
    invokeMock.mockResolvedValue([]);
    capState.schedules = "unknown";
    for (const fn of Object.values(storeState)) {
      if (typeof (fn as { mockReset?: unknown }).mockReset === "function") {
        (fn as ReturnType<typeof vi.fn>).mockReset();
      }
    }
    storeState.listSchedules.mockResolvedValue([job]);
    storeState.createSchedule.mockResolvedValue(undefined);
    storeState.updateSchedule.mockResolvedValue(undefined);
    storeState.deleteSchedule.mockResolvedValue(undefined);
    storeState.pauseSchedule.mockResolvedValue(undefined);
    storeState.unpauseSchedule.mockResolvedValue(undefined);
    storeState.runScheduleNow.mockResolvedValue({ status: "completed" });
    storeState.listScheduleSessions.mockResolvedValue([]);
  });

  afterEach(cleanup);

  it("manages Host schedules when goose scheduling is unsupported", async () => {
    tauriRef.current = true;
    capState.schedules = "off";
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "host_schedule_list") {
        return [
          {
            id: "daily-check",
            name: "每日检查",
            prompt: "检查改动",
            workspace: "G:\\work",
            kind: { type: "daily", time: "08:30" },
            paused: false,
            createdAt: 1_000,
          },
        ];
      }
      if (command === "host_schedule_save") {
        return { id: "new-plan", message: "已保存" };
      }
      return undefined;
    });
    render(<ScheduleSettings />);

    expect(await screen.findByText("每日检查")).toBeInTheDocument();
    expect(screen.queryByText("当前后端不支持该功能")).not.toBeInTheDocument();
    expect(storeState.listSchedules).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText("计划名称"), {
      target: { value: "新计划" },
    });
    fireEvent.change(screen.getByLabelText("提示词"), {
      target: { value: "做点事" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存 Host 计划" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("host_schedule_save", {
        name: "新计划",
        prompt: "做点事",
        workspace: "G:\\work",
        backendId: null,
        kind: { type: "interval", minutes: 30 },
        id: null,
      }),
    );
  });

  it("lists scheduled jobs with their cron and status", async () => {
    render(<ScheduleSettings />);

    expect(await screen.findByText("每日代码巡检")).toBeInTheDocument();
    expect(screen.getByText("0 9 * * *")).toBeInTheDocument();
    expect(screen.getByText("每天 09:00")).toBeInTheDocument();
    expect(screen.getByText(/上次运行：从未运行/)).toBeInTheDocument();
  });

  it("filters scheduled jobs by name", async () => {
    storeState.listSchedules.mockResolvedValue([
      job,
      { ...job, id: "夜间构建", cron: "0 22 * * *" },
    ]);
    render(<ScheduleSettings />);
    await screen.findByText("每日代码巡检");
    expect(screen.getByText("2 个任务")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("搜索定时任务"), {
      target: { value: "夜间" },
    });

    expect(screen.getByText("夜间构建")).toBeInTheDocument();
    expect(screen.queryByText("每日代码巡检")).not.toBeInTheDocument();
    expect(screen.getByText("1 个任务")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("搜索定时任务"), {
      target: { value: "不存在" },
    });
    expect(screen.getByText("没有匹配的定时任务")).toBeInTheDocument();
  });

  it("creates a job from its name, prompt, and cron", async () => {
    render(<ScheduleSettings />);
    await screen.findByText("每日代码巡检");

    fireEvent.change(screen.getByLabelText("任务名称"), {
      target: { value: "夜间构建" },
    });
    fireEvent.change(screen.getByLabelText("任务提示词"), {
      target: { value: "检查构建失败并总结原因" },
    });
    fireEvent.change(screen.getByLabelText("执行频率"), {
      target: { value: "0 22 * * *" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建定时任务" }));

    await waitFor(() =>
      expect(storeState.createSchedule).toHaveBeenCalledWith({
        id: "夜间构建",
        prompt: "检查构建失败并总结原因",
        cron: "0 22 * * *",
      }),
    );
    expect(await screen.findByText("已创建定时任务“夜间构建”")).toBeInTheDocument();
  });

  it("rejects invalid names before calling the backend", async () => {
    render(<ScheduleSettings />);
    await screen.findByText("每日代码巡检");

    fireEvent.change(screen.getByLabelText("任务名称"), {
      target: { value: "a/b" },
    });
    fireEvent.change(screen.getByLabelText("任务提示词"), {
      target: { value: "检查构建" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建定时任务" }));

    expect(await screen.findByText(/不能包含/)).toBeInTheDocument();
    expect(storeState.createSchedule).not.toHaveBeenCalled();
  });

  it("updates a job's cron expression", async () => {
    render(<ScheduleSettings />);
    await screen.findByText("每日代码巡检");

    fireEvent.click(
      screen.getByRole("button", { name: "修改频率 每日代码巡检" }),
    );
    fireEvent.change(screen.getByLabelText("新的 CRON 表达式"), {
      target: { value: "0 22 * * *" },
    });
    fireEvent.click(
      screen.getByRole("button", { name: "保存频率 每日代码巡检" }),
    );

    await waitFor(() =>
      expect(storeState.updateSchedule).toHaveBeenCalledWith(
        "每日代码巡检",
        "0 22 * * *",
      ),
    );
    expect(
      await screen.findByText("已更新定时任务“每日代码巡检”的执行频率"),
    ).toBeInTheDocument();
  });

  it("pauses and resumes a job", async () => {
    storeState.listSchedules.mockResolvedValue([{ ...job, paused: true }]);
    render(<ScheduleSettings />);

    fireEvent.click(
      await screen.findByRole("button", { name: "恢复 每日代码巡检" }),
    );

    await waitFor(() =>
      expect(storeState.unpauseSchedule).toHaveBeenCalledWith("每日代码巡检"),
    );
  });

  it("runs a job immediately", async () => {
    render(<ScheduleSettings />);

    fireEvent.click(
      await screen.findByRole("button", { name: "立即运行 每日代码巡检" }),
    );

    await waitFor(() =>
      expect(storeState.runScheduleNow).toHaveBeenCalledWith("每日代码巡检"),
    );
    expect(await screen.findByText("“每日代码巡检”已运行完成")).toBeInTheDocument();
  });

  it("lists recent runs and opens one", async () => {
    const onOpenSession = vi.fn();
    storeState.listScheduleSessions.mockResolvedValue([
      {
        sessionId: "run-1",
        cwd: "C:\\work",
        title: "定时运行 1",
        updatedAt: "2026-12-05T01:00:00Z",
      },
    ]);
    render(<ScheduleSettings onOpenSession={onOpenSession} />);

    fireEvent.click(
      await screen.findByRole("button", { name: "运行记录 每日代码巡检" }),
    );

    expect(await screen.findByText("定时运行 1")).toBeInTheDocument();
    expect(storeState.listScheduleSessions).toHaveBeenCalledWith(
      "每日代码巡检",
      5,
    );

    fireEvent.click(screen.getByText("定时运行 1"));
    expect(onOpenSession).toHaveBeenCalledWith("run-1");
  });

  it("deletes a job after confirmation", async () => {
    render(<ScheduleSettings />);

    fireEvent.click(
      await screen.findByRole("button", { name: "删除 每日代码巡检" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "删除定时任务“每日代码巡检”？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    await waitFor(() =>
      expect(storeState.deleteSchedule).toHaveBeenCalledWith("每日代码巡检"),
    );
  });
});
