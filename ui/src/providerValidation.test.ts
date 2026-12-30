import { describe, expect, it } from "vitest";
import validation from "./settings/providerValidationCases.json";
import {
  PROVIDER_LIMITS,
  isLoopbackHttpUrl,
  isValidApiKeyEnv,
  validateProviderDraft,
} from "./providerValidation";

const baseDraft = {
  id: "demo",
  displayName: "Demo",
  baseUrl: "https://example.com/v1/chat/completions",
  apiKeyEnv: "DEMO_API_KEY",
  models: [{ name: "demo-1", contextLimit: "1024" }],
  timeout: "600",
  retries: "3",
  initialInterval: "1000",
  maxInterval: "30000",
};

describe("provider validation rules shared with Rust", () => {
  it("uses the bounds from providerValidationCases.json", () => {
    expect(PROVIDER_LIMITS.timeoutSeconds).toEqual(validation.numbers.timeout);
    expect(PROVIDER_LIMITS.retries).toEqual(validation.numbers.retries);
    expect(PROVIDER_LIMITS.retryIntervalMs).toEqual(
      validation.numbers.retryInterval,
    );
    expect(PROVIDER_LIMITS.maxModels).toBe(validation.limits.maxModels);
    expect(PROVIDER_LIMITS.maxFileBytes).toBe(validation.limits.maxFileBytes);
  });

  it.each(validation.apiKeyEnv.valid)("accepts env name %j", (name) => {
    expect(isValidApiKeyEnv(name)).toBe(true);
  });

  it.each(validation.apiKeyEnv.invalid)("rejects env name %j", (name) => {
    expect(isValidApiKeyEnv(name)).toBe(false);
  });

  it("accepts the boundary values for numeric fields", () => {
    const { timeout, retries, retryInterval } = validation.numbers;
    expect(
      validateProviderDraft({
        ...baseDraft,
        timeout: String(timeout.min),
        retries: String(retries.min),
        initialInterval: String(retryInterval.min),
        maxInterval: String(retryInterval.min),
      }),
    ).toBeNull();
    expect(
      validateProviderDraft({
        ...baseDraft,
        timeout: String(timeout.max),
        retries: String(retries.max),
        initialInterval: String(retryInterval.max),
        maxInterval: String(retryInterval.max),
      }),
    ).toBeNull();
    expect(
      validateProviderDraft({ ...baseDraft, timeout: String(timeout.max + 1) }),
    ).not.toBeNull();
    expect(
      validateProviderDraft({ ...baseDraft, retries: String(retries.max + 1) }),
    ).not.toBeNull();
    expect(
      validateProviderDraft({
        ...baseDraft,
        initialInterval: String(retryInterval.max + 1),
      }),
    ).not.toBeNull();
  });

  it("detects plaintext loopback http URLs", () => {
    expect(
      isLoopbackHttpUrl("http://127.0.0.1:11434/v1/chat/completions"),
    ).toBe(true);
    expect(isLoopbackHttpUrl("http://localhost:11434/v1")).toBe(true);
    expect(isLoopbackHttpUrl("http://[::1]:11434/v1")).toBe(true);
    expect(isLoopbackHttpUrl("https://127.0.0.1/v1")).toBe(false);
    expect(isLoopbackHttpUrl("http://example.com/v1")).toBe(false);
  });

  it("rejects duplicate model names", () => {
    expect(
      validateProviderDraft({
        ...baseDraft,
        models: [
          { name: "m", contextLimit: "" },
          { name: "m", contextLimit: "" },
        ],
      }),
    ).toBe("模型名称重复：m");
  });
});
