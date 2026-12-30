import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: (...args: unknown[]) => invoke(...args),
}));

const { backendState } = vi.hoisted(() => ({
  backendState: {
    backendStatus: null as null | {
      generation: number;
      activeId: string;
      kind: string;
      state: "starting" | "ready" | "error";
    },
  },
}));
vi.mock("../../state/store", () => {
  const useAppStore = (selector: (state: typeof backendState) => unknown) =>
    selector(backendState);
  return { useAppStore };
});

import { ModelSettings } from "./ModelSettings";
import { saveBackendModels } from "../../backendModels";

const deepseek = {
  id: "siduo-deepseek",
  file: "deepseek.json",
  displayName: "DeepSeek",
  baseUrl: "https://api.deepseek.com/v1/chat/completions",
  apiKeyEnv: "DEEPSEEK_API_KEY",
  keyAccount: "deepseek",
  builtin: true,
  hasKey: true,
  models: [{ name: "deepseek-flash", context_limit: 1048576 }],
  timeoutSeconds: 600,
  maxRetries: 3,
  preservesThinking: true,
};

const openrouter = {
  id: "openrouter",
  file: "openrouter.json",
  displayName: "OpenRouter",
  baseUrl: "https://openrouter.ai/api/v1/chat/completions",
  apiKeyEnv: "OPENROUTER_API_KEY",
  keyAccount: "openrouter",
  builtin: false,
  hasKey: false,
  models: [{ name: "openai/gpt-4o", context_limit: 128000 }],
  timeoutSeconds: 600,
  maxRetries: 3,
  preservesThinking: true,
};

describe("ModelSettings", () => {
  beforeEach(() => {
    backendState.backendStatus = null;
    localStorage.clear();
    invoke.mockReset();
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, openrouter]);
      }
      if (command === "backend_list") {
        return Promise.resolve({
          version: 1,
          activeId: "bundled",
          profiles: [
            {
              id: "bundled",
              name: "goose",
              transport: { kind: "bundled" },
              trustedHash: null,
              builtin: true,
              trusted: true,
              providerConfig: true,
            },
            {
              id: "claude",
              name: "Claude Code",
              transport: {
                kind: "stdio",
                command: "claude",
                args: [],
                cwd: "",
                envNames: [],
              },
              trustedHash: "confirmed",
              builtin: false,
              trusted: true,
              providerConfig: false,
            },
          ],
        });
      }
      return Promise.resolve(undefined);
    });
  });

  afterEach(cleanup);

  it("states which backends the model provider settings apply to", async () => {
    render(<ModelSettings />);

    expect(
      await screen.findByText("这里的模型供应商与 API 密钥只作用于 goose（内置）。"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText(
        "当前活动后端的模型与凭据由该后端自行配置，不受下方设置影响。",
      ),
    ).toBeNull();
  });

  it("warns when the active backend configures its own providers", async () => {
    backendState.backendStatus = {
      generation: 1,
      activeId: "claude",
      kind: "stdio",
      state: "ready",
    };
    render(<ModelSettings />);

    expect(
      await screen.findByText(
        "当前活动后端的模型与凭据由该后端自行配置，不受下方设置影响。",
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText("这里的模型供应商与 API 密钥只作用于 goose（内置）。"),
    ).toBeInTheDocument();
  });

  it("lets the user change the default provider and model", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, openrouter]);
      }
      if (command === "backend_list") {
        return Promise.resolve({ version: 1, activeId: "bundled", profiles: [] });
      }
      if (command === "get_default_model") {
        return Promise.resolve({
          providerId: "siduo-deepseek",
          modelId: "deepseek-flash",
        });
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);

    const region = await screen.findByRole("region", {
      name: "默认模型设置",
    });
    expect(region).toHaveTextContent("当前默认：DeepSeek / deepseek-flash");

    fireEvent.click(within(region).getByRole("button", { name: "更改默认" }));
    fireEvent.change(within(region).getByLabelText("默认供应商"), {
      target: { value: "openrouter" },
    });
    expect(within(region).getByLabelText("默认模型")).toHaveValue(
      "openai/gpt-4o",
    );
    fireEvent.click(within(region).getByRole("button", { name: "设为默认" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("set_default_model", {
        providerId: "openrouter",
        modelId: "openai/gpt-4o",
      }),
    );
    expect(
      JSON.parse(localStorage.getItem("siduo.provider") ?? "{}").value,
    ).toBe("openrouter");
    expect(
      await within(region).findByText("当前默认：OpenRouter / openai/gpt-4o"),
    ).toBeInTheDocument();
    expect(screen.getByText("默认模型已更新")).toBeInTheDocument();
  });

  it("falls back when the default model was removed from its provider", async () => {
    const trimmed = {
      ...openrouter,
      models: [{ name: "openai/gpt-4o-mini", context_limit: 128000 }],
    };
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, trimmed]);
      }
      if (command === "backend_list") {
        return Promise.resolve({ version: 1, activeId: "bundled", profiles: [] });
      }
      if (command === "get_default_model") {
        return Promise.resolve({ providerId: "openrouter", modelId: "removed" });
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    expect(
      await screen.findByText(
        "默认模型已不存在，已回落为 OpenRouter / openai/gpt-4o-mini",
      ),
    ).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("set_default_model", {
      providerId: "openrouter",
      modelId: "openai/gpt-4o-mini",
    });
  });

  it("falls back when the default provider was deleted", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek]);
      }
      if (command === "backend_list") {
        return Promise.resolve({ version: 1, activeId: "bundled", profiles: [] });
      }
      if (command === "get_default_model") {
        return Promise.resolve({ providerId: "openrouter", modelId: "x" });
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    expect(
      await screen.findByText(
        "默认供应商已不存在，已回落为 DeepSeek / deepseek-flash",
      ),
    ).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("set_default_model", {
      providerId: "siduo-deepseek",
      modelId: "deepseek-flash",
    });
  });

  it("lists providers and opens the editor", async () => {
    render(<ModelSettings />);

    expect(await screen.findByText("DeepSeek")).toBeInTheDocument();
    expect(screen.getByText("OpenRouter")).toBeInTheDocument();
    expect(screen.getByText("自定义")).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    expect(screen.getByLabelText("供应商 ID")).toHaveValue("openrouter");
    expect(screen.getByLabelText("供应商 ID")).toBeDisabled();
    expect(screen.getByLabelText("显示名称")).toHaveValue("OpenRouter");
    expect(screen.getByLabelText("API 地址")).toHaveValue(
      "https://openrouter.ai/api/v1/chat/completions",
    );
    expect(screen.getByLabelText("环境变量名")).toHaveValue(
      "OPENROUTER_API_KEY",
    );
    expect(screen.getByLabelText("模型名称 1")).toHaveValue("openai/gpt-4o");
    expect(screen.getByLabelText("GPT")).toHaveTextContent("G");
  });

  it("rejects API key env names the secret broker cannot serve", async () => {
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    fireEvent.change(screen.getByLabelText("环境变量名"), {
      target: { value: "MY-KEY" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "环境变量名只能包含字母、数字和下划线，且不能以数字开头",
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "save_model_provider",
      expect.anything(),
    );
  });

  it("tests the connection and reports latency or a classified error", async () => {
    let fail = false;
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, openrouter]);
      }
      if (command === "backend_list") {
        return Promise.resolve({ version: 1, activeId: "bundled", profiles: [] });
      }
      if (command === "test_model_provider_connection") {
        return Promise.resolve(
          fail
            ? {
                ok: false,
                latencyMs: 15,
                status: 401,
                errorKind: "unauthorized",
                modelCount: 0,
              }
            : {
                ok: true,
                latencyMs: 123,
                status: 200,
                errorKind: null,
                modelCount: 2,
              },
        );
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    expect(
      await screen.findByText("连接成功（123 ms，2 个模型）"),
    ).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("test_model_provider_connection", {
      baseUrl: "https://openrouter.ai/api/v1/chat/completions",
      key: null,
      providerId: "openrouter",
      file: "openrouter.json",
    });

    fail = true;
    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "连接失败：鉴权失败，请检查 API 密钥",
    );
  });

  it("fills the context limit from bundled metadata when the model changes", async () => {
    render(<ModelSettings />);
    await screen.findByText("DeepSeek");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    fireEvent.change(screen.getByLabelText("模型名称 1"), {
      target: { value: "anthropic/claude-sonnet-5" },
    });

    expect(screen.getByLabelText("上下文上限 1")).toHaveValue("200000");
  });

  it("keeps a manually edited context limit", async () => {
    render(<ModelSettings />);
    await screen.findByText("DeepSeek");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    fireEvent.change(screen.getByLabelText("上下文上限 1"), {
      target: { value: "64000" },
    });
    fireEvent.change(screen.getByLabelText("模型名称 1"), {
      target: { value: "anthropic/claude-sonnet-5" },
    });

    expect(screen.getByLabelText("上下文上限 1")).toHaveValue("64000");
  });

  it("rejects invalid reliability numbers before saving", async () => {
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    const cases = [
      { label: "超时（秒）", value: "0", error: "超时（秒）必须是 1 到 86400 之间的整数" },
      { label: "超时（秒）", value: "1.5", error: "超时（秒）必须是 1 到 86400 之间的整数" },
      { label: "重试次数", value: "abc", error: "重试次数必须是 0 到 20 之间的整数" },
      { label: "重试退避初始值（毫秒）", value: "0", error: "重试退避必须是 1 到 3600000 之间的整数" },
      { label: "重试退避上限（毫秒）", value: "4000000", error: "重试退避必须是 1 到 3600000 之间的整数" },
    ];
    for (const testCase of cases) {
      fireEvent.change(screen.getByLabelText(testCase.label), {
        target: { value: testCase.value },
      });
      fireEvent.click(screen.getByRole("button", { name: "保存" }));
      expect(await screen.findByRole("alert")).toHaveTextContent(testCase.error);
      fireEvent.change(screen.getByLabelText(testCase.label), {
        target: { value: "" },
      });
      fireEvent.change(screen.getByLabelText("显示名称"), {
        target: { value: "Dirty" },
      });
      fireEvent.click(screen.getByRole("button", { name: "取消" }));
      const discardDialog = await screen.findByRole("dialog", {
        name: "放弃未保存的更改？",
      });
      fireEvent.click(
        within(discardDialog).getByRole("button", { name: "放弃" }),
      );
      await waitFor(() =>
        expect(screen.queryByLabelText("供应商 ID")).toBeNull(),
      );
      fireEvent.click(
        screen.getByRole("button", { name: "编辑 OpenRouter" }),
      );
    }

    fireEvent.change(screen.getByLabelText("重试退避初始值（毫秒）"), {
      target: { value: "5000" },
    });
    fireEvent.change(screen.getByLabelText("重试退避上限（毫秒）"), {
      target: { value: "1000" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "重试退避初始值不能大于上限",
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "save_model_provider",
      expect.anything(),
    );
  });

  it("clears reliability numbers that the user emptied", async () => {
    render(<ModelSettings />);
    await screen.findByText("DeepSeek");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 DeepSeek" }),
    );

    fireEvent.change(screen.getByLabelText("超时（秒）"), {
      target: { value: "" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_model_provider", {
        provider: expect.objectContaining({
          timeoutSeconds: null,
          maxRetries: 3,
        }),
      }),
    );
  });

  it("saves provider settings and the API key", async () => {
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    fireEvent.change(screen.getByLabelText("API 地址"), {
      target: { value: "https://proxy.example.com/v1/chat/completions" },
    });
    fireEvent.change(screen.getByLabelText("API 密钥"), {
      target: { value: "sk-or" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_model_provider", {
        provider: {
          id: "openrouter",
          displayName: "OpenRouter",
          baseUrl: "https://proxy.example.com/v1/chat/completions",
          apiKeyEnv: "OPENROUTER_API_KEY",
          models: [
            {
              name: "openai/gpt-4o",
              context_limit: 128000,
              original_name: "openai/gpt-4o",
              thinking_preservation_format: "",
            },
          ],
          originalFile: "openrouter.json",
          preservesThinking: true,
          requiresAuth: true,
          timeoutSeconds: 600,
          maxRetries: 3,
          initialRetryIntervalMs: null,
          maxRetryIntervalMs: null,
        },
      }),
    );
    expect(invoke).toHaveBeenCalledWith("set_model_provider_key", {
      id: "openrouter",
      key: "sk-or",
      file: "openrouter.json",
    });
    expect(
      screen.getByText("配置已更新；将在下次使用 goose（内置）时生效"),
    ).toBeInTheDocument();
  });

  it("adds a custom provider", async () => {
    render(<ModelSettings />);
    await screen.findByText("DeepSeek");
    fireEvent.click(screen.getByRole("button", { name: "添加模型供应商" }));

    fireEvent.change(screen.getByLabelText("供应商 ID"), {
      target: { value: "myprovider" },
    });
    fireEvent.change(screen.getByLabelText("显示名称"), {
      target: { value: "My Provider" },
    });
    fireEvent.change(screen.getByLabelText("API 地址"), {
      target: { value: "https://x.example/v1/chat/completions" },
    });
    fireEvent.change(screen.getByLabelText("环境变量名"), {
      target: { value: "MY_PROVIDER_KEY" },
    });
    fireEvent.change(screen.getByLabelText("模型名称 1"), {
      target: { value: "m1" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_model_provider", {
        provider: {
          id: "myprovider",
          displayName: "My Provider",
          baseUrl: "https://x.example/v1/chat/completions",
          apiKeyEnv: "MY_PROVIDER_KEY",
          models: [
            {
              name: "m1",
              context_limit: null,
              original_name: null,
              thinking_preservation_format: "",
            },
          ],
          originalFile: null,
          preservesThinking: true,
          requiresAuth: true,
          timeoutSeconds: 600,
          maxRetries: 3,
          initialRetryIntervalMs: 1000,
          maxRetryIntervalMs: 30000,
        },
      }),
    );
  });

  it("starts a new provider from a template and flags loopback http", async () => {
    render(<ModelSettings />);
    await screen.findByText("DeepSeek");
    fireEvent.click(screen.getByRole("button", { name: "添加模型供应商" }));

    fireEvent.click(screen.getByRole("button", { name: "Azure OpenAI" }));
    expect(screen.getByLabelText("API 地址")).toHaveValue(
      "https://YOUR-RESOURCE.openai.azure.com/openai/deployments/YOUR-DEPLOYMENT/chat/completions?api-version=2024-06-01",
    );

    fireEvent.click(screen.getByRole("button", { name: "Ollama (local)" }));
    expect(screen.getByLabelText("供应商 ID")).toHaveValue("ollama");
    expect(screen.getByLabelText("API 地址")).toHaveValue(
      "http://127.0.0.1:11434/v1/chat/completions",
    );
    expect(
      screen.getByText(
        "本机回环地址允许使用明文 http；密钥只会发往本机。",
      ),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("需要 API 密钥")).not.toBeChecked();
    fireEvent.change(screen.getByLabelText("API 密钥"), {
      target: { value: "sk-local" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_model_provider", {
        provider: expect.objectContaining({
          id: "ollama",
          requiresAuth: false,
          baseUrl: "http://127.0.0.1:11434/v1/chat/completions",
        }),
      }),
    );
  });

  it("saves thinking preservation settings", async () => {
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    fireEvent.change(
      screen.getByLabelText("思考回放格式 1"),
      { target: { value: "content_xml" } },
    );
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_model_provider", {
        provider: expect.objectContaining({
          preservesThinking: true,
          models: [
            expect.objectContaining({
              name: "openai/gpt-4o",
              thinking_preservation_format: "content_xml",
            }),
          ],
        }),
      }),
    );
  });

  it("retries the API key after the provider configuration was already saved", async () => {
    let keyAttempts = 0;
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, openrouter]);
      }
      if (command === "save_model_provider") {
        return Promise.resolve(undefined);
      }
      if (command === "set_model_provider_key") {
        keyAttempts += 1;
        if (keyAttempts === 1) {
          return Promise.reject(new Error("credential store busy"));
        }
        return Promise.resolve(undefined);
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    await screen.findByText("DeepSeek");
    fireEvent.click(screen.getByRole("button", { name: "添加模型供应商" }));
    fireEvent.change(screen.getByLabelText("供应商 ID"), {
      target: { value: "myprovider" },
    });
    fireEvent.change(screen.getByLabelText("显示名称"), {
      target: { value: "My Provider" },
    });
    fireEvent.change(screen.getByLabelText("API 密钥"), {
      target: { value: "sk-retry" },
    });
    fireEvent.change(screen.getByLabelText("API 地址"), {
      target: { value: "https://x.example/v1/chat/completions" },
    });
    fireEvent.change(screen.getByLabelText("环境变量名"), {
      target: { value: "MY_PROVIDER_KEY" },
    });
    fireEvent.change(screen.getByLabelText("模型名称 1"), {
      target: { value: "m1" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "credential store busy",
    );
    expect(
      screen.getByText("供应商配置已保存，可重试保存 API 密钥"),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("供应商 ID")).toBeDisabled();

    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() =>
      expect(
        screen.getByText("配置已更新；将在下次使用 goose（内置）时生效"),
      ).toBeInTheDocument(),
    );
    const saves = invoke.mock.calls.filter(
      ([command]) => command === "save_model_provider",
    );
    expect(saves).toHaveLength(2);
    expect(
      (saves[1]?.[1] as { provider: { originalFile: string } }).provider
        .originalFile,
    ).toBe("myprovider.json");
    const keys = invoke.mock.calls.filter(
      ([command]) => command === "set_model_provider_key",
    );
    expect(keys).toHaveLength(2);
    expect(keys[1]?.[1]).toEqual({
      id: "myprovider",
      key: "sk-retry",
      file: "myprovider.json",
    });
  });

  it("clears a configured provider key", async () => {
    render(<ModelSettings />);
    await screen.findByText("DeepSeek");
    fireEvent.click(screen.getByRole("button", { name: "编辑 DeepSeek" }));
    fireEvent.click(screen.getByRole("button", { name: "清除密钥" }));
    const dialog = await screen.findByRole("dialog", {
      name: "清除该供应商的 API 密钥？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("clear_model_provider_key", {
        id: "siduo-deepseek",
        file: "deepseek.json",
      }),
    );
  });

  it("disables save while a save is in flight and ignores repeated clicks", async () => {
    let resolveSave: (() => void) | undefined;
    let saveCalls = 0;
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, openrouter]);
      }
      if (command === "backend_list") {
        return Promise.resolve({ version: 1, activeId: "bundled", profiles: [] });
      }
      if (command === "save_model_provider") {
        saveCalls += 1;
        return new Promise<void>((resolve) => {
          resolveSave = resolve;
        });
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    const saveButton = screen.getByRole("button", { name: "保存" });
    fireEvent.click(saveButton);
    expect(saveButton).toBeDisabled();
    fireEvent.click(saveButton);
    expect(saveCalls).toBe(1);

    await act(async () => {
      resolveSave?.();
    });
    await waitFor(() =>
      expect(screen.queryByLabelText("供应商 ID")).toBeNull(),
    );
  });

  it("asks before discarding unsaved provider edits", async () => {
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );
    fireEvent.change(screen.getByLabelText("显示名称"), {
      target: { value: "Changed" },
    });
    fireEvent.click(screen.getByRole("button", { name: "取消" }));

    const dialog = await screen.findByRole("dialog", {
      name: "放弃未保存的更改？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "放弃" }));
    await waitFor(() =>
      expect(screen.queryByLabelText("供应商 ID")).toBeNull(),
    );
    expect(screen.getByText("OpenRouter")).toBeInTheDocument();
  });

  it("exports providers to the clipboard and imports pasted JSON", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, openrouter]);
      }
      if (command === "backend_list") {
        return Promise.resolve({ version: 1, activeId: "bundled", profiles: [] });
      }
      if (command === "export_model_providers") {
        return Promise.resolve(
          JSON.stringify({ version: 1, providers: [{ id: "openrouter" }] }),
        );
      }
      if (command === "import_model_providers") {
        return Promise.resolve({ imported: 1, skipped: [] });
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");

    fireEvent.click(
      screen.getByRole("button", { name: "导出供应商配置" }),
    );
    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith(
        JSON.stringify({ version: 1, providers: [{ id: "openrouter" }] }),
      ),
    );
    expect(
      await screen.findByText("供应商配置已复制到剪贴板（不含密钥）"),
    ).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "导入供应商配置" }),
    );
    fireEvent.change(screen.getByLabelText("粘贴供应商配置 JSON"), {
      target: { value: '{"providers":[]}' },
    });
    fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("import_model_providers", {
        payload: '{"providers":[]}',
      }),
    );
    expect(
      await screen.findByText("已导入 1 个供应商"),
    ).toBeInTheDocument();
  });

  it("resets a built-in provider to its preset defaults after confirmation", async () => {
    render(<ModelSettings />);
    await screen.findByText("DeepSeek");
    fireEvent.click(
      screen.getByRole("button", { name: "恢复 DeepSeek 的默认配置" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "恢复 DeepSeek 的预置默认配置？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "恢复" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("reset_model_provider", {
        file: "deepseek.json",
      }),
    );
  });

  it("lists corrupt provider files and lets the user delete them", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") return Promise.resolve([deepseek]);
      if (command === "backend_list") {
        return Promise.resolve({ version: 1, activeId: "bundled", profiles: [] });
      }
      if (command === "list_invalid_model_providers") {
        return Promise.resolve([
          {
            file: "broken.json",
            reason:
              "siduo.provider.config_unparsable\u001fexpected value at line 1",
          },
        ]);
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);

    const section = await screen.findByRole("region", {
      name: "损坏的供应商配置文件",
    });
    expect(section).toHaveTextContent("broken.json");
    expect(section).toHaveTextContent(
      "供应商配置文件不是有效的 JSON：expected value at line 1",
    );

    fireEvent.click(
      screen.getByRole("button", { name: "删除损坏的文件 broken.json" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "删除损坏的供应商文件“broken.json”？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("delete_invalid_model_provider", {
        file: "broken.json",
      }),
    );
  });

  it("shows a localized error when deleting a provider fails", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, openrouter]);
      }
      if (command === "backend_list") {
        return Promise.resolve({ version: 1, activeId: "bundled", profiles: [] });
      }
      if (command === "delete_model_provider") {
        return Promise.reject(
          new Error("siduo.provider.delete_failed\u001faccess denied"),
        );
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "删除 OpenRouter" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "删除模型供应商“OpenRouter”？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "删除供应商文件失败：access denied",
    );
  });

  it("deletes a custom provider after confirmation", async () => {
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");

    fireEvent.click(
      screen.getByRole("button", { name: "删除 OpenRouter" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "删除模型供应商“OpenRouter”？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("delete_model_provider", {
        id: "openrouter",
        file: "openrouter.json",
      }),
    );
  });

  it("fetches models and adds the selected ones with context limits", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, openrouter]);
      }
      if (command === "backend_list") {
        return Promise.resolve({
          version: 1,
          activeId: "bundled",
          profiles: [],
        });
      }
      if (command === "fetch_provider_models") {
        return Promise.resolve([
          { id: "openai/gpt-4o", contextLimit: 128000 },
          { id: "anthropic/claude-sonnet-5", contextLimit: null },
          { id: "my-local-model", contextLimit: 64000 },
        ]);
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    fireEvent.change(screen.getByLabelText("API 密钥"), {
      target: { value: "sk-or" },
    });
    fireEvent.click(screen.getByRole("button", { name: "拉取模型" }));

    const group = await screen.findByRole("group", { name: "可拉取的模型" });
    expect(group).toHaveTextContent("上下文 128000");
    expect(invoke).toHaveBeenCalledWith("fetch_provider_models", {
      baseUrl: "https://openrouter.ai/api/v1/chat/completions",
      key: "sk-or",
      providerId: "openrouter",
      file: "openrouter.json",
    });
    expect(
      screen.getByRole("checkbox", { name: "选择模型 openai/gpt-4o" }),
    ).toBeDisabled();
    expect(screen.getByText("已添加")).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("checkbox", {
        name: "选择模型 anthropic/claude-sonnet-5",
      }),
    );
    fireEvent.click(
      screen.getByRole("checkbox", { name: "选择模型 my-local-model" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "添加所选" }));

    expect(screen.getByLabelText("模型名称 2")).toHaveValue(
      "anthropic/claude-sonnet-5",
    );
    expect(screen.getByLabelText("上下文上限 2")).toHaveValue("200000");
    expect(screen.getByLabelText("模型名称 3")).toHaveValue("my-local-model");
    expect(screen.getByLabelText("上下文上限 3")).toHaveValue("64000");
    expect(screen.getByLabelText("模型名称 1")).toHaveValue("openai/gpt-4o");
    expect(screen.getByText("接口返回")).toBeInTheDocument();
    expect(screen.getByText("本地建议")).toBeInTheDocument();
    expect(screen.getByText("手动")).toBeInTheDocument();
  });

  it("shows a fetch error without discarding the model catalog", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, openrouter]);
      }
      if (command === "backend_list") {
        return Promise.resolve({
          version: 1,
          activeId: "bundled",
          profiles: [],
        });
      }
      if (command === "fetch_provider_models") {
        return Promise.reject(new Error("拉取模型失败：HTTP 401"));
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );

    fireEvent.click(screen.getByRole("button", { name: "拉取模型" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "拉取模型失败：HTTP 401",
    );
    expect(screen.getByLabelText("模型名称 1")).toHaveValue("openai/gpt-4o");
  });

  it("shows hand-edited model fields read-only", async () => {
    const withExtra = {
      ...openrouter,
      models: [
        {
          name: "openai/gpt-4o",
          context_limit: 128000,
          extra_fields: ["request_params", "supports_vision"],
        },
      ],
    };
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek, withExtra]);
      }
      if (command === "backend_list") {
        return Promise.resolve({ version: 1, activeId: "bundled", profiles: [] });
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);
    await screen.findByText("OpenRouter");
    fireEvent.click(
      screen.getByRole("button", { name: "编辑 OpenRouter" }),
    );
    expect(
      screen.getByText("保留的手改字段：request_params, supports_vision"),
    ).toBeInTheDocument();
  });

  it("explains external backends and shows their last-known models", async () => {
    backendState.backendStatus = {
      generation: 1,
      activeId: "claude",
      kind: "stdio",
      state: "ready",
    };
    saveBackendModels("claude", [
      {
        id: "model",
        options: [
          { value: "claude-sonnet-5", name: "Sonnet 5" },
          { value: "claude-opus-5", name: "Opus 5" },
        ],
      },
    ]);
    invoke.mockImplementation((command: string) => {
      if (command === "list_model_providers") {
        return Promise.resolve([deepseek]);
      }
      if (command === "backend_list") {
        return Promise.resolve({
          version: 1,
          activeId: "claude",
          profiles: [
            {
              id: "bundled",
              name: "goose",
              transport: { kind: "bundled" },
              builtin: true,
              trusted: true,
              providerConfig: true,
            },
            {
              id: "claude",
              name: "Claude Code",
              transport: {
                kind: "stdio",
                command: "npx",
                args: ["-y", "@agentclientprotocol/claude-agent-acp@0.116.0"],
                cwd: "",
                envNames: [],
              },
              builtin: false,
              trusted: true,
              providerConfig: false,
              preset: "claude-code",
            },
            {
              id: "codex",
              name: "Codex",
              transport: {
                kind: "stdio",
                command: "npx",
                args: ["-y", "@agentclientprotocol/codex-acp@2.13.0"],
                cwd: "",
                envNames: [],
              },
              builtin: false,
              trusted: true,
              providerConfig: false,
              preset: "codex",
            },
          ],
        });
      }
      return Promise.resolve(undefined);
    });
    render(<ModelSettings />);

    const section = await screen.findByRole("region", {
      name: "其他后端",
    });
    expect(section).toHaveTextContent("其他后端（由各自 CLI 自行配置）");
    expect(section).toHaveTextContent("当前活动后端");
    expect(section).toHaveTextContent(
      "需要先登录 Claude CLI；订阅额度与 Agent SDK 计费不同，请按需选择。",
    );
    expect(section).toHaveTextContent("上次会话中该后端返回的模型：");
    expect(section).toHaveTextContent("Sonnet 5");
    expect(section).toHaveTextContent("Opus 5");
    expect(section).toHaveTextContent(
      "需要 Codex 登录；适配器会启动并固定自己的 codex app-server 版本。",
    );
    expect(section).toHaveTextContent(
      "尚未记录到模型列表；连接并在该后端建立会话后会自动显示。",
    );
  });
});
