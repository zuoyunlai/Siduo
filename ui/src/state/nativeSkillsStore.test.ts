import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => true,
}));

import type { SkillEntry } from "../skills";
import { createAppStore } from "./store";

const projectSkill: SkillEntry = {
  type: "skill",
  name: "shared",
  description: "project copy",
  content: "project body",
  path: "G:\\work\\.claude\\skills\\shared",
  global: false,
  writable: true,
};

const shadowedGlobal: SkillEntry = {
  ...projectSkill,
  path: "C:\\Users\\me\\.claude\\skills\\shared",
  global: true,
  properties: { shadowed: true },
};

const globalOnly: SkillEntry = {
  ...projectSkill,
  name: "global-only",
  path: "C:\\Users\\me\\.claude\\skills\\global-only",
  global: true,
};

function storeWith(loader: () => Promise<never>) {
  return createAppStore(loader, {
    acpUrl: "ws://127.0.0.1:1/acp",
    token: "token",
    cwd: "G:\\work",
  });
}

describe("skill actions with a native host scope", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  afterEach(() => {
    invokeMock.mockReset();
  });

  it("routes list/listLayers to native commands and filters shadowed entries", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "native_skill_scope") {
        return {
          preset: "claude-code",
          projectDir: ".claude/skills",
          globalDir: "~/.claude/skills",
        };
      }
      if (command === "native_skill_list") {
        return [projectSkill, shadowedGlobal, globalOnly];
      }
      return undefined;
    });
    const store = storeWith(async () => {
      throw new Error("connection must not be opened for native skills");
    });
    store.setState({ workspace: "G:\\work" });

    await expect(store.getState().listSkills()).resolves.toEqual([
      projectSkill,
      globalOnly,
    ]);
    await expect(store.getState().listSkillLayers()).resolves.toEqual([
      projectSkill,
      shadowedGlobal,
      globalOnly,
    ]);
    expect(
      invokeMock.mock.calls.filter(
        ([command]) => command === "native_skill_list",
      ),
    ).toHaveLength(2);
  });

  it("routes create/update/delete/import through native commands and exports locally", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "native_skill_scope") {
        return { preset: "claude-code", projectDir: ".claude/skills", globalDir: "~/.claude/skills" };
      }
      if (command === "native_skill_import") return [projectSkill];
      return undefined;
    });
    const store = storeWith(async () => {
      throw new Error("connection must not be opened for native skills");
    });
    store.setState({ workspace: "G:\\work" });

    await store.getState().createSkill({
      name: "new",
      description: "desc",
      content: "body",
      global: false,
    });
    expect(invokeMock).toHaveBeenCalledWith("native_skill_create", {
      workspace: "G:\\work",
      input: { name: "new", description: "desc", content: "body", global: false },
    });

    await store.getState().updateSkill(projectSkill, {
      name: "shared",
      description: "changed",
      content: "new body",
    });
    expect(invokeMock).toHaveBeenCalledWith("native_skill_update", {
      workspace: "G:\\work",
      path: projectSkill.path,
      global: false,
      name: "shared",
      description: "changed",
      content: "new body",
    });

    await store.getState().deleteSkill(projectSkill);
    expect(invokeMock).toHaveBeenCalledWith("native_skill_delete", {
      workspace: "G:\\work",
      path: projectSkill.path,
      global: false,
    });

    const exported = await store.getState().exportSkill(projectSkill);
    expect(JSON.parse(exported.json)).toMatchObject({
      version: 1,
      type: "skill",
      name: "shared",
    });

    await expect(
      store.getState().importSkill(exported.json, false),
    ).resolves.toEqual([projectSkill]);
    expect(invokeMock).toHaveBeenCalledWith("native_skill_import", {
      workspace: "G:\\work",
      data: exported.json,
      global: false,
    });
  });

  it("keeps the goose path when no native scope is available", async () => {
    invokeMock.mockResolvedValue(null);
    let connections = 0;
    const store = storeWith(async () => {
      connections += 1;
      throw new Error("no connection");
    });
    store.setState({ workspace: "G:\\work" });

    await expect(store.getState().listSkills()).rejects.toThrow("no connection");
    expect(connections).toBe(1);
  });

  it("exports native supporting file contents through the host command", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "native_skill_scope") {
        return {
          preset: "claude-code",
          projectDir: ".claude/skills",
          globalDir: "~/.claude/skills",
        };
      }
      if (command === "native_skill_supporting_files") {
        return [{ path: "references/a.md", content: "guide" }];
      }
      return undefined;
    });
    const store = storeWith(async () => {
      throw new Error("connection must not be opened for native skills");
    });
    store.setState({ workspace: "G:\\work" });
    const entry: SkillEntry = {
      ...projectSkill,
      supportingFiles: ["references/a.md"],
    };

    const exported = await store.getState().exportSkill(entry);
    expect(JSON.parse(exported.json).supportingFiles).toEqual([
      { path: "references/a.md", content: "guide" },
    ]);
    expect(invokeMock).toHaveBeenCalledWith("native_skill_supporting_files", {
      workspace: "G:\\work",
      path: entry.path,
      global: false,
    });
  });

  it("merges Host .agents skills with goose read-only layers for the goose preset", async () => {
    const hostShared = { ...projectSkill };
    const pluginShared: SkillEntry = {
      ...projectSkill,
      path: "G:\\work\\.agents\\plugins\\p\\skills\\shared",
      writable: false,
    };
    const globalOnly: SkillEntry = {
      ...projectSkill,
      name: "global-only",
      path: "C:\\Users\\me\\.agents\\skills\\global-only",
      global: true,
    };
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "native_skill_scope") {
        return {
          preset: "goose",
          projectDir: ".agents/skills",
          globalDir: "~/.agents/skills",
        };
      }
      if (command === "native_skill_list") return [hostShared];
      return undefined;
    });
    const updateSkill = vi.fn(async () => undefined);
    const exportSkill = vi.fn(async () => ({
      json: '{"version":1,"type":"skill","name":"shared"}',
      filename: "shared.skill.json",
    }));
    const connection = {
      listSkillLayers: vi.fn(async () => [hostShared, pluginShared, globalOnly]),
      updateSkill,
      exportSkill,
      initialize: vi.fn(async () => ({ protocolVersion: 1 })),
      onSessionUpdate: vi.fn(),
      onPermissionRequest: vi.fn(),
      onClosed: vi.fn(),
    };
    const store = createAppStore(async () => connection as never, {
      acpUrl: "ws://127.0.0.1:1/acp",
      token: "token",
      cwd: "G:\\work",
    });
    store.setState({ workspace: "G:\\work" });

    const layers = await store.getState().listSkillLayers();
    expect(layers.find((entry) => entry.hostManaged)).toMatchObject({
      path: hostShared.path,
      properties: {},
    });
    expect(
      layers.find((entry) => entry.path === pluginShared.path)?.properties
        ?.shadowed,
    ).toBe(true);
    expect(
      layers.find((entry) => entry.path === globalOnly.path)?.properties
        ?.shadowed,
    ).toBeUndefined();
    const effective = await store.getState().listSkills();
    expect(effective.map((entry) => entry.name)).toEqual([
      "shared",
      "global-only",
    ]);

    await store.getState().updateSkill(pluginShared, {
      name: "shared",
      description: "changed",
      content: "body",
    });
    expect(updateSkill).toHaveBeenCalledTimes(1);
    expect(invokeMock).not.toHaveBeenCalledWith(
      "native_skill_update",
      expect.anything(),
    );

    await store.getState().updateSkill(layers[0], {
      name: "shared",
      description: "changed",
      content: "body",
    });
    expect(invokeMock).toHaveBeenCalledWith(
      "native_skill_update",
      expect.objectContaining({ workspace: "G:\\work", global: false }),
    );

    await expect(store.getState().exportSkill(pluginShared)).resolves.toEqual({
      json: '{"version":1,"type":"skill","name":"shared"}',
      filename: "shared.skill.json",
    });
    expect(connection.exportSkill).toHaveBeenCalledWith(pluginShared);
    expect(invokeMock).not.toHaveBeenCalledWith(
      "native_skill_supporting_files",
      expect.anything(),
    );
  });
});
