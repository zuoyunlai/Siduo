import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const { invokeMock, isTauriMock } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  isTauriMock: vi.fn(() => true),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: isTauriMock,
}));

import { TaskLedger } from "./TaskLedger";
import { SubagentPanel } from "./SubagentPanel";
import { setFeatureEnabled } from "../features";

const ledger = JSON.stringify({
  version: 1,
  plan: "demo-plan",
  tasks: [
    {
      id: "1",
      title: "Add the trust registry",
      status: "done",
      base: "abc1234",
      head: "def5678",
      review: "clean",
    },
    {
      id: "2",
      title: "Render the trust prompt",
      status: "in_progress",
      review: "pending",
    },
    {
      id: "3",
      title: "Update the docs",
      status: "blocked",
    },
  ],
});

afterEach(() => {
  cleanup();
  invokeMock.mockReset();
  isTauriMock.mockReset();
  isTauriMock.mockReturnValue(true);
  setFeatureEnabled("SubagentTasks", true);
});

describe("TaskLedger", () => {
  it("renders tasks from the ledger", async () => {
    invokeMock.mockResolvedValue(ledger);

    render(<TaskLedger workspace="G:\\work" revision={1} />);

    expect(await screen.findByLabelText("任务账本")).toBeInTheDocument();
    expect(screen.getByText("Add the trust registry")).toBeInTheDocument();
    expect(screen.getByText("已完成")).toBeInTheDocument();
    expect(screen.getByText("执行中")).toBeInTheDocument();
    expect(screen.getByText("阻塞")).toBeInTheDocument();
    expect(screen.getByText(/通过/)).toBeInTheDocument();
    expect(screen.queryByText(/还没有任务账本/)).toBeNull();
  });

  it("matches the chat content width when one is given", async () => {
    invokeMock.mockResolvedValue(ledger);

    render(<TaskLedger workspace="G:\\work" revision={1} contentWidth={900} />);

    // findByLabelText returns the inner task list; the width lands on the
    // enclosing <details> root.
    const panel = (await screen.findByLabelText("任务账本")).closest("details");
    expect(panel).toHaveStyle({ maxWidth: "900px" });
  });

  it("shows an empty-state hint when the ledger file is missing", async () => {
    invokeMock.mockRejectedValue(new Error("No such file or directory"));

    render(<TaskLedger workspace="G:\\work" revision={1} />);

    const hint = await screen.findByText(/还没有任务账本/);
    expect(hint.closest("div")?.textContent).toContain(
      ".siduo/sdd/ledger.json",
    );
    expect(hint.closest("div")?.textContent).toContain("sdd 技能");
    expect(
      invokeMock.mock.calls.every(([command]) => command === "read_workspace_file"),
    ).toBe(true);
  });

  it("shows the empty state for a missing path or an empty task list", async () => {
    invokeMock.mockRejectedValueOnce("系统找不到指定的路径。 (os error 3)");

    const { unmount } = render(
      <TaskLedger workspace="G:\\work" revision={1} />,
    );
    expect(await screen.findByText(/还没有任务账本/)).toBeInTheDocument();
    unmount();

    invokeMock.mockResolvedValueOnce(JSON.stringify({ version: 1, tasks: [] }));
    render(<TaskLedger workspace="G:\\work" revision={1} />);
    expect(await screen.findByText(/还没有任务账本/)).toBeInTheDocument();
  });

  it("does not read the ledger outside the desktop runtime", async () => {
    isTauriMock.mockReturnValue(false);

    const { container } = render(
      <TaskLedger workspace="G:\\work" revision={1} />,
    );

    await waitFor(() => expect(container).toBeEmptyDOMElement());
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("shows a parse error for a malformed ledger", async () => {
    invokeMock.mockResolvedValue("{");

    render(<TaskLedger workspace="G:\\work" revision={1} />);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "账本格式无法解析",
    );
  });

  it("loads and shows a task brief", async () => {
    invokeMock.mockImplementation(
      (command: string, args: { relative?: string }) => {
        if (
          command === "read_workspace_file" &&
          args.relative === ".siduo/sdd/ledger.json"
        ) {
          return Promise.resolve(
            JSON.stringify({
              version: 1,
              tasks: [
                {
                  id: "1",
                  title: "Task one",
                  status: "in_progress",
                  brief: ".siduo/sdd/tasks/1.brief.md",
                },
              ],
            }),
          );
        }
        if (command === "read_workspace_file") {
          return Promise.resolve("Goal: do the thing");
        }
        return Promise.reject(new Error("unexpected"));
      },
    );

    render(<TaskLedger workspace="G:\\work" revision={1} />);
    fireEvent.click(await screen.findByRole("button", { name: "查看简报" }));

    expect(await screen.findByText("Goal: do the thing")).toBeInTheDocument();
  });

  it("generates a review package for a task with a range", async () => {
    invokeMock.mockImplementation(
      (command: string, args: Record<string, string>) => {
        if (
          command === "read_workspace_file" &&
          args.relative === ".siduo/sdd/ledger.json"
        ) {
          return Promise.resolve(
            JSON.stringify({
              version: 1,
              tasks: [
                {
                  id: "1",
                  title: "Task one",
                  status: "done",
                  base: "abc1234",
                  head: "def5678",
                },
              ],
            }),
          );
        }
        if (command === "write_review_package") {
          return Promise.resolve({
            path: ".siduo/sdd/reviews/1.review.md",
            bytes: 120,
            truncated: true,
          });
        }
        return Promise.reject(new Error("unexpected"));
      },
    );

    render(<TaskLedger workspace={"G:\\work"} revision={1} />);
    fireEvent.click(await screen.findByRole("button", { name: "生成审查包" }));

    expect(
      await screen.findByText(".siduo/sdd/reviews/1.review.md"),
    ).toBeInTheDocument();
    expect(screen.getByText(/已截断/)).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith("write_review_package", {
      workspace: "G:\\work",
      taskId: "1",
      base: "abc1234",
      head: "def5678",
    });
  });

  it("shows an error and its cause when generating a review package fails", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "read_workspace_file") {
        return Promise.resolve(
          JSON.stringify({
            version: 1,
            tasks: [
              {
                id: "1",
                title: "Task one",
                status: "done",
                base: "abc1234",
                head: "def5678",
              },
            ],
          }),
        );
      }
      if (command === "write_review_package") {
        return Promise.reject(new Error("不是 git 仓库"));
      }
      return Promise.resolve(undefined);
    });

    render(<TaskLedger workspace="G:\\work" revision={1} />);
    fireEvent.click(await screen.findByRole("button", { name: "生成审查包" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("不是 git 仓库");
  });

  it("generates an acceptance sheet and reports unverified items", async () => {
    invokeMock.mockImplementation(
      (command: string, args: Record<string, unknown>) => {
        if (
          command === "read_workspace_file" &&
          args.relative === ".siduo/sdd/ledger.json"
        ) {
          return Promise.resolve(
            JSON.stringify({
              version: 1,
              tasks: [
                {
                  id: "1",
                  title: "Task one",
                  status: "done",
                  base: "abc1234",
                  head: "def5678",
                },
              ],
            }),
          );
        }
        if (command === "write_acceptance_sheet") {
          return Promise.resolve({
            path: ".siduo/sdd/reviews/1.evidence.md",
            bytes: 640,
            truncated: false,
            unverified: 5,
            fingerprint: "a".repeat(64),
          });
        }
        return Promise.reject(new Error("unexpected"));
      },
    );

    render(
      <TaskLedger
        workspace={"G:\\work"}
        revision={1}
        items={[
          {
            kind: "tool",
            id: "t1",
            toolCallId: "call-1",
            title: "Shell: cargo test",
            status: "completed",
            outcome: { code: "ok" },
          },
        ]}
      />,
    );
    fireEvent.click(await screen.findByRole("button", { name: "生成验收单" }));

    expect(
      await screen.findByText(".siduo/sdd/reviews/1.evidence.md"),
    ).toBeInTheDocument();
    expect(screen.getByText(/含 5 项未验证/)).toBeInTheDocument();
    const call = invokeMock.mock.calls.find(
      ([command]) => command === "write_acceptance_sheet",
    );
    expect(call?.[1]).toMatchObject({
      workspace: "G:\\work",
      taskId: "1",
      evidence: {
        backendId: "bundled",
        tools: [
          {
            title: "Shell: cargo test",
            status: "completed",
            outcomeCode: "ok",
          },
        ],
        approvals: [],
      },
    });
  });

  it("shows an error and its cause when generating an acceptance sheet fails", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "read_workspace_file") {
        return Promise.resolve(
          JSON.stringify({
            version: 1,
            tasks: [
              {
                id: "1",
                title: "Task one",
                status: "done",
                base: "abc1234",
                head: "def5678",
              },
            ],
          }),
        );
      }
      if (command === "write_acceptance_sheet") {
        return Promise.reject(new Error("任务账本中没有这个任务"));
      }
      return Promise.resolve(undefined);
    });

    render(<TaskLedger workspace="G:\\work" revision={1} />);
    fireEvent.click(await screen.findByRole("button", { name: "生成验收单" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "任务账本中没有这个任务",
    );
  });

  it("keeps the actions visible but disabled when base/head are missing", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "read_workspace_file") {
        return Promise.resolve(
          JSON.stringify({
            version: 1,
            tasks: [
              {
                id: "1",
                title: "Task one",
                status: "in_progress",
              },
            ],
          }),
        );
      }
      return Promise.reject(new Error("unexpected"));
    });

    render(<TaskLedger workspace="G:\\work" revision={1} />);

    const reason = await screen.findByText(
      "缺少 base/head，无法生成审查包或验收单",
    );
    expect(reason).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "生成审查包" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "生成验收单" })).toBeDisabled();
    expect(invokeMock).not.toHaveBeenCalledWith(
      "write_acceptance_sheet",
      expect.anything(),
    );
  });
});

describe("ledger loading across chat panels", () => {
  it("loads the ledger once for both panels on the same revision", async () => {
    invokeMock.mockResolvedValue(
      JSON.stringify({
        version: 1,
        tasks: [{ id: "1", title: "Shared task", status: "done" }],
      }),
    );

    render(
      <div>
        <SubagentPanel items={[]} workspace={"G:\\work"} revision={5} />
        <TaskLedger workspace={"G:\\work"} revision={5} />
      </div>,
    );

    expect((await screen.findAllByText("Shared task")).length).toBeGreaterThan(
      0,
    );
    const reads = invokeMock.mock.calls.filter(
      ([command]) => command === "read_workspace_file",
    );
    expect(reads).toHaveLength(1);
  });

  it("does not read the ledger when the subagent feature is disabled", async () => {
    setFeatureEnabled("SubagentTasks", false);

    render(
      <SubagentPanel items={[]} workspace={"G:\\work"} revision={7} />,
    );
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(invokeMock).not.toHaveBeenCalledWith(
      "read_workspace_file",
      expect.anything(),
    );
  });

  it("clears the previous workspace's ledger while the next one loads", async () => {
    invokeMock.mockResolvedValueOnce(
      JSON.stringify({
        version: 1,
        tasks: [{ id: "1", title: "Task A", status: "done" }],
      }),
    );
    const view = render(<TaskLedger workspace={"G:\\a"} revision={1} />);
    expect(await screen.findByText("Task A")).toBeInTheDocument();

    let resolveB!: (value: string) => void;
    invokeMock.mockImplementationOnce(
      () =>
        new Promise<string>((resolve) => {
          resolveB = resolve;
        }),
    );
    view.rerender(<TaskLedger workspace={"G:\\b"} revision={1} />);
    expect(screen.queryByText("Task A")).not.toBeInTheDocument();

    resolveB(
      JSON.stringify({
        version: 1,
        tasks: [{ id: "1", title: "Task B", status: "done" }],
      }),
    );
    expect(await screen.findByText("Task B")).toBeInTheDocument();
  });
});

describe("task ledger auto-expand", () => {
  it("stays open after an auto-opened running task finishes", async () => {
    invokeMock.mockResolvedValueOnce(
      JSON.stringify({
        version: 1,
        tasks: [{ id: "1", title: "Running task", status: "in_progress" }],
      }),
    );
    const view = render(<TaskLedger workspace={"G:\\work"} revision={1} />);
    expect(await screen.findByText("Running task")).toBeInTheDocument();
    const details = screen
      .getByLabelText("任务账本")
      .closest("details") as HTMLDetailsElement;
    await waitFor(() => expect(details.open).toBe(true));

    invokeMock.mockResolvedValueOnce(
      JSON.stringify({
        version: 1,
        tasks: [{ id: "1", title: "Running task", status: "done" }],
      }),
    );
    view.rerender(<TaskLedger workspace={"G:\\work"} revision={2} />);
    expect(await screen.findByText("已完成")).toBeInTheDocument();
    expect(details.open).toBe(true);
  });
});
