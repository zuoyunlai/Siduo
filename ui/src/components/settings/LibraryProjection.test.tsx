import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { LibraryProjection } from "./LibraryProjection";
import { renderWithShortcuts } from "../../test-utils";
import { setNativeSkillTargetsForTest } from "../../nativeSkills";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const mockedInvoke = vi.mocked(invoke);

function route(handler: (cmd: string, args: Record<string, unknown>) => unknown) {
  mockedInvoke.mockImplementation(async (cmd: string, args?: unknown) => {
    return handler(cmd, (args ?? {}) as Record<string, unknown>);
  });
}

afterEach(() => {
  cleanup();
  mockedInvoke.mockReset();
  setNativeSkillTargetsForTest(null);
  localStorage.clear();
});

describe("LibraryProjection", () => {
  it("reviews a plan and applies the exact digest", async () => {
    const calls: string[] = [];
    route((cmd, args) => {
      calls.push(`${cmd}:${String(args.skill ?? "")}`);
      if (cmd === "library_list") return ["demo"];
      if (cmd === "library_plan") {
        return {
          skill: "demo",
          canonicalHash: "abc",
          digest: "digest-1",
          entries: [
            { target: ".agents/skills", relativeFile: "demo/SKILL.md", action: "will-update" },
            { target: ".claude/skills", relativeFile: "demo/SKILL.md", action: "left-alone", reason: "用户修改过该副本或该文件不是司舵写入的" },
          ],
        };
      }
      if (cmd === "library_apply") return { updated: 1, linked: 0, fallbackCopied: 0, skipped: 1 };
      return [];
    });
    render(<LibraryProjection workspace="G:/demo" />);
    const review = await screen.findByRole("button", { name: "查看计划" });
    fireEvent.click(review);
    expect(await screen.findByText("将更新")).toBeTruthy();
    expect(screen.getByText("保持原样")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "应用此计划" }));
    expect(await screen.findByText("已更新 1 个目标，链接 0 个，回退复制 0 个，跳过 1 个")).toBeTruthy();
    expect(calls).toContain("library_apply:demo");
    const applyCall = mockedInvoke.mock.calls.find(([cmd]) => cmd === "library_apply");
    expect(applyCall?.[1]).toEqual({ workspace: "G:/demo", skill: "demo", digest: "digest-1", junction: false });
  });

  it("shows errors from plan failures", async () => {
    route((cmd) => {
      if (cmd === "library_list") return ["demo"];
      throw new Error("工作区未受信任，不能投影技能");
    });
    render(<LibraryProjection workspace="G:/demo" />);
    fireEvent.click(await screen.findByRole("button", { name: "查看计划" }));
    expect((await screen.findByRole("alert")).textContent).toContain("工作区未受信任");
  });

  it("passes the junction option to plan and apply when enabled", async () => {
    route((cmd) => {
      if (cmd === "library_list") return ["demo"];
      if (cmd === "library_plan") {
        return {
          skill: "demo",
          canonicalHash: "abc",
          digest: "digest-link",
          entries: [
            { target: ".agents/skills", relativeFile: "demo", action: "will-link" },
            { target: ".claude/skills", relativeFile: "demo", action: "no-change" },
          ],
        };
      }
      if (cmd === "library_apply") return { updated: 0, linked: 1, fallbackCopied: 0, skipped: 1 };
      return [];
    });
    render(<LibraryProjection workspace="G:/demo" />);
    fireEvent.click(await screen.findByLabelText("使用链接（junction，默认关闭）"));
    fireEvent.click(await screen.findByRole("button", { name: "查看计划" }));
    expect(await screen.findByText("将链接")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "应用此计划" }));
    await screen.findByText("已更新 0 个目标，链接 1 个，回退复制 0 个，跳过 1 个");
    const planCall = mockedInvoke.mock.calls
      .filter(([cmd]) => cmd === "library_plan")
      .at(-1);
    expect(planCall?.[1]).toEqual({ workspace: "G:/demo", skill: "demo", junction: true });
    const applyCall = mockedInvoke.mock.calls.find(([cmd]) => cmd === "library_apply");
    expect(applyCall?.[1]).toEqual({
      workspace: "G:/demo",
      skill: "demo",
      digest: "digest-link",
      junction: true,
    });
  });

  it("shows the reviewed plan digest and persists per-backend projection bindings", async () => {
    let bindings: Array<Record<string, unknown>> = [];
    route((cmd, args) => {
      if (cmd === "library_list") return ["demo"];
      if (cmd === "library_bindings_list") return bindings;
      if (cmd === "library_binding_set") {
        bindings = [args.binding as Record<string, unknown>];
        return bindings;
      }
      if (cmd === "library_plan") {
        return {
          skill: "demo",
          canonicalHash: "abc",
          digest: "digest-reviewed-1",
          entries: [
            { target: ".agents/skills", relativeFile: "demo/SKILL.md", action: "will-update" },
            { target: ".claude/skills", relativeFile: "demo/SKILL.md", action: "no-change" },
          ],
        };
      }
      return [];
    });
    render(<LibraryProjection workspace="G:/demo" />);
    const delivery = await screen.findByLabelText("投影方式：共享根（.agents/skills）");
    fireEvent.change(delivery, { target: { value: "junction" } });
    await screen.findByText("已保存投影绑定");
    expect(mockedInvoke.mock.calls.find(([cmd]) => cmd === "library_binding_set")?.[1]).toEqual({
      workspace: "G:/demo",
      binding: {
        hostId: "local",
        backendId: "shared",
        delivery: "junction",
        state: "on",
      },
    });
    const enabled = screen.getByLabelText("启用投影：共享根（.agents/skills）");
    fireEvent.click(enabled);
    await waitFor(() => {
      const calls = mockedInvoke.mock.calls.filter(([cmd]) => cmd === "library_binding_set");
      expect(calls.at(-1)?.[1]).toEqual({
        workspace: "G:/demo",
        binding: {
          hostId: "local",
          backendId: "shared",
          delivery: "junction",
          state: "off",
        },
      });
    });

    fireEvent.click(screen.getByRole("button", { name: "查看计划" }));
    expect(await screen.findByText("digest-reviewed-1")).toBeTruthy();
    expect(screen.getByText(/后端：共享根/)).toBeTruthy();
  });

  it("shows each planned file and follows workspace changes", async () => {
    route((cmd) => {
      if (cmd === "library_list") return ["demo"];
      if (cmd === "library_bindings_list") return [];
      if (cmd === "library_plan") {
        return {
          skill: "demo",
          canonicalHash: "abc",
          digest: "digest-multi",
          entries: [
            { target: ".claude/skills", relativeFile: "demo/SKILL.md", action: "will-update" },
            { target: ".claude/skills", relativeFile: "demo/references/a.md", action: "will-update" },
          ],
        };
      }
      return [];
    });
    const { rerender } = render(<LibraryProjection workspace="G:/a" />);
    fireEvent.click(await screen.findByRole("button", { name: "查看计划" }));
    expect(await screen.findByText("demo/references/a.md")).toBeTruthy();
    expect(screen.getByText("demo/SKILL.md")).toBeTruthy();

    rerender(<LibraryProjection workspace="G:/b" />);
    await waitFor(() =>
      expect(screen.getByLabelText("工作区路径")).toHaveValue("G:/b"),
    );
  });

  it("creates, edits, and deletes canonical shared skills", async () => {
    let skills = ["demo"];
    const saved: Array<Record<string, unknown>> = [];
    route((cmd, args) => {
      if (cmd === "library_list") return [...skills];
      if (cmd === "library_bindings_list") return [];
      if (cmd === "library_plan") {
        return { skill: "demo", canonicalHash: "h", digest: "d", entries: [] };
      }
      if (cmd === "library_skill_get") {
        return { name: "demo", description: "old desc", content: "old body" };
      }
      if (cmd === "library_skill_save") {
        const input = args.input as Record<string, unknown>;
        saved.push(input);
        if (input.create) skills.push(String(input.name));
        return input;
      }
      if (cmd === "library_skill_delete") {
        skills = skills.filter((skill) => skill !== String(args.skill));
        return null;
      }
      return [];
    });
    renderWithShortcuts(<LibraryProjection workspace="G:/demo" />);

    fireEvent.click(await screen.findByRole("button", { name: "新建共享技能" }));
    fireEvent.change(screen.getByLabelText("共享技能名称"), {
      target: { value: "review" },
    });
    fireEvent.change(screen.getByLabelText("共享技能描述"), {
      target: { value: "当审查时使用" },
    });
    fireEvent.change(screen.getByLabelText("共享技能内容"), {
      target: { value: "review body" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存共享技能" }));
    await waitFor(() =>
      expect(saved).toContainEqual({
        name: "review",
        description: "当审查时使用",
        content: "review body",
        create: true,
      }),
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "编辑共享技能 demo" }),
    );
    await waitFor(() =>
      expect(screen.getByLabelText("共享技能内容")).toHaveValue("old body"),
    );
    fireEvent.change(screen.getByLabelText("共享技能内容"), {
      target: { value: "new body" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存共享技能" }));
    await waitFor(() =>
      expect(saved).toContainEqual({
        name: "demo",
        description: "old desc",
        content: "new body",
        create: false,
      }),
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "删除共享技能 review" }),
    );
    const dialog = await screen.findByRole("dialog", { name: /review/ });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("library_skill_delete", {
        workspace: "G:/demo",
        skill: "review",
      }),
    );
  });

  it("shows pending projection updates and applies them all", async () => {
    let applied = false;
    const applyCalls: Array<Record<string, unknown>> = [];
    route((cmd, args) => {
      if (cmd === "library_list") return ["demo"];
      if (cmd === "library_bindings_list") return [];
      if (cmd === "library_plan") {
        return {
          skill: "demo",
          canonicalHash: "abc",
          digest: "digest-pending",
          entries: [
            {
              target: ".claude/skills",
              relativeFile: "demo/SKILL.md",
              action: applied ? "no-change" : "will-update",
            },
          ],
        };
      }
      if (cmd === "library_apply") {
        applyCalls.push(args);
        applied = true;
        return { updated: 1, linked: 0, fallbackCopied: 0, skipped: 0 };
      }
      return [];
    });
    render(<LibraryProjection workspace="G:/demo" />);
    expect(
      await screen.findByText("有 1 个技能有待投影更新"),
    ).toBeInTheDocument();
    expect(screen.getByText("待投影 1")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "投影全部待更新" }));
    await waitFor(() => expect(applyCalls).toHaveLength(1));
    expect(applyCalls[0]).toEqual({
      workspace: "G:/demo",
      skill: "demo",
      digest: "digest-pending",
      junction: false,
    });
    expect(
      await screen.findByText("已更新 1 个待投影技能"),
    ).toBeInTheDocument();
  });

  it("auto-projects pending updates when enabled", async () => {
    localStorage.setItem("siduo.libraryAutoProject", "1");
    let applied = false;
    route((cmd) => {
      if (cmd === "library_list") return ["demo"];
      if (cmd === "library_bindings_list") return [];
      if (cmd === "library_plan") {
        return {
          skill: "demo",
          canonicalHash: "abc",
          digest: "digest-auto",
          entries: [
            {
              target: ".claude/skills",
              relativeFile: "demo/SKILL.md",
              action: applied ? "no-change" : "will-update",
            },
          ],
        };
      }
      if (cmd === "library_apply") {
        applied = true;
        return { updated: 1, linked: 0, fallbackCopied: 0, skipped: 0 };
      }
      return [];
    });
    render(<LibraryProjection workspace="G:/demo" />);
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("library_apply", {
        workspace: "G:/demo",
        skill: "demo",
        digest: "digest-auto",
        junction: false,
      }),
    );
    expect(await screen.findByText("已自动投影 1 个技能")).toBeInTheDocument();
  });

  it("derives projection binding rows from the exported targets table", async () => {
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
    route((cmd) => (cmd === "library_list" ? [] : []));
    render(<LibraryProjection workspace="G:/demo" />);
    expect(
      await screen.findByLabelText("启用投影：Brand CLI（.brand/skills）"),
    ).toBeTruthy();
  });

  it("removes every projection with one explicit action", async () => {
    const removed: string[] = [];
    route((cmd, args) => {
      if (cmd === "library_list") return ["demo", "review"];
      if (cmd === "library_bindings_list") return [];
      if (cmd === "library_remove") {
        removed.push(String(args.skill));
        return { removed: 2, retainedModified: 0 };
      }
      return [];
    });
    render(<LibraryProjection workspace="G:/demo" />);
    fireEvent.click(await screen.findByRole("button", { name: "撤销全部投影" }));
    await screen.findByText("已撤销全部投影：移除 4 份副本，保留 0 份已修改副本");
    expect(removed).toEqual(["demo", "review"]);
  });
});
