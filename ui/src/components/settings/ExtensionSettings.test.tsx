import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";

const { storeState, invokeMock } = vi.hoisted(() => ({
  storeState: {
    listExtensions: vi.fn(),
    setExtensionEnabled: vi.fn(),
    addExtension: vi.fn(),
    removeExtension: vi.fn(),
    workspace: "G:\\work" as string | undefined,
    backendStatus: null as { activeId?: string } | null,
  },
  invokeMock: vi.fn(),
}));

vi.mock("../../state/store", () => ({
  useAppStore: (selector: (state: typeof storeState) => unknown) =>
    selector(storeState),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock, isTauri: () => true }));
vi.mock("../../backendCapabilities", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../backendCapabilities")>();
  return {
    ...actual,
    useCapability: (id: string) =>
      id === "extensions" ? capState.extensions : actual.useCapability(id as never),
  };
});

import { ExtensionSettings } from "./ExtensionSettings";
import { configurePlatformCapabilities } from "../../platform/policy";

const capState = vi.hoisted(() => ({
  extensions: "unknown" as "off" | "on" | "unknown",
}));

const developer = {
  extension: {
    type: "platform",
    name: "developer",
    display_name: "Developer",
    description: "Write and edit files",
    bundled: true,
  },
  enabled: true,
  configKey: "developer",
};

const todo = {
  extension: {
    type: "platform",
    name: "todo",
    display_name: "Todo",
    description: "Track a todo list",
    bundled: true,
  },
  enabled: false,
  configKey: "todo",
};

const chatRecall = {
  extension: {
    type: "platform",
    name: "chatrecall",
    display_name: "Chat Recall",
    description: "Search past conversations",
    bundled: true,
  },
  enabled: false,
  configKey: "chatrecall",
};

const filesystem = {
  extension: {
    type: "mcp",
    server: { name: "fs" },
    description: "Filesystem access",
    bundled: false,
  },
  enabled: true,
  configKey: "fs",
};

describe("ExtensionSettings", () => {
  beforeEach(() => {
    localStorage.clear();
    invokeMock.mockReset();
    invokeMock.mockResolvedValue("null");
    storeState.listExtensions.mockReset();
    storeState.setExtensionEnabled.mockReset();
    storeState.addExtension.mockReset();
    storeState.removeExtension.mockReset();
    storeState.listExtensions.mockResolvedValue({
      extensions: [developer, todo, filesystem],
      available: [chatRecall],
      warnings: [],
    });
    storeState.setExtensionEnabled.mockResolvedValue(undefined);
    storeState.addExtension.mockResolvedValue(undefined);
    storeState.removeExtension.mockResolvedValue(undefined);
  });

  afterEach(cleanup);

  it("groups official extensions and user-added ones", async () => {
    render(<ExtensionSettings />);

    expect(await screen.findByText("默认扩展（1）")).toBeInTheDocument();
    expect(screen.getByText("可用扩展（2）")).toBeInTheDocument();
    expect(screen.getByText("自行添加（1）")).toBeInTheDocument();
    expect(screen.getByText("Developer")).toBeInTheDocument();
    expect(screen.getByText("Todo")).toBeInTheDocument();
    expect(screen.getByText("Chat Recall")).toBeInTheDocument();
    expect(screen.getByText("fs")).toBeInTheDocument();
    expect(screen.getByText("MCP")).toBeInTheDocument();
  });

  it("filters extensions by name or description", async () => {
    render(<ExtensionSettings />);
    await screen.findByText("Developer");

    fireEvent.change(screen.getByLabelText("搜索扩展…"), {
      target: { value: "todo" },
    });

    expect(screen.getByText("Todo")).toBeInTheDocument();
    expect(screen.queryByText("Developer")).not.toBeInTheDocument();
    expect(screen.queryByText("Chat Recall")).not.toBeInTheDocument();
  });

  it("shows backend warnings", async () => {
    storeState.listExtensions.mockResolvedValue({
      extensions: [developer],
      available: [],
      warnings: ["扩展配置有误"],
    });
    render(<ExtensionSettings />);

    expect(await screen.findByText("扩展配置有误")).toBeInTheDocument();
  });

  it("adds a custom stdio extension", async () => {
    render(<ExtensionSettings />);
    await screen.findByText("Developer");

    fireEvent.click(screen.getByRole("button", { name: "添加扩展" }));
    fireEvent.change(screen.getByLabelText("扩展名称"), {
      target: { value: "my-ext" },
    });
    fireEvent.change(screen.getByLabelText("扩展描述"), {
      target: { value: "my extension" },
    });
    fireEvent.change(screen.getByLabelText("命令"), {
      target: { value: "npx -y @scope/server C:\\work" },
    });
    fireEvent.change(screen.getByLabelText("键 1"), {
      target: { value: "TOKEN" },
    });
    fireEvent.change(screen.getByLabelText("值 1"), {
      target: { value: "abc" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加扩展" }));
    const dialog = await screen.findByRole("dialog", {
      name: /添加扩展会在本机启动命令/,
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认" }));

    await waitFor(() =>
      expect(storeState.addExtension).toHaveBeenCalledWith(
        {
          type: "mcp",
          server: {
            name: "my-ext",
            command: "npx",
            args: ["-y", "@scope/server", "C:\\work"],
            env: [{ name: "TOKEN", value: "abc" }],
          },
          description: "my extension",
          timeout: 300,
        },
        true,
      ),
    );
    expect(await screen.findByText("已添加扩展“my-ext”")).toBeInTheDocument();
  });

  it("cancels adding a command extension", async () => {
    render(<ExtensionSettings />);
    await screen.findByText("Developer");

    fireEvent.click(screen.getByRole("button", { name: "添加扩展" }));
    fireEvent.change(screen.getByLabelText("扩展名称"), {
      target: { value: "my-ext" },
    });
    fireEvent.change(screen.getByLabelText("命令"), {
      target: { value: "npx -y @scope/server" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加扩展" }));
    const dialog = await screen.findByRole("dialog", {
      name: /添加扩展会在本机启动命令/,
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));

    expect(storeState.addExtension).not.toHaveBeenCalled();
  });

  it("adds a custom HTTP extension", async () => {
    render(<ExtensionSettings />);
    await screen.findByText("Developer");

    fireEvent.click(screen.getByRole("button", { name: "添加扩展" }));
    fireEvent.change(screen.getByLabelText("扩展名称"), {
      target: { value: "remote" },
    });
    fireEvent.change(screen.getByLabelText("类型"), {
      target: { value: "http" },
    });
    fireEvent.change(screen.getByLabelText("HTTP 地址"), {
      target: { value: "https://example.com/mcp" },
    });
    fireEvent.change(screen.getByLabelText("键 1"), {
      target: { value: "Authorization" },
    });
    fireEvent.change(screen.getByLabelText("值 1"), {
      target: { value: "Bearer x" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加扩展" }));
    const dialog = await screen.findByRole("dialog", {
      name: /添加扩展会连接远程地址/,
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认" }));

    await waitFor(() =>
      expect(storeState.addExtension).toHaveBeenCalledWith(
        {
          type: "mcp",
          server: {
            type: "http",
            name: "remote",
            url: "https://example.com/mcp",
            headers: [{ name: "Authorization", value: "Bearer x" }],
          },
          description: undefined,
          timeout: 300,
        },
        true,
      ),
    );
  });

  it("toggles a configured extension", async () => {
    render(<ExtensionSettings />);
    await screen.findByText("Todo");

    fireEvent.click(screen.getByRole("checkbox", { name: "启用 Todo" }));

    await waitFor(() =>
      expect(storeState.setExtensionEnabled).toHaveBeenCalledWith(
        "todo",
        true,
      ),
    );
  });

  it("adds an available extension when enabled", async () => {
    render(<ExtensionSettings />);
    await screen.findByText("Chat Recall");

    fireEvent.click(
      screen.getByRole("checkbox", { name: "启用 Chat Recall" }),
    );

    await waitFor(() =>
      expect(storeState.addExtension).toHaveBeenCalledWith(
        chatRecall.extension,
        true,
      ),
    );
  });

  it("only lets user-added extensions be removed", async () => {
    render(<ExtensionSettings />);
    await screen.findByText("fs");

    expect(
      screen.queryByRole("button", { name: "移除 Developer" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "移除 Todo" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "移除 Chat Recall" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "移除 fs" }),
    ).toBeInTheDocument();
  });

  it("removes a user-added extension after confirmation", async () => {
    render(<ExtensionSettings />);
    await screen.findByText("fs");

    fireEvent.click(screen.getByRole("button", { name: "移除 fs" }));
    const dialog = await screen.findByRole("dialog", {
      name: "移除扩展“fs”？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "移除" }));

    await waitFor(() =>
      expect(storeState.removeExtension).toHaveBeenCalledWith("fs"),
    );
  });

  it("lists shared MCP servers granted to the backend when goose extensions are unsupported", async () => {
    capState.extensions = "off";
    storeState.backendStatus = { activeId: "codex" };
    configurePlatformCapabilities({ desktop: true });
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "mcp_registry_list") {
        return {
          version: 1,
          entries: [
            {
              serverId: "s1",
              hostId: "local",
              name: "github",
              transport: "stdio",
              command: "npx",
              args: [],
              cwd: "",
              url: "",
              envNames: [],
              headerNames: [],
              workspaceOverrides: [],
              status: "ok",
              oauth: false,
              source: "manual",
            },
          ],
        };
      }
      if (command === "mcp_grants_list") {
        return {
          version: 1,
          grants: [
            {
              grantId: "g1",
              hostId: "local",
              backendId: "codex",
              serverId: "s1",
              trustedHash: "h",
              state: "on",
            },
          ],
        };
      }
      return undefined;
    });
    render(<ExtensionSettings />);

    expect(await screen.findByText("github")).toBeInTheDocument();
    expect(screen.getByText("当前后端不支持该功能")).toBeInTheDocument();
    expect(screen.getAllByText(/MCP/).length).toBeGreaterThan(0);
    capState.extensions = "unknown";
    storeState.backendStatus = null;
  });
});
