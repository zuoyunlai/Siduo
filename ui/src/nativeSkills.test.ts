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
  exportNativeSkill,
  exportNativeSkillWithFiles,
  listNativeSkills,
  nativeSkillBackendName,
  nativeSkillScope,
  skillPageDisabled,
} from "./nativeSkills";

describe("native skill gating", () => {
  it("disables the page only when goose skills are off and no host scope exists", () => {
    expect(skillPageDisabled("off", { loading: false, scope: null })).toBe(true);
    expect(skillPageDisabled("off", { loading: true, scope: null })).toBe(false);
    expect(
      skillPageDisabled("off", {
        loading: false,
        scope: {
          preset: "claude-code",
          projectDir: ".claude/skills",
          globalDir: "~/.claude/skills",
        },
      }),
    ).toBe(false);
    expect(skillPageDisabled("on", { loading: false, scope: null })).toBe(false);
    expect(skillPageDisabled("unknown", { loading: false, scope: null })).toBe(
      false,
    );
  });

  it("labels the verified native backends", () => {
    expect(nativeSkillBackendName("claude-code")).toBe("Claude Code");
    expect(nativeSkillBackendName("codex")).toBe("Codex");
    expect(nativeSkillBackendName("gemini")).toBe("Gemini CLI");
    expect(nativeSkillBackendName("qwen-code")).toBe("Qwen Code");
    expect(nativeSkillBackendName("kimi")).toBe("Kimi Code");
    expect(nativeSkillBackendName("qoder")).toBe("Qoder");
    expect(nativeSkillBackendName("codebuddy")).toBe("CodeBuddy");
    expect(nativeSkillBackendName("other")).toBe("other");
  });
});

describe("native skill IPC", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    tauri.value = true;
  });

  it("returns the reported claude-code scope", async () => {
    const scope = {
      preset: "claude-code",
      projectDir: ".claude/skills",
      globalDir: "~/.claude/skills",
    };
    invokeMock.mockResolvedValue(scope);

    await expect(nativeSkillScope("G:\\work")).resolves.toEqual(scope);
    expect(invokeMock).toHaveBeenCalledWith("native_skill_scope", {
      workspace: "G:\\work",
    });
  });

  it("treats failures and non-desktop contexts as no native scope", async () => {
    invokeMock.mockRejectedValue(new Error("not supported"));
    await expect(nativeSkillScope("G:\\work")).resolves.toBeNull();

    tauri.value = false;
    await expect(nativeSkillScope("G:\\work")).resolves.toBeNull();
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
