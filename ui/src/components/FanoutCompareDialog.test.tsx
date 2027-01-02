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
import {
  MAX_FANOUT_LANE_CHARS,
  saveFanoutRun,
  type FanoutRun,
} from "../fanoutRuns";
import { useAppStore } from "../state/store";

import { renderWithShortcuts as render } from "../test-utils";

const realReadFanoutLaneView = useAppStore.getState().readFanoutLaneView;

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
    // Lanes read their transcript through this action; restore it so one test
    // cannot leak a stubbed snapshot into the next.
    useAppStore.setState({ readFanoutLaneView: realReadFanoutLaneView });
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

  it("shows no content for a lane that is still running (AC-002)", async () => {
    useAppStore.setState({
      readFanoutLaneView: ((threadId: string) =>
        threadId === "fanout-1-codex"
          ? {
              items: [
                { kind: "assistant", id: "a1", text: "还在流式中的半截回答" },
              ],
              status: "streaming",
              tokens: 12,
            }
          : { items: [], status: "ready", tokens: 3 }) as never,
    });
    render(<FanoutCompareDialog open runId="fanout-1" onClose={() => {}} />);
    await screen.findByText("Codex");
    expect(screen.getByText(/运行中/)).toBeTruthy();
    // A partial stream is not a confirmed answer, so it is not rendered at all.
    expect(screen.queryByText(/还在流式中的半截回答/)).toBeNull();
    expect(screen.getByText(/12 tokens/)).toBeTruthy();
  });

  it("expands one lane's transcript without switching the others (AC-003)", async () => {
    const transcript = (tag: string) => [
      { kind: "user", id: `${tag}-u`, text: `${tag} 的提问` },
      { kind: "assistant", id: `${tag}-a`, text: `${tag} 的最终回答` },
    ];
    useAppStore.setState({
      readFanoutLaneView: ((threadId: string) => ({
        items: transcript(threadId === "fanout-1-codex" ? "codex" : "claude"),
        status: "ready",
        tokens: 7,
      })) as never,
    });
    render(<FanoutCompareDialog open runId="fanout-1" onClose={() => {}} />);
    await screen.findByText("Codex");
    // Default view: only the final answer, and no prompt text.
    expect(screen.getByText("codex 的最终回答")).toBeTruthy();
    expect(screen.getByText("claude 的最终回答")).toBeTruthy();
    expect(screen.queryByText(/codex 的提问/)).toBeNull();

    const expandButtons = screen.getAllByRole("button", {
      name: "展开完整转录",
    });
    fireEvent.click(expandButtons[0]);

    // Only the lane that was expanded shows its whole transcript.
    expect(await screen.findByText(/codex 的提问/)).toBeTruthy();
    expect(screen.queryByText(/claude 的提问/)).toBeNull();
    expect(
      screen
        .getByRole("button", { name: "收起完整转录" })
        .getAttribute("aria-expanded"),
    ).toBe("true");
    // The other lane is still collapsed.
    expect(
      screen.getAllByRole("button", { name: "展开完整转录" }),
    ).toHaveLength(1);
  });

  it("caps a lane's final answer at the per-lane budget (AC-008)", async () => {
    const long = "x".repeat(MAX_FANOUT_LANE_CHARS + 250);
    useAppStore.setState({
      readFanoutLaneView: (() => ({
        items: [{ kind: "assistant", id: "a1", text: long }],
        status: "ready",
        tokens: 1,
      })) as never,
    });
    render(<FanoutCompareDialog open runId="fanout-1" onClose={() => {}} />);
    await screen.findByText("Codex");
    const rendered = screen.getAllByText(/\[已截断\]/);
    expect(rendered.length).toBeGreaterThan(0);
    const body = rendered[0].textContent ?? "";
    expect(body.match(/x/g)?.length).toBe(MAX_FANOUT_LANE_CHARS);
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
