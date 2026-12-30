import { describe, expect, it } from "vitest";
import {
  estimateSkillTokens,
  filterUserInvocableCommands,
  groupSkillHealth,
  lintSkill,
  riskySkillProperties,
  skillHealth,
  skillFieldSupport,
  skillMeta,
  type SkillEntry,
} from "./skills";

function entry(properties: Record<string, unknown> = {}): SkillEntry {
  return {
    type: "skill",
    name: "demo",
    description: "demo skill",
    content: "do it",
    path: "/tmp/demo/SKILL.md",
    global: false,
    writable: true,
    properties,
  };
}

describe("lintSkill", () => {
  it("accepts a skill whose description only states the trigger", () => {
    expect(
      lintSkill({
        name: "review-code",
        description: "当用户要求审查代码时使用。",
        content: "先阅读 diff，再列出问题。",
      }),
    ).toEqual([]);
  });

  it("warns when the description summarizes a workflow", () => {
    const issues = lintSkill({
      name: "review",
      description: "审查代码：第一步阅读 diff，然后列出问题。",
      content: "先阅读 diff，再列出问题。",
    });

    expect(
      issues.some((issue) => issue.message.includes("不要总结流程")),
    ).toBe(true);
  });

  it("warns on invalid names and missing trigger prefixes", () => {
    const issues = lintSkill({
      name: "审查 代码",
      description: "审查代码",
      content: "先阅读 diff。",
    });

    expect(issues.some((issue) => issue.field === "name")).toBe(true);
    expect(issues.some((issue) => issue.message.includes("开头"))).toBe(true);
  });

  it("warns on long content and concrete tool names", () => {
    const content =
      `${Array.from({ length: 301 }, () => "行").join("\n")}\n` +
      "调用 bash 和 write_file。";
    const issues = lintSkill({
      name: "demo",
      description: "当需要演示时使用。",
      content,
    });

    expect(issues.some((issue) => issue.message.includes("较长"))).toBe(true);
    expect(issues.some((issue) => issue.message.includes("工具名"))).toBe(true);
  });

  it("reports empty name and content as errors", () => {
    const issues = lintSkill({ name: "", description: "", content: "" });

    expect(
      issues.some(
        (issue) => issue.level === "error" && issue.field === "name",
      ),
    ).toBe(true);
    expect(
      issues.some(
        (issue) => issue.level === "error" && issue.field === "content",
      ),
    ).toBe(true);
  });

  it("warns when the body carries a changelog heading", () => {
    const issues = lintSkill({
      name: "review-code",
      description: "当用户需要审查代码时使用。",
      content: "# 审查\n\n## 更新日志\n\n- 调整触发描述",
    });

    expect(
      issues.some((issue) => issue.message.includes("更新日志")),
    ).toBe(true);
  });

  it("does not warn for ordinary headings", () => {
    const issues = lintSkill({
      name: "review-code",
      description: "当用户需要审查代码时使用。",
      content: "# 审查\n\n## 检查清单\n\n- 阅读 diff",
    });

    expect(
      issues.some((issue) => issue.message.includes("更新日志")),
    ).toBe(false);
  });
});

describe("estimateSkillTokens", () => {
  it("is deterministic and returns zero for empty text", () => {
    expect(estimateSkillTokens("")).toBe(0);
    expect(estimateSkillTokens("abcd")).toBe(1);
    expect(estimateSkillTokens("你好")).toBe(3);
    expect(estimateSkillTokens("审查 diff")).toBe(
      estimateSkillTokens("审查 diff"),
    );
  });
});

describe("skillHealth", () => {
  const clean: SkillEntry = {
    ...entry(),
    name: "clean-skill",
    description: "当需要整理文本时使用。",
    content: "整理文本并输出结果。",
  };
  const long: SkillEntry = {
    ...entry(),
    name: "long-skill",
    description: "当需要整理长文时使用。",
    content: `${"行\n".repeat(301)}整理文本。`,
  };

  it("aggregates lint issues and leaves healthy skills out", () => {
    const issues = skillHealth([clean, long], null);

    expect(
      issues.some(
        (issue) =>
          issue.skill === "long-skill" && issue.message.includes("较长"),
      ),
    ).toBe(true);
    expect(issues.some((issue) => issue.skill === "clean-skill")).toBe(false);
  });

  it("reports unavailable tools only when the tool list is known", () => {
    const entryWithTool: SkillEntry = {
      ...clean,
      name: "tool-skill",
      properties: { "allowed-tools": ["Read", "missing_tool"] },
    };

    expect(
      skillHealth([entryWithTool], null).some(
        (issue) => issue.message === "工具不可用：{names}",
      ),
    ).toBe(false);
    const withTools = skillHealth(
      [entryWithTool],
      new Set(["Read"]),
    ).find((issue) => issue.message === "工具不可用：{names}");
    expect(withTools?.params?.names).toBe("missing_tool");
  });

  it("groups issues by rule, dedupes skills and sorts errors first", () => {
    const grouped = groupSkillHealth([
      {
        skill: "b-skill",
        level: "warning",
        message: "描述建议以“当…时使用”开头，写清触发条件",
      },
      {
        skill: "a-skill",
        level: "warning",
        message: "描述建议以“当…时使用”开头，写清触发条件",
      },
      {
        skill: "a-skill",
        level: "warning",
        message: "技能内容较长，建议拆分到支持文件",
      },
      {
        skill: "c-skill",
        level: "error",
        message: "技能内容不能为空",
      },
    ]);

    expect(grouped.map((group) => [group.level, group.message, group.skills])).toEqual([
      ["error", "技能内容不能为空", ["c-skill"]],
      [
        "warning",
        "描述建议以“当…时使用”开头，写清触发条件",
        ["b-skill", "a-skill"],
      ],
      ["warning", "技能内容较长，建议拆分到支持文件", ["a-skill"]],
    ]);
  });

  it("keeps parameterized tool issues in separate groups", () => {
    const grouped = groupSkillHealth([
      {
        skill: "a-skill",
        level: "warning",
        message: "工具不可用：{names}",
        params: { names: "missing_tool" },
      },
      {
        skill: "b-skill",
        level: "warning",
        message: "工具不可用：{names}",
        params: { names: "other_tool" },
      },
    ]);

    expect(grouped).toHaveLength(2);
    expect(grouped.map((group) => group.skills)).toEqual([["a-skill"], ["b-skill"]]);
    expect(grouped[0].params).toEqual({ names: "missing_tool" });
  });
});

describe("skillMeta", () => {
  it("defaults to user-invocable and model-invocable", () => {
    const meta = skillMeta(entry());
    expect(meta.userInvocable).toBe(true);
    expect(meta.modelInvocable).toBe(true);
    expect(meta.argumentHint).toBeNull();
    expect(meta.allowedTools).toEqual([]);
  });

  it("reads booleans from YAML-ish values", () => {
    expect(
      skillMeta(entry({ "user-invocable": "false" })).userInvocable,
    ).toBe(false);
    expect(
      skillMeta(entry({ "disable-model-invocation": true })).modelInvocable,
    ).toBe(false);
    expect(
      skillMeta(entry({ "disable-model-invocation": "no" })).modelInvocable,
    ).toBe(true);
  });

  it("splits tool lists without breaking parenthesised arguments", () => {
    const meta = skillMeta(
      entry({
        "allowed-tools": "Read Bash(git status:*) Bash(git commit:*)",
        "disallowed-tools": ["AskUserQuestion"],
      }),
    );
    expect(meta.allowedTools).toEqual([
      "Read",
      "Bash(git status:*)",
      "Bash(git commit:*)",
    ]);
    expect(meta.disallowedTools).toEqual(["AskUserQuestion"]);
  });

  it("reads paths, model, effort, context and agent", () => {
    const meta = skillMeta(
      entry({
        paths: "ui/src/**, apps/desktop/**",
        model: "haiku",
        effort: "low",
        context: "fork",
        agent: "Explore",
        "argument-hint": "[issue-number]",
      }),
    );
    expect(meta.paths).toEqual(["ui/src/**", "apps/desktop/**"]);
    expect(meta.model).toBe("haiku");
    expect(meta.effort).toBe("low");
    expect(meta.fork).toBe(true);
    expect(meta.agent).toBe("Explore");
    expect(meta.argumentHint).toBe("[issue-number]");
  });
});

describe("filterUserInvocableCommands", () => {
  const commands = [
    { name: "skills", description: "builtin" },
    { name: "secret-skill", description: "hidden" },
    { name: "visible-skill", description: "shown" },
    { name: "plugin:hidden-plugin", description: "namespace" },
  ];

  it("hides commands for skills marked user-invocable: false", () => {
    const skills = [
      { ...entry({ "user-invocable": false }), name: "secret-skill" },
      { ...entry(), name: "visible-skill" },
      {
        ...entry({ "user-invocable": "false" }),
        name: "hidden-plugin",
      },
    ];
    const visible = filterUserInvocableCommands(commands, skills);
    expect(visible.map((command) => command.name)).toEqual([
      "skills",
      "visible-skill",
    ]);
  });

  it("keeps every command when no skill hides itself", () => {
    expect(filterUserInvocableCommands(commands, [])).toEqual(commands);
  });
});

describe("riskySkillProperties", () => {
  it("lists executable frontmatter fields from an import payload", () => {
    const data = JSON.stringify({
      version: 1,
      type: "skill",
      name: "demo",
      description: "d",
      content: "body",
      properties: {
        hooks: { PreToolUse: [] },
        "allowed-tools": "Read",
        "argument-hint": "x",
      },
    });
    expect(riskySkillProperties(data)).toEqual(["hooks", "allowed-tools"]);
  });

  it("returns an empty list for safe, missing, or malformed payloads", () => {
    expect(
      riskySkillProperties(JSON.stringify({ properties: { model: "x" } })),
    ).toEqual(["model"]);
    expect(riskySkillProperties(JSON.stringify({ properties: {} }))).toEqual(
      [],
    );
    expect(riskySkillProperties("{")).toEqual([]);
  });
});

describe("skillFieldSupport", () => {
  it("marks user-invocable as enforced and unenforced fields as stored", () => {
    expect(skillFieldSupport("user-invocable")).toBe("enforced");
    expect(skillFieldSupport("argument-hint")).toBe("enforced");
    expect(skillFieldSupport("disable-model-invocation")).toBe("enforced");
    expect(skillFieldSupport("paths")).toBe("enforced");
    expect(skillFieldSupport("allowed-tools")).toBe("enforced");
    expect(skillFieldSupport("disallowed-tools")).toBe("enforced");
    expect(skillFieldSupport("model")).toBe("enforced");
    expect(skillFieldSupport("effort")).toBe("enforced");
    expect(skillFieldSupport("context")).toBe("enforced");
    expect(skillFieldSupport("agent")).toBe("enforced");
    expect(skillFieldSupport("unknown")).toBe("ignored");
  });
});
