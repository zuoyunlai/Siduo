import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "./i18n";
import { PROVIDER_ERROR_CODES, providerErrorText } from "./providerErrors";

afterEach(() => setLanguage("zh"));

describe("providerErrorText", () => {
  it("has an English translation for every provider error code", () => {
    expect(PROVIDER_ERROR_CODES.length).toBeGreaterThan(30);
    for (const code of PROVIDER_ERROR_CODES) {
      const raw = `siduo.provider.${code}\u001f示例`;
      setLanguage("zh");
      const zh = providerErrorText(raw);
      expect(zh, code).not.toBe(raw);
      setLanguage("en");
      const en = providerErrorText(raw);
      expect(en, code).not.toBe(zh);
      expect(en, code).not.toBe(raw);
    }
    setLanguage("zh");
  });

  it("translates a coded error with its detail", () => {
    const raw = "siduo.provider.provider_exists\u001fopenrouter";
    expect(providerErrorText(new Error(raw))).toBe("供应商 ID 已存在：openrouter");
    setLanguage("en");
    expect(providerErrorText(raw)).toBe("Provider ID already exists: openrouter");
  });

  it("passes raw errors and unknown codes through", () => {
    expect(providerErrorText(new Error("credential store busy"))).toBe(
      "credential store busy",
    );
    expect(providerErrorText("siduo.provider.unknown_code\u001fx")).toBe(
      "siduo.provider.unknown_code\u001fx",
    );
  });
});
