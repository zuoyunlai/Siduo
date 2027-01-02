import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";

const { invokeMock } = vi.hoisted(() => ({
  invokeMock: vi.fn(async (..._args: unknown[]): Promise<unknown> => undefined),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: invokeMock,
}));

import {
  isFeatureEnabled,
  setFeatureEnabled,
} from "../../features";
import { CapabilityGuide } from "./CapabilityGuide";

const DEMOS = [
  { id: "git-config-hooks", outcome: "not-executed", detail: "fsmonitor-overridden" },
  { id: "junction-escape", outcome: "rejected", detail: "escape-flagged" },
  { id: "no-approval-hooks", outcome: "no-decision", detail: "no-approval-channel" },
];

function report() {
  return {
    generatedAt: "2027-01-01T08:00:00Z",
    contractVersion: "1.1.0",
    matrix: [
      {
        transport: "sidecar",
        semantic: "observed",
        process: "unknown",
        postHoc: "unknown",
        probe: {},
      },
      { transport: "stdio", semantic: "unknown", process: "unknown", postHoc: "unknown" },
      { transport: "remote", semantic: "unknown", process: "unknown", postHoc: "unknown" },
      { transport: "terminal", semantic: "unknown", process: "unknown", postHoc: "unknown" },
    ],
    decisions: [
      { ruleId: "builtin.rm-recursive", kind: "blocked", count: 2 },
      { ruleId: "builtin.allow", kind: "decision", count: 5 },
    ],
    actors: [],
    samples: [],
    attackBaseline: [],
    counters: {
      redaction: 0,
      redactionFaces: { display: 0, log: 0, export: 0 },
      snapshots: 0,
      rollbacks: 0,
      failClosed: 0,
      failClosedReasons: [],
    },
    scopeNote: "scope",
  };
}

describe("CapabilityGuide", () => {
  beforeEach(() => {
    localStorage.clear();
    invokeMock.mockReset();
    invokeMock.mockResolvedValue(undefined);
    for (const id of [
      "ExternalBackend",
      "MultiBackend",
      "SharedLibrary",
      "SiduoMcp",
    ] as const) {
      setFeatureEnabled(id, id !== "SiduoMcp");
    }
  });

  afterEach(() => {
    cleanup();
  });

  it("shows capability states, where protection happens and the matrix", () => {
    render(
      <CapabilityGuide open onClose={() => {}} onConfigure={() => {}} />,
    );
    const dialog = screen.getByRole("dialog", {
      name: "认识司舵的差异化能力",
    });
    expect(dialog).toHaveTextContent("多后端并发");
    expect(dialog).toHaveTextContent("共享资产库");
    // FR-010 / AC-014: the three tiers are explained and nothing is concluded.
    expect(dialog).toHaveTextContent("保护在哪");
    expect(dialog).toHaveTextContent("语义层");
    expect(dialog).toHaveTextContent("进程层");
    expect(dialog).toHaveTextContent("事后层");
    expect(dialog).toHaveTextContent("任何一格都不代表该后端已被隔离");
    // FR-004 / AC-004: four backend kinds by three tiers.
    expect(dialog).toHaveTextContent("保护矩阵");
    for (const transport of ["sidecar", "stdio", "remote", "terminal"]) {
      expect(screen.getByTestId(`protection-row-${transport}`)).toBeInTheDocument();
    }
    expect(dialog).not.toHaveTextContent("桥基线（所有后端）");
    expect(dialog).toHaveTextContent("已关闭");
    expect(screen.getByRole("button", { name: "前往配置" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "稍后再说" })).toBeInTheDocument();
  });

  it("enables recommended capabilities locally without starting anything", async () => {
    setFeatureEnabled("ExternalBackend", false);
    setFeatureEnabled("MultiBackend", false);
    setFeatureEnabled("SharedLibrary", false);
    const onClose = vi.fn();
    render(<CapabilityGuide open onClose={onClose} onConfigure={() => {}} />);

    fireEvent.click(screen.getByRole("button", { name: "启用推荐能力" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("features_set", {
        flags: expect.objectContaining({
          ExternalBackend: true,
          MultiBackend: true,
          SharedLibrary: true,
        }),
      }),
    );
    expect(isFeatureEnabled("ExternalBackend")).toBe(true);
    expect(isFeatureEnabled("MultiBackend")).toBe(true);
    expect(isFeatureEnabled("SharedLibrary")).toBe(true);
    // Only the local feature sync command writes anything; the matrix read is
    // the only other command the dialog issues.
    expect(
      invokeMock.mock.calls
        .map(([command]) => command)
        .filter((command) => command !== "governance_report"),
    ).toEqual(["features_set"]);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("closes on Escape and on the later button, and restores focus", () => {
    const onClose = vi.fn();
    const opener = document.createElement("button");
    opener.textContent = "opener";
    document.body.appendChild(opener);
    opener.focus();

    const { unmount } = render(
      <CapabilityGuide open onClose={onClose} onConfigure={() => {}} />,
    );
    expect(screen.getByRole("button", { name: "前往配置" })).toHaveFocus();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    unmount();
    expect(opener).toHaveFocus();
    opener.remove();
  });

  it("calls onConfigure from the settings action", () => {
    const onConfigure = vi.fn();
    render(
      <CapabilityGuide open onClose={() => {}} onConfigure={onConfigure} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "前往配置" }));
    expect(onConfigure).toHaveBeenCalledTimes(1);
  });

  it("runs the self-check only on click and shows three demos plus the report", async () => {
    invokeMock.mockImplementation(async (...args: unknown[]) => {
      const command = args[0] as string;
      if (command === "governance_selfcheck") {
        return { ranAt: "2027-01-01T08:00:00Z", demos: DEMOS, report: report() };
      }
      if (command === "governance_report") return report();
      return undefined;
    });
    render(<CapabilityGuide open onClose={() => {}} onConfigure={() => {}} />);

    // Opening the guide must not run anything.
    expect(
      invokeMock.mock.calls.filter(([command]) => command === "governance_selfcheck"),
    ).toHaveLength(0);
    expect(
      screen.getByRole("button", { name: "运行保护自检" }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "运行保护自检" }));

    await waitFor(() =>
      expect(screen.getByTestId("selfcheck-demo-git-config-hooks")).toHaveTextContent(
        "未执行（防线生效）",
      ),
    );
    expect(screen.getByTestId("selfcheck-demo-junction-escape")).toHaveTextContent(
      "已拒绝（防线生效）",
    );
    expect(screen.getByTestId("selfcheck-demo-no-approval-hooks")).toHaveTextContent(
      "无裁决（宿主无法在调用前拦截）",
    );
    expect(screen.getByText("本次演示，不是持续保证")).toBeInTheDocument();
    expect(
      screen.getByText("报告：本机共记录 7 条裁决，其中被阻止 2 次。"),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "导出 .md 与 .json" }),
    ).toBeInTheDocument();
  });

  it("exports both report files through the save dialog", async () => {
    invokeMock.mockImplementation(async (...args: unknown[]) => {
      const command = args[0] as string;
      if (command === "governance_selfcheck") {
        return { ranAt: "2027-01-01T08:00:00Z", demos: DEMOS, report: report() };
      }
      if (command === "save_file_as") return "C:/tmp/report.md";
      return undefined;
    });
    render(<CapabilityGuide open onClose={() => {}} onConfigure={() => {}} />);
    fireEvent.click(screen.getByRole("button", { name: "运行保护自检" }));
    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: "导出 .md 与 .json" }),
      ).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByRole("button", { name: "导出 .md 与 .json" }));

    await waitFor(() =>
      expect(
        invokeMock.mock.calls.filter(([command]) => command === "save_file_as"),
      ).toHaveLength(2),
    );
    const names = invokeMock.mock.calls
      .filter(([command]) => command === "save_file_as")
      .map(([, args]) => (args as { defaultName: string }).defaultName);
    expect(names[0]).toMatch(/^siduo-protection-report-.*\.md$/);
    expect(names[1]).toMatch(/^siduo-protection-report-.*\.json$/);
    expect(names[0].replace(/\.md$/, "")).toBe(names[1].replace(/\.json$/, ""));
  });
});
