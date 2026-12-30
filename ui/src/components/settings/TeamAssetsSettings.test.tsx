import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { renderWithShortcuts } from "../../test-utils";

const { invokeMock, store } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  store: { workspace: "C:\\work" },
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("../../state/store", () => ({
  useAppStore: (selector: (state: typeof store) => unknown) => selector(store),
}));

import { TeamAssetsSettings } from "./TeamAssetsSettings";

const plan = {
  bundleDigest: "digest-1",
  assets: [
    { path: "command_rules.yaml", status: "conflict", reason: "file differs" },
    { path: "library/skills/demo/SKILL.md", status: "added", reason: null },
  ],
  mcp: [{ serverId: "demo", name: "Demo", status: "added" }],
};

describe("TeamAssetsSettings (R4-2)", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "team_assets_export") return '{"version":1}';
      if (command === "save_file_as") return "C:\\exports\\team.json";
      if (command === "team_assets_import_plan") return plan;
      if (command === "team_assets_import_apply") {
        return { written: 1, replaced: 1, skipped: 0, backedUp: 1, mcpAdded: 1, mcpSkipped: 0 };
      }
      return undefined;
    });
  });
  afterEach(cleanup);

  it("exports through the save dialog", async () => {
    render(<TeamAssetsSettings />);
    fireEvent.click(screen.getByRole("button", { name: "导出团队资产包" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("save_file_as", {
        defaultName: "siduo-team-assets.json",
        content: '{"version":1}',
        title: "导出团队资产包",
        filterLabel: "JSON 文件",
        extension: "json",
      }),
    );
    expect(await screen.findByRole("status")).toHaveTextContent(
      "已导出到 C:\\exports\\team.json",
    );
  });

  it("confirms executable skill frontmatter before applying", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "team_assets_import_plan") {
        return { ...plan, riskyFields: ["hooks"] };
      }
      if (command === "team_assets_import_apply") {
        return { written: 2, replaced: 0, skipped: 0, backedUp: 0, mcpAdded: 0, mcpSkipped: 0 };
      }
      return undefined;
    });
    renderWithShortcuts(<TeamAssetsSettings />);
    fireEvent.change(screen.getByLabelText("团队资产包 JSON"), {
      target: { value: '{"version":1}' },
    });
    fireEvent.click(screen.getByRole("button", { name: "预览导入" }));
    expect(
      await screen.findByText("包内技能包含可执行 frontmatter 字段：hooks"),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
    const dialog = await screen.findByRole("dialog", { name: /hooks/ });
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    expect(
      invokeMock.mock.calls.filter(([cmd]) => cmd === "team_assets_import_apply"),
    ).toHaveLength(0);

    fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
    const second = await screen.findByRole("dialog", { name: /hooks/ });
    fireEvent.click(within(second).getByRole("button", { name: "确认" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("team_assets_import_apply", {
        workspace: "C:\\work",
        bundle: '{"version":1}',
        overwrite: [],
        expectedDigest: "digest-1",
        allowRiskyProperties: true,
      }),
    );
  });

  it("clears the reviewed plan when the bundle text changes", async () => {
    render(<TeamAssetsSettings />);
    fireEvent.change(screen.getByLabelText("团队资产包 JSON"), {
      target: { value: '{"version":1}' },
    });
    fireEvent.click(screen.getByRole("button", { name: "预览导入" }));
    expect(await screen.findByText("导入计划")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("团队资产包 JSON"), {
      target: { value: '{"version":1,"assets":[]}' },
    });
    expect(screen.queryByText("导入计划")).not.toBeInTheDocument();
  });

  it("previews a plan, confirms only checked conflicts and applies", async () => {
    render(<TeamAssetsSettings />);
    fireEvent.change(screen.getByLabelText("团队资产包 JSON"), {
      target: { value: '{"version":1}' },
    });
    fireEvent.click(screen.getByRole("button", { name: "预览导入" }));

    expect(await screen.findByText("导入计划")).toBeInTheDocument();
    expect(screen.getByText("command_rules.yaml")).toBeInTheDocument();
    expect(screen.getByText("library/skills/demo/SKILL.md")).toBeInTheDocument();
    expect(screen.getByText("确认覆盖（先备份）")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("checkbox"));
    fireEvent.click(screen.getByRole("button", { name: "确认导入" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("team_assets_import_apply", {
        workspace: "C:\\work",
        bundle: '{"version":1}',
        overwrite: ["command_rules.yaml"],
        expectedDigest: "digest-1",
      }),
    );
    expect(await screen.findByRole("status")).toHaveTextContent(
      "导入完成：新增 1，替换 1，备份 1，跳过 0，MCP 新增 1",
    );
  });
});
