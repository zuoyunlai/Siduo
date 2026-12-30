import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LibrarySettings } from "./LibrarySettings";
import { setNativeSkillTargetsForTest } from "../../nativeSkills";
import { listLibrarySkills, planLibrarySkill } from "../../library";

vi.mock("../../library", () => ({
  listLibrarySkills: vi.fn(async () => ["demo"]),
  planLibrarySkill: vi.fn(async () => ({
    skill: "demo",
    canonicalHash: "abc",
    digest: "d1",
    entries: [
      { target: ".claude/skills", relativeFile: "demo/SKILL.md", action: "will-update" },
      {
        target: ".agents/skills",
        relativeFile: "demo/SKILL.md",
        action: "left-alone",
        reason: "用户修改过该副本或该文件不是司舵写入的",
      },
    ],
  })),
  applyLibraryPlan: vi.fn(),
  removeLibrarySkill: vi.fn(),
  listLibraryBindings: vi.fn(async () => []),
  setLibraryBinding: vi.fn(async () => []),
}));

beforeEach(() => {
  vi.mocked(listLibrarySkills).mockReset().mockResolvedValue(["demo"]);
  vi.mocked(planLibrarySkill).mockReset().mockResolvedValue({
    skill: "demo",
    canonicalHash: "abc",
    digest: "d1",
    entries: [
      { target: ".claude/skills", relativeFile: "demo/SKILL.md", action: "will-update" },
      {
        target: ".agents/skills",
        relativeFile: "demo/SKILL.md",
        action: "left-alone",
        reason: "用户修改过该副本或该文件不是司舵写入的",
      },
    ],
  });
});

afterEach(() => {
  cleanup();
  setNativeSkillTargetsForTest(null);
});

describe("LibrarySettings (P2 T034)", () => {
  it("shows the skill matrix with conflict, native switch and unsupported rows", async () => {
    render(<LibrarySettings workspace="G:/demo" />);
    expect(await screen.findByText("技能投影矩阵")).toBeInTheDocument();
    expect((await screen.findAllByText("demo")).length).toBeGreaterThan(0);
    expect(screen.getByText("将更新")).toBeInTheDocument();
    expect(screen.getByText("Left alone（冲突/保持原样）")).toBeInTheDocument();
    expect(screen.getByText("原生开关优先")).toBeInTheDocument();
    expect(screen.getByText("无原生开关，按目录生效")).toBeInTheDocument();
    expect(screen.getByText("其他后端（未核实目录）")).toBeInTheDocument();
    expect(screen.getByText("不支持")).toBeInTheDocument();
    expect(screen.getByText("共享技能库投影")).toBeInTheDocument();
  });

  it("keeps other skills visible when one plan fails", async () => {
    vi.mocked(listLibrarySkills).mockResolvedValue(["bad", "good"]);
    vi.mocked(planLibrarySkill).mockImplementation(async (_workspace, skill) => {
      if (skill === "bad") throw new Error("规范技能目录包含链接，拒绝投影");
      return {
        skill,
        canonicalHash: "abc",
        digest: "d",
        entries: [
          {
            target: ".claude/skills",
            relativeFile: `${skill}/SKILL.md`,
            action: "will-update",
          },
        ],
      };
    });
    render(<LibrarySettings workspace="G:/demo" />);
    expect((await screen.findAllByText("good")).length).toBeGreaterThan(0);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "部分技能计划生成失败",
    );
  });

  it("groups plan files by target and uses exported backend facts", async () => {
    setNativeSkillTargetsForTest([
      {
        preset: "brand",
        displayName: "Brand CLI",
        projectDir: ".brand/skills",
        globalDir: "~/.brand/skills",
        projectable: true,
        projectionDir: ".brand/skills",
        bindingId: "brand",
        nativeSwitch: false,
      },
    ]);
    vi.mocked(planLibrarySkill).mockResolvedValueOnce({
      skill: "demo",
      canonicalHash: "abc",
      digest: "d",
      entries: [
        {
          target: ".brand/skills",
          relativeFile: "demo/SKILL.md",
          action: "will-update",
        },
        {
          target: ".brand/skills",
          relativeFile: "demo/references/a.md",
          action: "will-update",
        },
      ],
    });
    render(<LibrarySettings workspace="G:/demo" />);
    expect(await screen.findByText("Brand CLI")).toBeInTheDocument();
    expect(screen.getAllByText("将更新")).toHaveLength(1);
  });
});
