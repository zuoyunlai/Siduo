import { beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock, tauri } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  tauri: { value: true },
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => tauri.value,
}));

import {
  cachedNativeSkillTargets,
  exportNativeSkill,
  exportNativeSkillWithFiles,
  listNativeSkills,
  loadNativeSkillTargets,
  nativeSkillBackendName,
  nativeSkillScope,
  setNativeSkillTargetsForTest,
  skillPageDisabled,
  type NativeSkillProviderState,
  type NativeSkillTarget,
} from "./nativeSkills";

const provider = (
  overrides: Partial<NativeSkillProviderState>,
): NativeSkillProviderState => ({
  loading: false,
  scope: null,
  targets: [],
  ...overrides,
});

const claudeTarget: NativeSkillTarget = {
  preset: "claude-code",
  displayName: "Claude Code",
  projectDir: ".claude/skills",
  globalDir: "~/.claude/skills",
  projectable: true,
  projectionDir: ".claude/skills",
  bindingId: "claude-code",
  nativeSwitch: true,
};

describe("native skill gating", () => {
  it("disables the page only when goose skills are off and no host scope exists", () => {
    expect(skillPageDisabled("off", provider({}))).toBe(true);
    expect(skillPageDisabled("off", provider({ loading: true }))).toBe(false);
    expect(
      skillPageDisabled(
        "off",
        provider({
          scope: {
            preset: "claude-code",
            projectDir: ".claude/skills",
            globalDir: "~/.claude/skills",
          },
        }),
      ),
    ).toBe(false);
    expect(skillPageDisabled("on", provider({}))).toBe(false);
    expect(skillPageDisabled("unknown", provider({}))).toBe(false);
  });

  it("resolves display names from the exported targets table, not a switch", () => {
    const newPreset: NativeSkillTarget = {
      preset: "brand-new",
      displayName: "Brand New CLI",
      projectDir: ".brand/skills",
      globalDir: "~/.brand/skills",
      projectable: false,
      projectionDir: null,
      bindingId: null,
      nativeSwitch: false,
    };
    setNativeSkillTargetsForTest([claudeTarget, newPreset]);

    expect(nativeSkillBackendName("claude-code")).toBe("Claude Code");
    // A preset that only exists in exported data (no UI code change) still
    // gets its display name from the table.
    expect(nativeSkillBackendName("brand-new")).toBe("Brand New CLI");
    expect(nativeSkillBackendName("brand-new", [newPreset])).toBe(
      "Brand New CLI",
    );
    // Unknown presets and missing exports fall back without crashing.
    expect(nativeSkillBackendName("other")).toBe("other");
    setNativeSkillTargetsForTest(null);
    expect(cachedNativeSkillTargets()).toEqual([]);
    expect(nativeSkillBackendName("claude-code")).toBe("claude-code");
    expect(nativeSkillBackendName("claude-code", [], "Scope Label")).toBe(
      "Scope Label",
    );
    expect(nativeSkillBackendName("")).toBe("");
  });
});

describe("native skill targets IPC", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    tauri.value = true;
    setNativeSkillTargetsForTest(null);
  });

  it("loads the exported targets once into the module cache", async () => {
    const newPreset: NativeSkillTarget = {
      preset: "brand-new",
      displayName: "Brand New CLI",
      projectDir: ".brand/skills",
      globalDir: "~/.brand/skills",
      projectable: false,
      projectionDir: null,
      bindingId: null,
      nativeSwitch: false,
    };
    invokeMock.mockResolvedValue([claudeTarget, newPreset]);

    const first = await loadNativeSkillTargets();
    expect(first).toHaveLength(2);
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith("native_skill_targets");
    expect(cachedNativeSkillTargets()).toEqual([claudeTarget, newPreset]);
    expect(nativeSkillBackendName("brand-new")).toBe("Brand New CLI");

    const second = await loadNativeSkillTargets();
    expect(second).toEqual(first);
    expect(invokeMock).toHaveBeenCalledTimes(1);
  });

  it("filters malformed rows and tolerates missing optional fields", async () => {
    invokeMock.mockResolvedValue([
      { preset: "broken" },
      {
        preset: "minimal",
        displayName: "Minimal",
        projectDir: ".minimal/skills",
        globalDir: "~/.minimal/skills",
      },
    ]);

    const targets = await loadNativeSkillTargets();
    expect(targets).toEqual([
      {
        preset: "minimal",
        displayName: "Minimal",
        projectDir: ".minimal/skills",
        globalDir: "~/.minimal/skills",
        projectable: false,
        projectionDir: null,
        bindingId: null,
        nativeSwitch: false,
      },
    ]);
  });

  it("returns no targets outside Tauri without calling the command", async () => {
    tauri.value = false;
    await expect(loadNativeSkillTargets()).resolves.toEqual([]);
    expect(invokeMock).not.toHaveBeenCalled();
    expect(cachedNativeSkillTargets()).toEqual([]);
  });
});

describe("native skill IPC", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    tauri.value = true;
    setNativeSkillTargetsForTest(null);
  });

  it("returns the reported claude-code scope", async () => {
    const scope = {
      preset: "claude-code",
      displayName: "Claude Code",
      projectDir: ".claude/skills",
      globalDir: "~/.claude/skills",
    };
    invokeMock.mockImplementation(async (command: unknown) =>
      command === "native_skill_targets" ? [claudeTarget] : scope,
    );

    await expect(nativeSkillScope("G:\\work")).resolves.toEqual(scope);
    expect(invokeMock).toHaveBeenCalledWith("native_skill_scope", {
      workspace: "G:\\work",
    });
    // The scope lookup also warms the exported targets cache.
    expect(nativeSkillBackendName("claude-code")).toBe("Claude Code");
  });

  it("treats failures and non-desktop contexts as no native scope", async () => {
    invokeMock.mockRejectedValue(new Error("not supported"));
    await expect(nativeSkillScope("G:\\work")).resolves.toBeNull();

    tauri.value = false;
    invokeMock.mockReset();
    await expect(nativeSkillScope("G:\\work")).resolves.toBeNull();
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("lists entries through the host command", async () => {
    invokeMock.mockResolvedValue([{ name: "demo" }]);
    await expect(listNativeSkills("G:\\work")).resolves.toEqual([
      { name: "demo" },
    ]);
    expect(invokeMock).toHaveBeenCalledWith("native_skill_list", {
      workspace: "G:\\work",
    });
  });

  it("exports the version 1 skill JSON shape", () => {
    const exported = exportNativeSkill({
      type: "skill",
      name: "review",
      description: "review changes",
      content: "body",
      path: "C:\\work\\.claude\\skills\\review",
      global: false,
      writable: true,
    });
    expect(JSON.parse(exported.json)).toEqual({
      version: 1,
      type: "skill",
      name: "review",
      description: "review changes",
      content: "body",
    });
    expect(exported.filename).toBe("review.skill.json");
  });

  it("keeps frontmatter properties in the version 1 export", () => {
    const exported = exportNativeSkill({
      type: "skill",
      name: "review",
      description: "review changes",
      content: "body",
      path: "C:\\work\\.claude\\skills\\review",
      global: false,
      writable: true,
      properties: { model: "haiku", "allowed-tools": "Read" },
    });
    expect(JSON.parse(exported.json)).toEqual({
      version: 1,
      type: "skill",
      name: "review",
      description: "review changes",
      content: "body",
      properties: { model: "haiku", "allowed-tools": "Read" },
    });
  });

  it("includes supporting files in the export only when they exist", () => {
    const entry = {
      type: "skill",
      name: "review",
      description: "review changes",
      content: "body",
      path: "C:\\work\\.claude\\skills\\review",
      global: false,
      writable: true,
      supportingFiles: ["references/a.md"],
    };
    const exported = exportNativeSkill(entry, [
      { path: "references/a.md", content: "guide" },
    ]);
    expect(JSON.parse(exported.json)).toEqual({
      version: 1,
      type: "skill",
      name: "review",
      description: "review changes",
      content: "body",
      supportingFiles: [{ path: "references/a.md", content: "guide" }],
    });
  });

  it("reads supporting file contents through the host command on export", async () => {
    invokeMock.mockResolvedValue([
      { path: "references/a.md", content: "guide" },
      { path: "scripts/run.ps1", content: "run" },
    ]);
    const entry = {
      type: "skill",
      name: "review",
      description: "review changes",
      content: "body",
      path: "C:\\work\\.claude\\skills\\review",
      global: false,
      writable: true,
      supportingFiles: ["references/a.md", "scripts/run.ps1"],
    };
    const exported = await exportNativeSkillWithFiles("G:\\work", entry);
    expect(invokeMock).toHaveBeenCalledWith("native_skill_supporting_files", {
      workspace: "G:\\work",
      path: entry.path,
      global: false,
    });
    expect(JSON.parse(exported.json).supportingFiles).toEqual([
      { path: "references/a.md", content: "guide" },
      { path: "scripts/run.ps1", content: "run" },
    ]);

    invokeMock.mockReset();
    const plain = await exportNativeSkillWithFiles("G:\\work", {
      ...entry,
      supportingFiles: [],
    });
    expect(invokeMock).not.toHaveBeenCalled();
    expect(JSON.parse(plain.json)).toEqual({
      version: 1,
      type: "skill",
      name: "review",
      description: "review changes",
      content: "body",
    });
  });
});
