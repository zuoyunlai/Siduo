import { beforeEach, describe, expect, it } from "vitest";
import {
  configuredProviderIds,
  loadLastModel,
  loadLastProvider,
  pickDefaultProvider,
  saveLastModel,
  saveLastProvider,
  visibleProviderOptions,
} from "./providers";

describe("configuredProviderIds", () => {
  it("keeps only providers with a saved API key", () => {
    expect(
      [
        ...configuredProviderIds([
          { id: "siduo-deepseek", hasKey: true },
          { id: "siduo-qwen", hasKey: false },
          { id: "custom" },
        ]),
      ],
    ).toEqual(["siduo-deepseek"]);
  });
});

describe("pickDefaultProvider", () => {
  const providers = [
    { id: "siduo-deepseek", hasKey: false },
    { id: "siduo-qwen", hasKey: true },
    { id: "siduo-glm", hasKey: true },
  ];

  it("keeps the current provider when it has a key", () => {
    expect(pickDefaultProvider(providers, "siduo-glm")).toBe("siduo-glm");
  });

  it("falls back to the first keyed provider when the current one has none", () => {
    expect(pickDefaultProvider(providers, "siduo-deepseek")).toBe("siduo-qwen");
  });

  it("keeps the current provider when nothing has a key", () => {
    expect(
      pickDefaultProvider(
        [{ id: "siduo-deepseek", hasKey: false }],
        "siduo-deepseek",
      ),
    ).toBe("siduo-deepseek");
  });
});

describe("visibleProviderOptions", () => {
  const options = [
    { value: "siduo-deepseek", name: "DeepSeek" },
    { value: "anthropic", name: "Anthropic" },
    { value: "siduo-glm", name: "GLM" },
  ];

  it("keeps configured providers and the current one", () => {
    expect(
      visibleProviderOptions(
        options,
        new Set(["siduo-deepseek"]),
        "siduo-glm",
      ),
    ).toEqual([options[0], options[2]]);
  });

  it("does not filter before the configured list is loaded", () => {
    expect(visibleProviderOptions(options, null, "anthropic")).toEqual(options);
  });
});

describe("provider preferences", () => {  beforeEach(() => {
    localStorage.clear();
  });

  it("persists the last model per provider", () => {
    saveLastModel("siduo-glm", "glm-4-plus");
    saveLastProvider("siduo-glm");

    expect(loadLastModel("siduo-glm")).toBe("glm-4-plus");
    expect(loadLastModel("siduo-deepseek")).toBeNull();
    expect(loadLastProvider()).toBe("siduo-glm");
  });

  it("migrates legacy per-provider model keys", () => {
    localStorage.setItem("siduo.model.siduo-glm", "glm-4-plus");

    expect(loadLastModel("siduo-glm")).toBe("glm-4-plus");
    const stored = JSON.parse(
      localStorage.getItem("siduo.lastModels") ?? "{}",
    ).value;
    expect(stored["siduo-glm"]).toBe("glm-4-plus");
  });
});
