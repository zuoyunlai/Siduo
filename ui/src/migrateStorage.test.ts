import { beforeEach, describe, expect, it, vi } from "vitest";

describe("migrateStorage", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.resetModules();
  });

  it("moves legacy keys and rewrites provider ids", async () => {
    localStorage.setItem("rustcode.provider", "rustcode-glm");
    localStorage.setItem("rustcode.model.rustcode-glm", "glm-4-plus");
    localStorage.setItem("rustcode.workspace", "G:\\work");

    await import("./migrateStorage");

    expect(localStorage.getItem("siduo.provider")).toBe("siduo-glm");
    expect(localStorage.getItem("siduo.model.siduo-glm")).toBe("glm-4-plus");
    expect(localStorage.getItem("siduo.workspace")).toBe("G:\\work");
  });

  it("keeps an existing new key", async () => {
    localStorage.setItem("rustcode.provider", "rustcode-glm");
    localStorage.setItem("siduo.provider", "siduo-deepseek");

    await import("./migrateStorage");

    expect(localStorage.getItem("siduo.provider")).toBe("siduo-deepseek");
  });
});
