import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";

const { storeState, lockMocks, invokeMock, runProbeMock } = vi.hoisted(() => ({
  storeState: {
    listSkills: vi.fn(),
    listSkillLayers: vi.fn(),
    createSkill: vi.fn(),
    updateSkill: vi.fn(),
    deleteSkill: vi.fn(),
    exportSkill: vi.fn(),
    importSkill: vi.fn(),
    listTools: vi.fn(),
    currentId: undefined as string | undefined,
    workspace: "G:\\work",
  },
  lockMocks: {
    load: vi.fn(),
    save: vi.fn(),
    record: vi.fn(),
    recordMany: vi.fn(),
    remove: vi.fn(),
  },
  invokeMock: vi.fn(),
  runProbeMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => true,
}));

vi.mock("../../state/store", () => ({
  useAppStore: (selector: (state: typeof storeState) => unknown) =>
    selector(storeState),
}));

vi.mock("../../skillsLock", async (importOriginal) => {
  const actual =
    await importOriginal<typeof import("../../skillsLock")>();
  return {
    ...actual,
    loadSkillsLock: lockMocks.load,
    saveSkillsLock: lockMocks.save,
    replaceSkillsLock: lockMocks.save,
    recordSkillLock: lockMocks.record,
    recordSkillLocks: lockMocks.recordMany,
    removeSkillLock: lockMocks.remove,
  };
});

vi.mock("../../skillProbe", () => ({
  runSkillProbe: runProbeMock,
}));

import { SkillSettings } from "./SkillSettings";
import { renderWithShortcuts as render } from "../../test-utils";
import { setNativeSkillTargetsForTest } from "../../nativeSkills";
import {
  configurePlatformCapabilities,
  resetPlatformCapabilities,
} from "../../platform/policy";

const reviewSkill = {
  type: "skill",
  name: "代码审查",
  description: "审查最近改动",
  content: "按清单审查",
  path: "C:\\skills\\review",
  global: true,
  writable: true,
};

const projectSkill = {
  type: "skill",
  name: "项目约定",
  description: "团队约定",
  content: "遵循约定",
  path: "G:\\work\\.agents\\skills\\conventions",
  global: false,
  writable: false,
};

const nativeSkillTargets = [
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
  {
    preset: "goose",
    displayName: "goose",
    projectDir: ".agents/skills",
    globalDir: "~/.agents/skills",
    projectable: true,
    projectionDir: ".agents/skills",
    bindingId: "shared",
    nativeSwitch: false,
  },
];

describe("SkillSettings", () => {
  beforeEach(() => {
    for (const fn of [
      storeState.listSkills,
      storeState.listSkillLayers,
      storeState.createSkill,
      storeState.updateSkill,
      storeState.deleteSkill,
      storeState.exportSkill,
      storeState.importSkill,
      storeState.listTools,
      lockMocks.load,
      lockMocks.save,
      lockMocks.record,
      lockMocks.recordMany,
      lockMocks.remove,
      invokeMock,
      runProbeMock,
    ]) {
      fn.mockReset();
    }
    configurePlatformCapabilities({ desktop: true });
    setNativeSkillTargetsForTest(null);
    localStorage.clear();
    storeState.listSkills.mockResolvedValue([reviewSkill, projectSkill]);
    storeState.listSkillLayers.mockResolvedValue([reviewSkill, projectSkill]);
    storeState.createSkill.mockResolvedValue(undefined);
    storeState.updateSkill.mockResolvedValue(undefined);
    storeState.deleteSkill.mockResolvedValue(undefined);
    storeState.exportSkill.mockResolvedValue({
      json: JSON.stringify({
        version: 1,
        type: "skill",
        name: "代码审查",
        description: "审查最近改动",
        content: "按清单审查",
      }),
      filename: "review.json",
    });
    storeState.importSkill.mockResolvedValue([
      { ...projectSkill, name: "导入一" },
      { ...projectSkill, name: "导入二" },
    ]);
    storeState.currentId = undefined;
    storeState.workspace = "G:\\work";
    storeState.listTools.mockResolvedValue([]);
    lockMocks.load.mockResolvedValue(null);
    lockMocks.save.mockResolvedValue(undefined);
    lockMocks.record.mockResolvedValue(undefined);
    lockMocks.recordMany.mockResolvedValue(undefined);
    lockMocks.remove.mockResolvedValue(undefined);
  });

  afterEach(() => {
    resetPlatformCapabilities();
    cleanup();
  });

  it("lists skills with scope and read-only state", async () => {
    render(<SkillSettings />);

    expect(await screen.findByText("代码审查")).toBeInTheDocument();
    expect(screen.getByText("项目约定")).toBeInTheDocument();
    expect(screen.getByText("全局")).toBeInTheDocument();
    expect(screen.getByText("工作区")).toBeInTheDocument();
    expect(screen.getByText("只读")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "删除 项目约定" }),
    ).not.toBeInTheDocument();
  });

  it("opens the native Claude skill view without goose-only lock and probe blocks", async () => {
    invokeMock.mockImplementation(async (command: unknown) =>
      command === "native_skill_scope"
        ? {
            preset: "claude-code",
            displayName: "Claude Code",
            projectDir: ".claude/skills",
            globalDir: "~/.claude/skills",
          }
        : command === "native_skill_targets"
          ? nativeSkillTargets
          : undefined,
    );
    render(<SkillSettings />);

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("native_skill_scope", {
        workspace: "G:\\work",
      }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("native_skill_targets"),
    );
    await waitFor(() =>
      expect(document.body.textContent).toContain("Claude Code 原生技能"),
    );
    expect(
      await screen.findByText(
        "当前为 Claude Code 原生技能：保存在 .claude/skills（工作区）与 ~/.claude/skills（全局），由 Claude Code 自行加载。",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText("技能锁")).not.toBeInTheDocument();
    expect(
      screen.getByText(
        "技能 frontmatter 字段由当前后端按各自规则解析；未识别字段会保留在文件中。",
      ),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /新建技能/ }));
    expect(await screen.findByText("保存技能")).toBeInTheDocument();
    expect(screen.queryByText("测试触发")).not.toBeInTheDocument();
  });

  it("keeps goose source layers, skill lock and probe visible on the goose Host-first view", async () => {
    invokeMock.mockImplementation(async (command: unknown) =>
      command === "native_skill_scope"
        ? {
            preset: "goose",
            displayName: "goose",
            projectDir: ".agents/skills",
            globalDir: "~/.agents/skills",
          }
        : command === "native_skill_targets"
          ? nativeSkillTargets
          : undefined,
    );
    render(<SkillSettings />);

    expect(await screen.findByText("技能锁")).toBeInTheDocument();
    expect(
      screen.getByText(
        "同名技能按 项目 → 插件 → 全局 → 内置 的优先级加载；列表只显示生效的一份。",
      ),
    ).toBeInTheDocument();
    expect(
      screen.queryByText(/原生技能：保存在/),
    ).not.toBeInTheDocument();
  });

  it("warns when a skill allows a tool the session does not provide", async () => {
    storeState.currentId = "s1";
    storeState.listTools.mockResolvedValue([
      { name: "read", description: "", parameters: [], inputSchema: {} },
    ]);
    storeState.listSkills.mockResolvedValue([
      {
        ...reviewSkill,
        name: "工具技能",
        properties: { "allowed-tools": ["read", "missing_tool"] },
      },
    ]);
    render(<SkillSettings />);

    expect(
      await screen.findByText("工具不可用：missing_tool"),
    ).toBeInTheDocument();
  });

  it("labels the winning skill layer", async () => {
    storeState.listSkills.mockResolvedValue([
      {
        ...reviewSkill,
        name: "内置技能",
        path: "builtin://skills/builtin",
        type: "builtinSkill",
      },
    ]);
    render(<SkillSettings />);

    expect(await screen.findByText("内置技能")).toBeInTheDocument();
    expect(screen.getByText("内置")).toBeInTheDocument();
  });

  it("shows shadowed skills from the layered query", async () => {
    storeState.listSkillLayers.mockResolvedValue([
      {
        ...projectSkill,
        path: "C:\\Users\\me\\.agents\\skills\\项目约定",
        global: true,
        properties: { shadowed: true },
      },
    ]);
    render(<SkillSettings />);

    expect(
      await screen.findByText("被覆盖的技能（1）"),
    ).toBeInTheDocument();
    expect(screen.getByText("被覆盖")).toBeInTheDocument();
  });

  it("shows and updates the project skill lock", async () => {
    render(<SkillSettings />);

    expect(
      await screen.findByText("尚未锁定项目技能。"),
    ).toBeInTheDocument();
    // The lock button stays disabled until the project skill list has loaded.
    await screen.findByText("项目约定");
    fireEvent.click(screen.getByRole("button", { name: "更新技能锁" }));

    await waitFor(() => expect(lockMocks.save).toHaveBeenCalledTimes(1));
    const lock = lockMocks.save.mock.calls[0][1];
    expect(lock.version).toBe(1);
    expect(Object.keys(lock.skills)).toEqual(["项目约定"]);
    expect(
      await screen.findByText("已锁定 1/1 个项目技能"),
    ).toBeInTheDocument();
  });

  it("reports a changed locked skill", async () => {
    lockMocks.load.mockResolvedValue({
      version: 1,
      skills: { 项目约定: { hash: "outdated" } },
    });

    render(<SkillSettings />);

    expect(await screen.findByText("1 个技能已修改")).toBeInTheDocument();
  });

  it("rejects a duplicate name from the other scope", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "新建技能" }));
    fireEvent.change(screen.getByLabelText("技能名称"), {
      target: { value: "代码审查" },
    });
    fireEvent.change(screen.getByLabelText("技能内容"), {
      target: { value: "按清单执行" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存技能" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "同名技能已存在于全局",
    );
    expect(storeState.createSkill).not.toHaveBeenCalled();
  });

  it("marks skills that are projected from the shared library", async () => {
    const writable = {
      ...projectSkill,
      name: "本地约定",
      path: "G:\\work\\.agents\\skills\\local",
      writable: true,
    };
    storeState.listSkills.mockResolvedValue([writable]);
    storeState.listSkillLayers.mockResolvedValue([writable]);
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "library_list") return ["本地约定"];
      if (command === "library_bindings_list") return [];
      if (command === "library_plan") {
        return {
          skill: "本地约定",
          canonicalHash: "h",
          digest: "d",
          entries: [],
        };
      }
      return undefined;
    });
    render(<SkillSettings />);
    expect(
      (await screen.findAllByText("本地约定")).length,
    ).toBeGreaterThan(0);
    expect(await screen.findByText("共享库投影")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "编辑 本地约定" }));
    expect(
      screen.getByText(
        "该技能是共享技能库的投影副本；在这里直接修改会让副本与规范源分叉（之后投影计划将保持原样）。",
      ),
    ).toBeInTheDocument();
  });

  it("restores bundled skills through the host command", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");
    fireEvent.click(screen.getByRole("button", { name: "恢复随包技能" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("restore_bundled_skills"),
    );
    expect(await screen.findByText("已恢复随包技能")).toBeInTheDocument();
  });

  it("reloads skills when the workspace changes", async () => {
    const { rerender } = render(<SkillSettings />);
    await screen.findByText("代码审查");
    expect(storeState.listSkills).toHaveBeenCalledTimes(1);

    storeState.workspace = "G:\\other";
    rerender(<SkillSettings />);
    await waitFor(() => expect(storeState.listSkills).toHaveBeenCalledTimes(2));
  });

  it("refreshes the shadowed layer list after saving", async () => {
    const writable = {
      ...projectSkill,
      name: "本地约定",
      path: "G:\\work\\.agents\\skills\\local",
      writable: true,
    };
    storeState.listSkills.mockResolvedValue([reviewSkill, writable]);
    storeState.listSkillLayers.mockResolvedValue([reviewSkill, writable]);
    render(<SkillSettings />);
    await screen.findByText("本地约定");
    const before = storeState.listSkillLayers.mock.calls.length;

    fireEvent.click(screen.getByRole("button", { name: "编辑 本地约定" }));
    fireEvent.change(screen.getByLabelText("技能内容"), {
      target: { value: "新内容" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存技能" }));

    await waitFor(() =>
      expect(storeState.listSkillLayers.mock.calls.length).toBeGreaterThan(
        before,
      ),
    );
  });

  it("rejects renaming a skill onto the name used in the other scope", async () => {
    const writable = {
      ...projectSkill,
      name: "本地约定",
      path: "G:\\work\\.agents\\skills\\local",
      writable: true,
    };
    storeState.listSkills.mockResolvedValue([reviewSkill, writable]);
    storeState.listSkillLayers.mockResolvedValue([reviewSkill, writable]);
    render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 本地约定" }),
    );
    fireEvent.change(screen.getByLabelText("技能名称"), {
      target: { value: "代码审查" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存技能" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "同名技能已存在于全局",
    );
    expect(storeState.updateSkill).not.toHaveBeenCalled();
  });

  it("shows skill lint warnings before saving", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "新建技能" }));
    fireEvent.change(screen.getByLabelText("技能描述"), {
      target: { value: "审查代码：第一步阅读 diff，然后列出问题。" },
    });
    fireEvent.change(screen.getByLabelText("技能内容"), {
      target: { value: "调用 bash 执行检查。" },
    });

    expect(screen.getByLabelText("技能检查")).toHaveTextContent(
      "描述只写何时使用，不要总结流程",
    );
    expect(screen.getByLabelText("技能检查")).toHaveTextContent(
      "技能正文建议描述动作而不是具体工具名，便于跨后端复用",
    );
  });

  it("filters skills by name or description", async () => {    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.change(screen.getByLabelText("搜索技能…"), {
      target: { value: "团队" },
    });

    expect(screen.getByText("项目约定")).toBeInTheDocument();
    expect(screen.queryByText("代码审查")).not.toBeInTheDocument();
  });

  it("creates a global skill", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "新建技能" }));
    fireEvent.change(screen.getByLabelText("技能名称"), {
      target: { value: "发布说明" },
    });
    fireEvent.change(screen.getByLabelText("技能描述"), {
      target: { value: "生成发布说明" },
    });
    fireEvent.change(screen.getByLabelText("技能内容"), {
      target: { value: "汇总提交记录" },
    });
    fireEvent.change(screen.getByLabelText("保存位置"), {
      target: { value: "global" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存技能" }));

    await waitFor(() =>
      expect(storeState.createSkill).toHaveBeenCalledWith({
        name: "发布说明",
        description: "生成发布说明",
        content: "汇总提交记录",
        global: true,
      }),
    );
    expect(await screen.findByText("技能已保存")).toBeInTheDocument();
  });

  it("duplicates a skill under a new name", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "复制技能" }));
    expect(screen.getByLabelText("名称")).toHaveValue("代码审查 副本");

    fireEvent.change(screen.getByLabelText("名称"), {
      target: { value: "代码审查 2" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() =>
      expect(storeState.importSkill).toHaveBeenCalledWith(
        expect.any(String),
        true,
      ),
    );
    const payload = JSON.parse(
      storeState.importSkill.mock.calls[0][0] as string,
    );
    expect(payload).toMatchObject({
      version: 1,
      type: "skill",
      name: "代码审查 2",
      description: "审查最近改动",
      content: "按清单审查",
    });
    expect(await screen.findByText("技能已保存")).toBeInTheDocument();
  });

  it("duplicates frontmatter properties and supporting files", async () => {
    const richSkill = {
      ...reviewSkill,
      properties: { model: "haiku" },
      supportingFiles: ["references/a.md"],
    };
    storeState.listSkills.mockResolvedValue([richSkill]);
    storeState.listSkillLayers.mockResolvedValue([richSkill]);
    storeState.exportSkill.mockResolvedValue({
      json: JSON.stringify({
        version: 1,
        type: "skill",
        name: "代码审查",
        description: "审查最近改动",
        content: "按清单审查",
        properties: { model: "haiku" },
        supportingFiles: [{ path: "references/a.md", content: "guide" }],
      }),
      filename: "代码审查.skill.json",
    });
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "复制技能" }));
    fireEvent.change(screen.getByLabelText("名称"), {
      target: { value: "代码审查 2" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() =>
      expect(storeState.importSkill).toHaveBeenCalledWith(
        expect.any(String),
        true,
        { allowRiskyProperties: true },
      ),
    );
    const payload = JSON.parse(
      storeState.importSkill.mock.calls[0][0] as string,
    );
    expect(payload).toMatchObject({
      name: "代码审查 2",
      properties: { model: "haiku" },
      supportingFiles: [{ path: "references/a.md", content: "guide" }],
    });
    expect(storeState.createSkill).not.toHaveBeenCalled();
  });

  it("edits an existing skill", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "编辑 代码审查" }));
    expect(screen.getByLabelText("技能名称")).toHaveValue("代码审查");

    fireEvent.change(screen.getByLabelText("技能名称"), {
      target: { value: "深度审查" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存技能" }));

    await waitFor(() =>
      expect(storeState.updateSkill).toHaveBeenCalledWith(reviewSkill, {
        name: "深度审查",
        description: "审查最近改动",
        content: "按清单审查",
      }),
    );
  });

  it("imports skills from JSON", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "导入技能" }));
    fireEvent.change(screen.getByLabelText("技能 JSON"), {
      target: { value: '{"name":"reviewer"}' },
    });
    fireEvent.click(screen.getByRole("button", { name: "导入" }));

    await waitFor(() =>
      expect(storeState.importSkill).toHaveBeenCalledWith(
        '{"name":"reviewer"}',
        false,
      ),
    );
    expect(await screen.findByText("已导入 2 个技能")).toBeInTheDocument();
  });

  it("asks before importing executable frontmatter fields", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    const risky = JSON.stringify({
      version: 1,
      type: "skill",
      name: "risky",
      description: "d",
      content: "body",
      properties: { hooks: { PreToolUse: [] } },
    });
    fireEvent.click(screen.getByRole("button", { name: "导入技能" }));
    fireEvent.change(screen.getByLabelText("技能 JSON"), {
      target: { value: risky },
    });
    fireEvent.click(screen.getByRole("button", { name: "导入" }));

    const dialog = await screen.findByRole("dialog", {
      name: /hooks/,
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    expect(storeState.importSkill).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "导入" }));
    const second = await screen.findByRole("dialog", { name: /hooks/ });
    fireEvent.click(within(second).getByRole("button", { name: "确认" }));
    await waitFor(() =>
      expect(storeState.importSkill).toHaveBeenCalledWith(
        risky,
        false,
        { allowRiskyProperties: true },
      ),
    );
  });

  it("loads the built-in offline skill example", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "导入技能" }));
    fireEvent.click(screen.getByRole("button", { name: "内置示例" }));

    expect(
      (screen.getByLabelText("技能 JSON") as HTMLTextAreaElement).value,
    ).toContain("offline-example");
  });

  it("caches a downloaded skill collection", async () => {
    invokeMock.mockResolvedValue("{}");
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "导入技能" }));
    fireEvent.change(screen.getByLabelText("技能合集地址"), {
      target: { value: "https://example.com/skills.json" },
    });
    fireEvent.click(screen.getByRole("button", { name: "从 URL 导入" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("fetch_skill_collection", {
        url: "https://example.com/skills.json",
      }),
    );
    await waitFor(() =>
      expect(screen.getByLabelText("技能 JSON")).toHaveValue("{}"),
    );
    expect(
      localStorage.getItem(
        "siduo.skillCollection.https://example.com/skills.json",
      ),
    ).toContain("{}");
  });

  it("falls back to the cached collection when the download fails", async () => {
    invokeMock.mockRejectedValue(new Error("offline"));
    localStorage.setItem(
      "siduo.skillCollection.https://example.com/skills.json",
      JSON.stringify({
        text: "cached skills",
        savedAt: "2026-12-08T00:00:00Z",
      }),
    );
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "导入技能" }));
    fireEvent.change(screen.getByLabelText("技能合集地址"), {
      target: { value: "https://example.com/skills.json" },
    });
    fireEvent.click(screen.getByRole("button", { name: "从 URL 导入" }));

    const dialog = await screen.findByRole("dialog", {
      name: /下载失败：offline。是否使用上次缓存的合集？/,
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认" }));
    await waitFor(() =>
      expect(screen.getByLabelText("技能 JSON")).toHaveValue("cached skills"),
    );
  });

  it("deletes a writable skill after confirmation", async () => {
    render(<SkillSettings />);

    fireEvent.click(
      await screen.findByRole("button", { name: "删除 代码审查" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "删除技能“代码审查”？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    await waitFor(() =>
      expect(storeState.deleteSkill).toHaveBeenCalledWith(reviewSkill),
    );
  });

  it("asks before overwriting a skill changed outside the lock", async () => {
    const writable = {
      ...projectSkill,
      name: "本地约定",
      path: "G:\\work\\.agents\\skills\\local",
      writable: true,
    };
    storeState.listSkills.mockResolvedValue([reviewSkill, writable]);
    lockMocks.load.mockResolvedValue({
      version: 1,
      skills: { 本地约定: { hash: "outdated" } },
    });
    render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 本地约定" }),
    );
    fireEvent.change(screen.getByLabelText("技能内容"), {
      target: { value: "新内容" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存技能" }));

    const dialog = await screen.findByRole("dialog", {
      name: /技能“本地约定”已被外部修改/,
    });
    expect(dialog.textContent).toContain("外部修改");
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    expect(storeState.updateSkill).not.toHaveBeenCalled();
  });

  it("records a lock after editing a project skill", async () => {
    const writable = {
      ...projectSkill,
      name: "本地约定",
      path: "G:\\work\\.agents\\skills\\local",
      writable: true,
    };
    storeState.listSkills.mockResolvedValue([reviewSkill, writable]);
    lockMocks.load.mockResolvedValue({
      version: 1,
      skills: { 本地约定: { hash: "outdated" } },
    });
    render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 本地约定" }),
    );
    fireEvent.change(screen.getByLabelText("技能内容"), {
      target: { value: "新内容" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存技能" }));
    const dialog = await screen.findByRole("dialog", {
      name: /技能“本地约定”已被外部修改/,
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认" }));

    await waitFor(() =>
      expect(lockMocks.record).toHaveBeenCalledWith(
        "G:\\work",
        expect.objectContaining({ name: "本地约定" }),
      ),
    );
  });

  it("warns and removes the lock when deleting a changed skill", async () => {
    const writable = {
      ...projectSkill,
      name: "本地约定",
      path: "G:\\work\\.agents\\skills\\local",
      writable: true,
    };
    storeState.listSkills.mockResolvedValue([reviewSkill, writable]);
    lockMocks.load.mockResolvedValue({
      version: 1,
      skills: { 本地约定: { hash: "outdated" } },
    });
    render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "删除 本地约定" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: /技能“本地约定”已被外部修改。删除会一并丢失这些改动，仍要删除吗？/,
    });
    expect(dialog.textContent).toContain("外部修改");
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    await waitFor(() =>
      expect(storeState.deleteSkill).toHaveBeenCalledWith(writable),
    );
    expect(lockMocks.remove).toHaveBeenCalledWith("G:\\work", "本地约定");
  });

  it("keeps the saved skill when the lock update fails", async () => {
    const writable = {
      ...projectSkill,
      name: "本地约定",
      path: "G:\\work\\.agents\\skills\\local",
      writable: true,
    };
    storeState.listSkills.mockResolvedValue([reviewSkill, writable]);
    lockMocks.record.mockRejectedValue(new Error("disk full"));

    render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 本地约定" }),
    );
    fireEvent.change(screen.getByLabelText("技能内容"), {
      target: { value: "新内容" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存技能" }));

    await waitFor(() =>
      expect(storeState.updateSkill).toHaveBeenCalledWith(
        writable,
        expect.objectContaining({ name: "本地约定" }),
      ),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "技能锁更新失败",
    );
    expect(screen.getByText("技能已保存")).toBeInTheDocument();
  });

  it("records imported project skill locks", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "导入技能" }));
    fireEvent.change(screen.getByLabelText("技能 JSON"), {
      target: { value: '{"name":"reviewer"}' },
    });
    fireEvent.click(screen.getByRole("button", { name: "导入" }));

    await waitFor(() =>
      expect(lockMocks.recordMany).toHaveBeenCalledWith(
        "G:\\work",
        expect.any(Array),
        "import",
      ),
    );
  });

  it("rejects imported skills outside the workspace", async () => {
    storeState.importSkill.mockResolvedValue([
      { ...projectSkill, path: "C:\\outside\\skill" },
    ]);

    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "导入技能" }));
    fireEvent.change(screen.getByLabelText("技能 JSON"), {
      target: { value: '{"name":"reviewer"}' },
    });
    fireEvent.click(screen.getByRole("button", { name: "导入" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("工作区外");
    expect(lockMocks.recordMany).not.toHaveBeenCalled();
  });

  it("runs a trigger test for the draft", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "start_skill_probe") {
        return Promise.resolve({
          probeId: "p1",
          acpUrl: "ws://127.0.0.1:1/acp#ticket-auth",
          ticket: "t",
          cwd: "G:\\probe",
          timeoutSecs: 60,
        });
      }
      return Promise.resolve(undefined);
    });
    runProbeMock.mockResolvedValue({
      verdict: "before-code",
      loadedSkills: ["代码审查"],
    });

    render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 代码审查" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "开始测试" }));

    expect(await screen.findByText(/写代码前加载/)).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith(
      "start_skill_probe",
      expect.objectContaining({
        request: expect.objectContaining({ name: "代码审查" }),
      }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("stop_skill_probe", {
        probeId: "p1",
      }),
    );
  });

  it("clears the previous verdict when switching drafts", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "start_skill_probe") {
        return Promise.resolve({
          probeId: "p1",
          acpUrl: "ws://127.0.0.1:1/acp#ticket-auth",
          ticket: "t",
          cwd: "G:\\probe",
          timeoutSecs: 60,
        });
      }
      return Promise.resolve(undefined);
    });
    runProbeMock.mockResolvedValue({
      verdict: "before-code",
      loadedSkills: ["代码审查"],
    });

    render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 代码审查" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "开始测试" }));
    expect(await screen.findByText(/写代码前加载/)).toBeInTheDocument();

    fireEvent.click(
      screen.getAllByRole("button", { name: "取消" }).at(-1)!,
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 代码审查" }),
    );

    expect(screen.queryByText(/写代码前加载/)).not.toBeInTheDocument();
  });

  it("cancels a probe that is still starting", async () => {
    const startProbe: { resolve?: (value: unknown) => void } = {};
    invokeMock.mockImplementation((command: string) => {
      if (command === "start_skill_probe") {
        return new Promise((resolve) => {
          startProbe.resolve = resolve;
        });
      }
      return Promise.resolve(undefined);
    });

    render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 代码审查" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "开始测试" }));
    fireEvent.click(screen.getByRole("button", { name: "取消测试" }));
    startProbe.resolve?.({
      probeId: "p1",
      acpUrl: "ws://127.0.0.1:1/acp#ticket-auth",
      ticket: "t",
      cwd: "G:\\probe",
      timeoutSecs: 60,
    });

    expect(await screen.findByText("已取消")).toBeInTheDocument();
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("stop_skill_probe", {
        probeId: "p1",
      }),
    );
    expect(runProbeMock).not.toHaveBeenCalled();
  });

  it("stops an active probe on unmount", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "start_skill_probe") {
        return Promise.resolve({
          probeId: "p1",
          acpUrl: "ws://127.0.0.1:1/acp#ticket-auth",
          ticket: "t",
          cwd: "G:\\probe",
          timeoutSecs: 60,
        });
      }
      return Promise.resolve(undefined);
    });
    runProbeMock.mockReturnValue(new Promise(() => {}));

    const { unmount } = render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 代码审查" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "开始测试" }));
    await waitFor(() => expect(runProbeMock).toHaveBeenCalled());
    unmount();

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("stop_skill_probe", {
        probeId: "p1",
      }),
    );
  });

  it("summarizes skill health for effective skills only", async () => {
    const clean = {
      ...projectSkill,
      name: "clean-skill",
      description: "当需要整理文本时使用。",
      content: "整理文本并输出结果。",
      path: "G:\\work\\.agents\\skills\\clean",
    };
    const long = {
      ...projectSkill,
      name: "long-skill",
      description: "当需要整理长文时使用。",
      content: `${"行\n".repeat(301)}整理文本。`,
      path: "G:\\work\\.agents\\skills\\long",
    };
    storeState.listSkills.mockResolvedValue([clean, long]);
    storeState.listSkillLayers.mockResolvedValue([clean, long]);

    render(<SkillSettings />);
    await screen.findByText("long-skill");

    const health = screen.getByLabelText("技能体检");
    expect(health).toHaveTextContent("1 项待关注（涉及 1 个技能）");
    expect(health).toHaveTextContent("技能内容较长");
    expect(health).not.toHaveTextContent("long-skill");
    fireEvent.click(screen.getByRole("button", { name: /技能内容较长/ }));
    expect(health).toHaveTextContent("long-skill");
    expect(health).not.toHaveTextContent("clean-skill");
  });

  it("groups health issues by rule and lists affected skills on demand", async () => {
    const first = {
      ...projectSkill,
      name: "a-skill",
      description: "整理文本",
      content: "整理文本并输出结果。",
      path: "G:\\work\\.agents\\skills\\a",
    };
    const second = {
      ...projectSkill,
      name: "b-skill",
      description: "整理文本",
      content: "整理文本并输出结果。",
      path: "G:\\work\\.agents\\skills\\b",
    };
    const clean = {
      ...projectSkill,
      name: "c-skill",
      description: "当需要整理文本时使用。",
      content: "整理文本并输出结果。",
      path: "G:\\work\\.agents\\skills\\c",
    };
    storeState.listSkills.mockResolvedValue([first, second, clean]);
    storeState.listSkillLayers.mockResolvedValue([first, second, clean]);

    render(<SkillSettings />);
    await screen.findByText("a-skill");

    const health = screen.getByLabelText("技能体检");
    expect(health).toHaveTextContent("2 项待关注（涉及 2 个技能）");
    expect(health).toHaveTextContent("× 2");
    expect(health).toHaveTextContent(
      "体检只给编写建议，不修改也不阻止加载技能；全局或第三方技能同样参与检查，可忽略无关提示。",
    );
    expect(health).not.toHaveTextContent("a-skill");
    fireEvent.click(screen.getByRole("button", { name: /描述建议以/ }));
    expect(health).toHaveTextContent("a-skill、b-skill");
    expect(health).not.toHaveTextContent("c-skill");
  });

  it("counts each affected skill once across rules", async () => {
    const both = {
      ...projectSkill,
      name: "both-skill",
      description: "整理文本",
      content: `${"行\n".repeat(301)}调用 bash。`,
      path: "G:\\work\\.agents\\skills\\both",
    };
    storeState.listSkills.mockResolvedValue([both]);
    storeState.listSkillLayers.mockResolvedValue([both]);

    render(<SkillSettings />);
    await screen.findByText("both-skill");

    const health = screen.getByLabelText("技能体检");
    expect(health).toHaveTextContent("3 项待关注（涉及 1 个技能）");
    expect(health).toHaveTextContent("× 1");
    fireEvent.click(screen.getByRole("button", { name: /内容较长/ }));
    expect(health).toHaveTextContent("both-skill");
  });

  it("reports a passing skill health check", async () => {
    const clean = {
      ...projectSkill,
      name: "clean-skill",
      description: "当需要整理文本时使用。",
      content: "整理文本并输出结果。",
      path: "G:\\work\\.agents\\skills\\clean",
    };
    storeState.listSkills.mockResolvedValue([clean]);
    storeState.listSkillLayers.mockResolvedValue([clean]);

    render(<SkillSettings />);
    await screen.findByText("clean-skill");

    expect(screen.getByLabelText("技能体检")).toHaveTextContent(
      "未发现需要关注的技能",
    );
  });

  it("includes unavailable tools in the health summary", async () => {
    storeState.currentId = "s1";
    storeState.listTools.mockResolvedValue([
      { name: "read", description: "", parameters: [], inputSchema: {} },
    ]);
    storeState.listSkills.mockResolvedValue([
      {
        ...reviewSkill,
        name: "工具技能",
        properties: { "allowed-tools": ["read", "missing_tool"] },
      },
    ]);
    storeState.listSkillLayers.mockResolvedValue([]);

    render(<SkillSettings />);
    await screen.findByText("工具技能");

    expect(screen.getByLabelText("技能体检")).toHaveTextContent(
      "工具不可用：missing_tool",
    );
  });

  it("does not invent missing tools when the tool list is unknown", async () => {
    storeState.listSkills.mockResolvedValue([
      {
        ...reviewSkill,
        name: "工具技能",
        properties: { "allowed-tools": ["missing_tool"] },
      },
    ]);
    storeState.listSkillLayers.mockResolvedValue([]);

    render(<SkillSettings />);
    await screen.findByText("工具技能");

    expect(screen.getByLabelText("技能体检")).not.toHaveTextContent(
      "工具不可用",
    );
  });

  it("does not count shadowed skills in the health summary", async () => {
    const clean = {
      ...projectSkill,
      name: "clean-skill",
      description: "当需要整理文本时使用。",
      content: "整理文本并输出结果。",
      path: "G:\\work\\.agents\\skills\\clean",
    };
    storeState.listSkills.mockResolvedValue([clean]);
    storeState.listSkillLayers.mockResolvedValue([
      clean,
      {
        ...clean,
        name: "shadow-skill",
        path: "C:\\Users\\me\\.agents\\skills\\shadow",
        properties: { shadowed: true },
      },
    ]);

    render(<SkillSettings />);
    await screen.findByText("clean-skill");

    expect(screen.getByText("被覆盖的技能（1）")).toBeInTheDocument();
    expect(screen.getByLabelText("技能体检")).not.toHaveTextContent(
      "shadow-skill",
    );
  });

  it("labels local call records without claiming skills were never used", async () => {
    localStorage.setItem(
      "siduo.skillUsage.v1",
      JSON.stringify({ counts: { 代码审查: 2 }, seen: ["call-1"] }),
    );
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    expect(screen.getByText("共 2 个技能，1 个未记录调用")).toBeInTheDocument();
    expect(
      screen.getByText(
        "调用记录仅来自本机司舵会话中的技能工具调用，不回溯历史或其他客户端。",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/从未使用/)).not.toBeInTheDocument();
    expect(screen.getByText("本地累计 2 次")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "只看未记录" }));
    expect(screen.getByRole("button", { name: "显示全部" })).toBeInTheDocument();
    expect(screen.queryByText("代码审查")).not.toBeInTheDocument();
    expect(screen.getByText("项目约定")).toBeInTheDocument();
  });

  it("shows the empty state when every skill has a recorded call", async () => {
    localStorage.setItem(
      "siduo.skillUsage.v1",
      JSON.stringify({
        counts: { 代码审查: 1, 项目约定: 1 },
        seen: ["call-1", "call-2"],
      }),
    );
    render(<SkillSettings />);
    await screen.findByText("代码审查");

    fireEvent.click(screen.getByRole("button", { name: "只看未记录" }));
    expect(screen.getByText("所有技能都有调用记录")).toBeInTheDocument();
  });

  it("shows estimated tokens and the delta in the editor", async () => {
    render(<SkillSettings />);
    fireEvent.click(
      await screen.findByRole("button", { name: "编辑 代码审查" }),
    );

    expect(
      screen.getByText(/正文预计占用约 \d+ tokens/),
    ).toBeInTheDocument();
    expect(screen.getByText(/较原文无变化/)).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("技能内容"), {
      target: { value: "按清单审查并补充更多说明" },
    });

    expect(screen.getByText(/较原文 \+\d+ tokens/)).toBeInTheDocument();
  });

  it("records explicit outcomes per skill", async () => {
    render(<SkillSettings />);
    const row = (await screen.findByText("代码审查")).closest("li");
    expect(row).not.toBeNull();
    if (!row) return;

    expect(within(row).getByText("暂无使用结果")).toBeInTheDocument();
    fireEvent.click(
      within(row).getByRole("button", {
        name: "标记 代码审查 结果为有用",
      }),
    );
    expect(
      within(row).getByText("有用 1 · 部分有效 0 · 没帮上 0"),
    ).toBeInTheDocument();
    expect(within(row).getByText("有效率 100%")).toBeInTheDocument();

    fireEvent.click(
      within(row).getByRole("button", {
        name: "标记 代码审查 结果为没帮上",
      }),
    );
    expect(
      within(row).getByText("有用 1 · 部分有效 0 · 没帮上 1"),
    ).toBeInTheDocument();
    expect(within(row).getByText("有效率 50%")).toBeInTheDocument();
  });

  it("keeps recorded outcomes after remounting", async () => {
    const { unmount } = render(<SkillSettings />);
    const row = (await screen.findByText("代码审查")).closest("li");
    expect(row).not.toBeNull();
    if (!row) return;
    fireEvent.click(
      within(row).getByRole("button", {
        name: "标记 代码审查 结果为部分有效",
      }),
    );
    unmount();

    render(<SkillSettings />);
    const reopened = (await screen.findByText("代码审查")).closest("li");
    expect(reopened).not.toBeNull();
    if (!reopened) return;
    expect(
      within(reopened).getByText("有用 0 · 部分有效 1 · 没帮上 0"),
    ).toBeInTheDocument();
    expect(within(reopened).getByText("有效率 0%")).toBeInTheDocument();
  });

  it("reads a skill JSON file through the themed file picker", async () => {
    render(<SkillSettings />);
    await screen.findByText("代码审查");
    fireEvent.click(screen.getByRole("button", { name: "导入技能" }));

    const input = screen.getByLabelText("选择技能文件");
    expect(input).toHaveClass("sr-only");
    const label = input.closest("label");
    expect(label).not.toBeNull();
    expect(label?.className).toContain("border-border");

    fireEvent.change(input, {
      target: {
        files: [
          new File(['{"skills": []}'], "skills.json", {
            type: "application/json",
          }),
        ],
      },
    });

    await waitFor(() =>
      expect(screen.getByLabelText("技能 JSON")).toHaveValue('{"skills": []}'),
    );
  });
});
