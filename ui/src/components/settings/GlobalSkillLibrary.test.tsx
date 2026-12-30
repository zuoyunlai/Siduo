import { cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { GlobalSkillLibrary } from "./GlobalSkillLibrary";
import { renderWithShortcuts } from "../../test-utils";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const mockedInvoke = vi.mocked(invoke);

function route(handler: (cmd: string, args: Record<string, unknown>) => unknown) {
  mockedInvoke.mockImplementation(async (cmd: string, args?: unknown) =>
    handler(cmd, (args ?? {}) as Record<string, unknown>),
  );
}

beforeEach(() => mockedInvoke.mockReset());
afterEach(() => {
  cleanup();
  mockedInvoke.mockReset();
});

describe("GlobalSkillLibrary", () => {
  it("creates, edits, copies to workspace, and deletes global skills", async () => {
    let skills = ["shared"];
    const saved: Array<Record<string, unknown>> = [];
    route((cmd, args) => {
      if (cmd === "library_global_skill_list") return [...skills];
      if (cmd === "library_global_skill_get") {
        return { name: "shared", description: "old desc", content: "old body" };
      }
      if (cmd === "library_global_skill_save") {
        const input = args.input as Record<string, unknown>;
        saved.push(input);
        if (input.create) skills.push(String(input.name));
        return input;
      }
      if (cmd === "library_global_skill_delete") {
        skills = skills.filter((skill) => skill !== String(args.skill));
        return null;
      }
      if (cmd === "library_global_skill_copy_to_workspace") return null;
      return [];
    });
    const copied = vi.fn();
    renderWithShortcuts(
      <GlobalSkillLibrary workspace="G:/work" onCopied={copied} />,
    );
    expect(await screen.findByText("shared")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "新建全局共享技能" }));
    fireEvent.change(screen.getByLabelText("全局技能名称"), {
      target: { value: "global-new" },
    });
    fireEvent.change(screen.getByLabelText("全局技能描述"), {
      target: { value: "desc" },
    });
    fireEvent.change(screen.getByLabelText("全局技能内容"), {
      target: { value: "body" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存全局技能" }));
    await waitFor(() =>
      expect(saved).toContainEqual({
        name: "global-new",
        description: "desc",
        content: "body",
        create: true,
      }),
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "编辑全局技能 shared" }),
    );
    await waitFor(() =>
      expect(screen.getByLabelText("全局技能内容")).toHaveValue("old body"),
    );
    fireEvent.change(screen.getByLabelText("全局技能内容"), {
      target: { value: "new body" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存全局技能" }));
    await waitFor(() =>
      expect(saved).toContainEqual({
        name: "shared",
        description: "old desc",
        content: "new body",
        create: false,
      }),
    );

    fireEvent.click(
      await screen.findByRole("button", {
        name: "复制全局技能 shared 到工作区",
      }),
    );
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "library_global_skill_copy_to_workspace",
        { workspace: "G:/work", skill: "shared" },
      ),
    );
    expect(copied).toHaveBeenCalled();

    fireEvent.click(
      await screen.findByRole("button", { name: "删除全局技能 shared" }),
    );
    const dialog = await screen.findByRole("dialog", { name: /shared/ });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "library_global_skill_delete",
        { skill: "shared" },
      ),
    );
  });
});
