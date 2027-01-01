import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() =>
  vi.fn(async (..._args: unknown[]): Promise<unknown> => undefined),
);

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: invokeMock,
}));

import { FanoutCompareDialog } from "./FanoutCompareDialog";
import { saveFanoutRun, type FanoutRun } from "../fanoutRuns";
import { useAppStore } from "../state/store";

import { renderWithShortcuts as render } from "../test-utils";

const run: FanoutRun = {
  id: "fanout-1",
  createdAt: "2026-12-29T00:00:00.000Z",
  prompt: "怎么并行比较？",
  workspace: "C:\\work",
  shared: false,
  lanes: [
    {
      backendId: "codex",
      backendName: "Codex",
      threadId: "fanout-1-codex",
      sessionId: "codex-session",
      workspace: "C:\\work\\.worktrees\\siduo-codex-1",
      branch: "siduo/siduo-codex-1",
      base: "abc1234",
      isolation: "worktree",
      startedAt: Date.now() - 5_000,
    },
    {
      backendId: "claude-code",
      backendName: "Claude Code",
      threadId: "fanout-1-claude-code",
      sessionId: "claude-session",
      workspace: "C:\\work",
      isolation: "shared",
      startedAt: Date.now() - 2_000,
    },
  ],
};

describe("FanoutCompareDialog", () => {
  beforeEach(() => {
    window.localStorage.clear();
    saveFanoutRun(run);
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (...callArgs: unknown[]) => {
      const command = String(callArgs[0]);
      if (command === "backend_list") {
        return {
          profiles: [
            { id: "codex", displayName: "Codex" },
            { id: "claude-code", displayName: "Claude Code" },
          ],
        };
      }
      return undefined;
    });
  });

  afterEach(cleanup);

  it("shows one column per lane with its backend name", async () => {
    render(
      <FanoutCompareDialog open runId="fanout-1" onClose={() => {}} />,
    );
    expect(await screen.findByText("Codex")).toBeTruthy();
    // "Claude Code" is both a lane header and a summary target option.
    expect(screen.getAllByText("Claude Code").length).toBeGreaterThan(0);
    expect(screen.getByText("独立 worktree")).toBeTruthy();
    expect(screen.getByText("共享工作区，无独立改动")).toBeTruthy();
  });

  it("switches between final answers and the full transcript", async () => {
    render(
      <FanoutCompareDialog open runId="fanout-1" onClose={() => {}} />,
    );
    await screen.findByText("Codex");
    // A lane without a stored snapshot says so instead of showing nothing.
    expect(screen.getAllByText("（该路尚无输出）").length).toBe(2);
    fireEvent.click(screen.getByRole("button", { name: "看完整转录" }));
    expect(screen.getAllByText("转录不可用").length).toBe(2);
  });

  it("hands the answers to the chosen backend", async () => {
    const summary = vi.fn(async () => ({ ok: true, threadId: "t1" }));
    useAppStore.setState({ runFanoutSummary: summary as never });
    render(
      <FanoutCompareDialog open runId="fanout-1" onClose={() => {}} />,
    );
    const select = (await screen.findByLabelText(
      "交给后端汇总",
    )) as HTMLSelectElement;
    await waitFor(() => expect(select.value).toBe("codex"));
    fireEvent.change(select, { target: { value: "claude-code" } });
    fireEvent.click(screen.getByRole("button", { name: "让它汇总各路回答" }));
    await waitFor(() =>
      expect(summary).toHaveBeenCalledWith("fanout-1", "claude-code"),
    );
  });

  it("measures a lane against its recorded baseline commit", async () => {
    invokeMock.mockImplementation(async (...callArgs: unknown[]) => {
      const command = String(callArgs[0]);
      if (command === "backend_list") {
        return { profiles: [{ id: "codex", displayName: "Codex" }] };
      }
      if (command === "workspace_git_worktree_diff_stat") {
        return { changedFiles: 2, added: 7, removed: 3, files: [] };
      }
      return undefined;
    });
    render(<FanoutCompareDialog open runId="fanout-1" onClose={() => {}} />);
    await screen.findByText("Codex");
    fireEvent.click(screen.getByRole("button", { name: "查看改动规模" }));

    expect(await screen.findByText("2 个文件 +7 -3")).toBeTruthy();
    const call = invokeMock.mock.calls.find(
      ([command]) => command === "workspace_git_worktree_diff_stat",
    );
    // AC-005: the recorded baseline is passed explicitly; the command never
    // falls back to the current HEAD.
    expect(call?.[1]).toMatchObject({
      workspace: "C:\\work",
      path: "C:\\work\\.worktrees\\siduo-codex-1",
      base: "abc1234",
    });
  });

  it("reports a lane without a baseline as unavailable instead of using HEAD", async () => {
    saveFanoutRun({
      ...run,
      lanes: [{ ...run.lanes[0], base: undefined }],
    });
    render(<FanoutCompareDialog open runId="fanout-1" onClose={() => {}} />);
    await screen.findByText("Codex");
    expect(
      screen.getByText("改动统计不可用：该路记录缺少基线提交"),
    ).toBeTruthy();
    expect(
      invokeMock.mock.calls.some(
        ([command]) => command === "workspace_git_worktree_diff_stat",
      ),
    ).toBe(false);
  });

  it("shows the reason when the change stat fails", async () => {
    invokeMock.mockImplementation(async (...callArgs: unknown[]) => {
      const command = String(callArgs[0]);
      if (command === "backend_list") {
        return { profiles: [{ id: "codex", displayName: "Codex" }] };
      }
      if (command === "workspace_git_worktree_diff_stat") {
        throw new Error("无效的基线引用");
      }
      return undefined;
    });
    render(<FanoutCompareDialog open runId="fanout-1" onClose={() => {}} />);
    await screen.findByText("Codex");
    fireEvent.click(screen.getByRole("button", { name: "查看改动规模" }));
    expect(
      await screen.findByText("改动统计不可用：无效的基线引用"),
    ).toBeTruthy();
  });
});
