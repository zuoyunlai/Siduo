import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import {
  hydrateDefaultModelFromBackend,
  loadLastModel,
  loadLastProvider,
  persistDefaultModel,
} from "./providers";

describe("default model persistence", () => {
  beforeEach(() => {
    localStorage.clear();
    invokeMock.mockReset();
  });
  afterEach(() => {
    localStorage.clear();
  });

  it("writes the default provider and model through the Rust command", async () => {
    invokeMock.mockResolvedValue(undefined);
    await persistDefaultModel("siduo-glm", "glm-4-plus");
    expect(invokeMock).toHaveBeenCalledWith("set_default_model", {
      providerId: "siduo-glm",
      modelId: "glm-4-plus",
    });
  });

  it("hydrates the local cache from the Rust-stored default model", async () => {
    invokeMock.mockResolvedValue({
      providerId: "siduo-qwen",
      modelId: "qwen-plus",
    });
    await hydrateDefaultModelFromBackend();
    expect(loadLastProvider()).toBe("siduo-qwen");
    expect(loadLastModel("siduo-qwen")).toBe("qwen-plus");
  });

  it("keeps the local cache when the backend read fails", async () => {
    localStorage.setItem(
      "siduo.provider",
      JSON.stringify({ version: 1, value: "siduo-glm" }),
    );
    invokeMock.mockRejectedValue(new Error("unavailable"));
    await hydrateDefaultModelFromBackend();
    expect(loadLastProvider()).toBe("siduo-glm");
  });
});
