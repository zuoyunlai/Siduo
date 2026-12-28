import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";

const { storeState, invokeMock, capState } = vi.hoisted(() => ({
  storeState: {
    listApps: vi.fn(),
    importApp: vi.fn(),
    exportApp: vi.fn(),
    deleteApp: vi.fn(),
    workspace: "G:\\work",
  },
  invokeMock: vi.fn(),
  capState: { apps: "unknown" as "off" | "on" | "unknown" },
}));

vi.mock("../../state/store", () => ({
  useAppStore: (selector: (state: typeof storeState) => unknown) =>
    selector(storeState),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: (...args: unknown[]) => invokeMock(...args),
}));
vi.mock("../../backendCapabilities", () => ({
  useCapability: () => capState.apps,
}));

import { AppSettings } from "./AppSettings";

const clock = {
  uri: "ui://apps/clock",
  name: "Clock",
  description: "A simple clock",
  deletable: false,
};

const notes = {
  uri: "ui://apps/notes",
  name: "Notes",
  description: "Quick notes",
  deletable: true,
};

describe("AppSettings", () => {
  beforeEach(() => {
    localStorage.clear();
    capState.apps = "unknown";
    for (const fn of [storeState.listApps, storeState.importApp, storeState.exportApp, storeState.deleteApp, invokeMock]) {
      fn.mockReset();
    }
    storeState.listApps.mockResolvedValue([clock, notes]);
    storeState.importApp.mockResolvedValue("Notes");
    storeState.exportApp.mockResolvedValue("<html>app</html>");
    storeState.deleteApp.mockResolvedValue(undefined);
    invokeMock.mockImplementation((command: string) =>
      command === "read_app_store"
        ? Promise.resolve("null")
        : command === "prepare_app_html"
          ? Promise.resolve("http://127.0.0.1:9/ticket/")
          : Promise.resolve(undefined),
    );
  });

  afterEach(cleanup);

  it("stays available without goose apps when the Host library exists", async () => {
    capState.apps = "off";
    render(<AppSettings />);

    expect(await screen.findByText("Notes")).toBeInTheDocument();
    expect(screen.queryByText("当前后端不支持该功能")).not.toBeInTheDocument();
  });

  it("lists apps and only offers delete for deletable ones", async () => {
    render(<AppSettings />);

    expect(await screen.findByText("Clock")).toBeInTheDocument();
    expect(screen.getByText("Notes")).toBeInTheDocument();
    expect(screen.getByText("可删除")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "删除 Clock" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "删除 Notes" }),
    ).toBeInTheDocument();
  });

  it("filters apps by name or description", async () => {
    render(<AppSettings />);
    await screen.findByText("Clock");

    fireEvent.change(screen.getByLabelText("搜索应用…"), {
      target: { value: "notes" },
    });

    expect(screen.getByText("Notes")).toBeInTheDocument();
    expect(screen.queryByText("Clock")).not.toBeInTheDocument();
  });

  it("imports app HTML", async () => {
    render(<AppSettings />);
    await screen.findByText("Clock");

    fireEvent.click(screen.getByRole("button", { name: "导入应用" }));
    fireEvent.change(screen.getByLabelText("应用 HTML"), {
      target: { value: "<html>new app</html>" },
    });
    fireEvent.click(screen.getByRole("button", { name: "导入" }));
    const dialog = await screen.findByRole("dialog", {
      name: "导入的应用会在沙箱中运行脚本并可能访问网络。继续导入吗？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认" }));

    await waitFor(() =>
      expect(storeState.importApp).toHaveBeenCalledWith(
        "<html>new app</html>",
      ),
    );
    expect(await screen.findByText("已导入应用“Notes”")).toBeInTheDocument();
  });

  it("cancels importing app HTML", async () => {
    render(<AppSettings />);
    await screen.findByText("Clock");

    fireEvent.click(screen.getByRole("button", { name: "导入应用" }));
    fireEvent.change(screen.getByLabelText("应用 HTML"), {
      target: { value: "<html>new app</html>" },
    });
    fireEvent.click(screen.getByRole("button", { name: "导入" }));
    const dialog = await screen.findByRole("dialog", {
      name: "导入的应用会在沙箱中运行脚本并可能访问网络。继续导入吗？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));

    expect(storeState.importApp).not.toHaveBeenCalled();
  });

  it("exports an app to the workspace", async () => {
    render(<AppSettings />);
    await screen.findByText("Clock");

    fireEvent.click(screen.getByRole("button", { name: "导出 Clock" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("write_workspace_file", {
        workspace: "G:\\work",
        relative: "Clock.html",
        content: "<html>app</html>",
      }),
    );
    expect(await screen.findByText("已导出到 Clock.html")).toBeInTheDocument();
  });

  it("previews an app through the local preview server", async () => {
    render(<AppSettings />);
    await screen.findByText("Clock");

    fireEvent.click(screen.getByRole("button", { name: "预览 Clock" }));

    const frame = await screen.findByTitle("Clock");
    expect(frame.tagName).toBe("IFRAME");
    expect(invokeMock).toHaveBeenCalledWith("prepare_app_html", {
      name: "Clock",
      html: "<html>app</html>",
    });
    expect(frame.getAttribute("src")).toBe("http://127.0.0.1:9/ticket/");
    expect(frame.getAttribute("sandbox")).toContain("allow-same-origin");

    fireEvent.click(screen.getByRole("button", { name: "关闭预览" }));
    expect(invokeMock).toHaveBeenCalledWith("release_app_html");
  });

  it("deletes a deletable app after confirmation", async () => {
    render(<AppSettings />);
    await screen.findByText("Notes");

    fireEvent.click(screen.getByRole("button", { name: "删除 Notes" }));
    const dialog = await screen.findByRole("dialog", {
      name: "删除应用“Notes”？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    await waitFor(() =>
      expect(storeState.deleteApp).toHaveBeenCalledWith("Notes"),
    );
  });

  it("reads an app HTML file through the themed file picker", async () => {
    render(<AppSettings />);
    await screen.findByText("Clock");
    fireEvent.click(screen.getByRole("button", { name: "导入应用" }));

    const input = screen.getByLabelText("选择应用文件");
    expect(input).toHaveClass("sr-only");
    const label = input.closest("label");
    expect(label).not.toBeNull();
    expect(label?.className).toContain("border-border");

    fireEvent.change(input, {
      target: {
        files: [new File(["<html>from file</html>"], "app.html", { type: "text/html" })],
      },
    });

    await waitFor(() =>
      expect(screen.getByLabelText("应用 HTML")).toHaveValue(
        "<html>from file</html>",
      ),
    );
  });
});
