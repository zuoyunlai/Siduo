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
import { setNativeSkillTargetsForTest } from "./nativeSkills";

describe("useNativeSkillScope", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    setNativeSkillTargetsForTest(null);
  });
  afterEach(() => cleanup());

  it("resolves the host scope for the active workspace", async () => {
    const scope = {
      preset: "claude-code",
      displayName: "Claude Code",
      projectDir: ".claude/skills",
      globalDir: "~/.claude/skills",
    };
    const targets = [
      {
        preset: "claude-code",
        displayName: "Claude Code",
        projectDir: ".claude/skills",
        globalDir: "~/.claude/skills",
        projectable: true,
        projectionDir: ".claude/skills",
        bindingId: "claude-code",
        nativeSwitch: true,
      },
    ];
    invokeMock.mockImplementation(async (command: unknown) =>
      command === "native_skill_targets" ? targets : scope,
    );

    const { result } = renderHook(() => useNativeSkillScope("G:\\work"));
    expect(result.current.loading).toBe(true);
    await waitFor(() => expect(result.current.scope).toEqual(scope));
    await waitFor(() => expect(result.current.targets).toEqual(targets));
    expect(result.current.loading).toBe(false);
  });

  it("settles to no scope when the host reports none", async () => {
    invokeMock.mockResolvedValue(null);
    const { result } = renderHook(() => useNativeSkillScope("G:\\work"));
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.scope).toBeNull();
  });
});
