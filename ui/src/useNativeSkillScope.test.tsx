import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, renderHook, waitFor } from "@testing-library/react";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => true,
}));

vi.mock("./state/store", () => ({
  useAppStore: (selector: (state: { backendStatus: null }) => unknown) =>
    selector({ backendStatus: null }),
}));

import { useNativeSkillScope } from "./useNativeSkillScope";

describe("useNativeSkillScope", () => {
  beforeEach(() => invokeMock.mockReset());
  afterEach(() => cleanup());

  it("resolves the host scope for the active workspace", async () => {
    const scope = {
      preset: "claude-code",
      projectDir: ".claude/skills",
      globalDir: "~/.claude/skills",
    };
    invokeMock.mockResolvedValue(scope);

    const { result } = renderHook(() => useNativeSkillScope("G:\\work"));
    expect(result.current.loading).toBe(true);
    await waitFor(() => expect(result.current.scope).toEqual(scope));
    expect(result.current.loading).toBe(false);
  });

  it("settles to no scope when the host reports none", async () => {
    invokeMock.mockResolvedValue(null);
    const { result } = renderHook(() => useNativeSkillScope("G:\\work"));
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.scope).toBeNull();
  });
});
