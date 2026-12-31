import { describe, expect, it } from "vitest";
import {
  normalizeModelId,
  providerAdvertised,
  resolveModelId,
} from "./storeHelpers";

// Shaped like an external agent's own config options: it registers `openai`
// and appends the context hint `[1M]` to the model's display name.
const EXTERNAL_OPTIONS = [
  {
    id: "provider",
    type: "select",
    currentValue: "openai",
    options: [{ value: "openai", name: "OpenAI" }],
  },
  {
    id: "model",
    type: "select",
    currentValue: "deepseek-flash",
    options: [
      { value: "deepseek-flash", name: "deepseek-flash[1M]" },
      { value: "deepseek-v4-pro", name: "DeepSeek V4 Pro" },
    ],
  },
];

describe("normalizeModelId", () => {
  it("strips a display suffix from a model id", () => {
    expect(normalizeModelId("deepseek-flash[1M]")).toBe("deepseek-flash");
    expect(normalizeModelId(" deepseek-flash [1M] ")).toBe("deepseek-flash");
    expect(normalizeModelId("deepseek-flash[a][b]")).toBe("deepseek-flash");
  });

  it("keeps ids that carry no suffix", () => {
    expect(normalizeModelId("deepseek-flash")).toBe("deepseek-flash");
    expect(normalizeModelId("   ")).toBe("");
  });
});

describe("providerAdvertised", () => {
  it("accepts only providers the backend itself lists", () => {
    expect(providerAdvertised(EXTERNAL_OPTIONS, "openai")).toBe(true);
    expect(providerAdvertised(EXTERNAL_OPTIONS, "siduo-deepseek")).toBe(false);
  });

  it("rejects everything when the backend lists no providers", () => {
    expect(providerAdvertised([], "openai")).toBe(false);
    expect(providerAdvertised(null, "openai")).toBe(false);
    expect(providerAdvertised(EXTERNAL_OPTIONS, "  ")).toBe(false);
  });
});

describe("resolveModelId", () => {
  it("maps a suffixed model id onto the backend's own value", () => {
    expect(resolveModelId(EXTERNAL_OPTIONS, "deepseek-flash[1M]")).toBe(
      "deepseek-flash",
    );
    expect(resolveModelId(EXTERNAL_OPTIONS, "DeepSeek V4 Pro")).toBe(
      "deepseek-v4-pro",
    );
  });

  it("drops the suffix even when the backend advertises it as the value", () => {
    const suffixed = [
      { id: "model", options: [{ value: "deepseek-flash[1M]" }] },
    ];
    expect(resolveModelId(suffixed, "deepseek-flash[1M]")).toBe(
      "deepseek-flash",
    );
  });

  it("has nothing to send for an empty id", () => {
    expect(resolveModelId(EXTERNAL_OPTIONS, "")).toBe("");
    expect(resolveModelId(EXTERNAL_OPTIONS, "  ")).toBe("");
  });
});
