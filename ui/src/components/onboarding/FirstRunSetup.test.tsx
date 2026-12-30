import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import { FirstRunSetup } from "./FirstRunSetup";
import { useAppStore } from "../../state/store";

const deepseek = {
  id: "siduo-deepseek",
  file: "deepseek.json",
  displayName: "DeepSeek",
  baseUrl: "https://api.deepseek.com/v1/chat/completions",
  apiKeyEnv: "DEEPSEEK_API_KEY",
  hasKey: false,
  models: [{ name: "deepseek-flash" }],
};

function mockCommands(overrides: Record<string, unknown> = {}) {
  invokeMock.mockImplementation(async (command: string) => {
    if (command === "list_model_providers") return [deepseek];
    if (command === "test_model_provider_connection") {
      return { ok: true, latencyMs: 5, status: 200, errorKind: null, modelCount: 1 };
    }
    if (command === "set_model_provider_key") return undefined;
    if (command === "pick_workspace_folder") return null;
    return overrides[command];
  });
}

describe("FirstRunSetup (differentiation-visibility FR-006)", () => {
  const originalReload = useAppStore.getState().reloadAfterProviderChange;
  beforeEach(() => {
    localStorage.clear();
    invokeMock.mockReset();
    mockCommands();
    useAppStore.setState({
      reloadAfterProviderChange: async () => ({ status: "applied" as const }),
    });
  });
  afterEach(() => {
    cleanup();
    useAppStore.setState({ reloadAfterProviderChange: originalReload });
  });

  it("walks provider → model → workspace and is skippable", async () => {
    const onClose = vi.fn();
    const onOpenExample = vi.fn();
    render(
      <FirstRunSetup
        open
        onClose={onClose}
        onOpenExample={onOpenExample}
      />,
    );
    expect(
      screen.getByRole("dialog", { name: "首次使用配置" }),
    ).toBeInTheDocument();
    expect(await screen.findByText("未保存密钥")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("API 密钥"), {
      target: { value: "sk-test" },
    });
    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    expect(
      await screen.findByText("连接成功，返回 1 个模型"),
    ).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith("test_model_provider_connection", {
      baseUrl: deepseek.baseUrl,
      key: "sk-test",
      providerId: "siduo-deepseek",
      file: "deepseek.json",
    });

    fireEvent.click(screen.getByRole("button", { name: "保存并继续" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_model_provider_key", {
        id: "siduo-deepseek",
        key: "sk-test",
        file: "deepseek.json",
      }),
    );
    expect(await screen.findByRole("radio")).toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: "设为默认并继续" }));
    expect(
      await screen.findByRole("button", { name: "选择工作区并打开" }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "打开示例工作区" }));
    expect(onOpenExample).toHaveBeenCalledTimes(1);
  });

  it("closes without configuring anything when set up later is chosen", async () => {
    const onClose = vi.fn();
    render(<FirstRunSetup open onClose={onClose} />);
    await screen.findByLabelText("选择模型供应商");
    fireEvent.click(screen.getByRole("button", { name: "稍后配置" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(invokeMock).not.toHaveBeenCalledWith("set_model_provider_key", expect.anything());
  });

  it("keeps the provider step open when reconnecting fails and retries", async () => {
    const original = useAppStore.getState().reloadAfterProviderChange;
    let fail = true;
    useAppStore.setState({
      reloadAfterProviderChange: async () =>
        fail
          ? { status: "failed" as const, error: "boom" }
          : { status: "applied" as const },
    });
    try {
      render(<FirstRunSetup open onClose={vi.fn()} />);
      await screen.findByText("未保存密钥");
      fireEvent.change(screen.getByLabelText("API 密钥"), {
        target: { value: "sk-test" },
      });
      fireEvent.click(screen.getByRole("button", { name: "保存并继续" }));

      expect(await screen.findByRole("alert")).toHaveTextContent(
        "密钥已保存，但重连内置后端失败：boom；可重试",
      );
      expect(
        screen.getByRole("button", { name: "保存并继续" }),
      ).toBeInTheDocument();
      expect(screen.queryByRole("radio")).toBeNull();

      fail = false;
      fireEvent.click(screen.getByRole("button", { name: "保存并继续" }));
      expect(await screen.findByRole("radio")).toBeChecked();
    } finally {
      useAppStore.setState({ reloadAfterProviderChange: original });
    }
  });

  it("only offers the provider's saved models as the default model", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "list_model_providers") return [deepseek];
      if (command === "test_model_provider_connection") {
        return { ok: true, latencyMs: 5, status: 200, errorKind: null, modelCount: 1 };
      }
      if (command === "set_model_provider_key") return undefined;
      return undefined;
    });
    render(<FirstRunSetup open onClose={vi.fn()} />);
    await screen.findByText("未保存密钥");

    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    expect(
      await screen.findByText("连接成功，返回 1 个模型"),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "保存并继续" }));
    expect(await screen.findByText("deepseek-flash")).toBeInTheDocument();
    expect(screen.queryByText("unsaved-model")).toBeNull();
  });

  it("creates a custom provider from the wizard", async () => {
    const custom = {
      id: "myproxy",
      file: "myproxy.json",
      displayName: "My Proxy",
      baseUrl: "https://proxy.example/v1/chat/completions",
      apiKeyEnv: "MYPROXY_API_KEY",
      hasKey: true,
      models: [{ name: "m1" }],
    };
    let created = false;
    const original = useAppStore.getState().reloadAfterProviderChange;
    useAppStore.setState({
      reloadAfterProviderChange: async () => ({ status: "applied" as const }),
    });
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "list_model_providers") {
        return created ? [deepseek, custom] : [deepseek];
      }
      if (command === "save_model_provider") {
        created = true;
        return undefined;
      }
      return undefined;
    });
    try {
      render(<FirstRunSetup open onClose={vi.fn()} />);
      await screen.findByText("未保存密钥");
      fireEvent.click(
        screen.getByRole("button", { name: "添加自定义供应商" }),
      );
      fireEvent.change(screen.getByLabelText("供应商 ID"), {
        target: { value: "myproxy" },
      });
      fireEvent.change(screen.getByLabelText("显示名称"), {
        target: { value: "My Proxy" },
      });
      fireEvent.change(screen.getByLabelText("API 地址"), {
        target: { value: "https://proxy.example/v1/chat/completions" },
      });
      fireEvent.change(screen.getByLabelText("环境变量名"), {
        target: { value: "MYPROXY_API_KEY" },
      });
      fireEvent.change(screen.getByLabelText("默认模型"), {
        target: { value: "m1" },
      });
      fireEvent.change(screen.getByLabelText("API 密钥"), {
        target: { value: "sk-custom" },
      });
      fireEvent.click(
        screen.getByRole("button", { name: "保存自定义供应商" }),
      );

      expect(await screen.findByRole("radio")).toBeChecked();
      expect(invokeMock).toHaveBeenCalledWith("save_model_provider", {
        provider: expect.objectContaining({
          id: "myproxy",
          displayName: "My Proxy",
          baseUrl: "https://proxy.example/v1/chat/completions",
          apiKeyEnv: "MYPROXY_API_KEY",
          models: [
            expect.objectContaining({
              name: "m1",
              context_limit: null,
            }),
          ],
          originalFile: null,
        }),
      });
      expect(invokeMock).toHaveBeenCalledWith("set_model_provider_key", {
        id: "myproxy",
        key: "sk-custom",
        file: "myproxy.json",
      });
      expect(screen.getByText("m1")).toBeInTheDocument();
    } finally {
      useAppStore.setState({ reloadAfterProviderChange: original });
    }
  });

  it("closes on Escape", async () => {
    const onClose = vi.fn();
    render(<FirstRunSetup open onClose={onClose} />);
    await screen.findByLabelText("选择模型供应商");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
