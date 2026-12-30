import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { BundleSettings } from "./BundleSettings";
import { renderWithShortcuts } from "../../test-utils";
import {
  bundleManifest,
  recipeBundleItem,
  skillBundleItem,
} from "../../bundles";

const { storeState, invokeMock, recordRecipeImport, recordSkillLocks } =
  vi.hoisted(() => ({
    storeState: {
      listSkills: vi.fn(),
      exportSkill: vi.fn(),
      importSkill: vi.fn(),
      listRecipes: vi.fn(),
      saveRecipe: vi.fn(),
      workspace: "G:\\work",
    },
    invokeMock: vi.fn(),
    recordRecipeImport: vi.fn(),
    recordSkillLocks: vi.fn(),
  }));

vi.mock("../../state/store", () => ({
  useAppStore: (selector: (state: typeof storeState) => unknown) =>
    selector(storeState),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => false,
}));
vi.mock("../../recipeSources", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../recipeSources")>()),
  recordRecipeImport,
}));
vi.mock("../../skillsLock", () => ({ recordSkillLocks }));

const skill = {
  type: "skill",
  name: "review",
  description: "review",
  content: "body",
  path: "G:\\work\\.agents\\skills\\review",
  global: false,
  writable: true,
};
const recipe = {
  id: "code-review",
  recipe: {
    version: "1.0.0",
    title: "代码审查",
    description: "审查",
    instructions: "检查",
  },
  file_path: "C:\\recipes\\code-review.yaml",
  last_modified: "2026-12-09T00:00:00Z",
};

describe("BundleSettings", () => {
  beforeEach(() => {
    for (const fn of [
      storeState.listSkills,
      storeState.exportSkill,
      storeState.importSkill,
      storeState.listRecipes,
      storeState.saveRecipe,
      invokeMock,
      recordRecipeImport,
      recordSkillLocks,
    ]) {
      fn.mockReset();
    }
    storeState.listSkills.mockResolvedValue([skill]);
    storeState.exportSkill.mockResolvedValue({
      json: '{"version":1,"type":"skill","name":"review"}',
      filename: "review.json",
    });
    storeState.importSkill.mockResolvedValue([skill]);
    storeState.listRecipes.mockResolvedValue([recipe]);
    storeState.saveRecipe.mockResolvedValue("new-recipe");
    invokeMock.mockResolvedValue("null");
  });

  afterEach(cleanup);

  it("exports a hashed bundle", async () => {
    render(<BundleSettings />);
    fireEvent.click(
      screen.getByRole("button", { name: "导出全部技能与配方" }),
    );

    await waitFor(
      () =>
        expect(
          (screen.getByLabelText("集合包 JSON") as HTMLTextAreaElement).value,
        ).toContain('"kind": "skill"'),
      { timeout: 5000 },
    );
  });

  it("skips read-only skills when exporting a bundle", async () => {
    const readOnly = { ...skill, name: "builtin", writable: false };
    storeState.listSkills.mockResolvedValue([skill, readOnly]);
    render(<BundleSettings />);
    fireEvent.click(
      screen.getByRole("button", { name: "导出全部技能与配方" }),
    );

    await waitFor(
      () =>
        expect(
          (screen.getByLabelText("集合包 JSON") as HTMLTextAreaElement).value,
        ).toContain('"kind": "skill"'),
      { timeout: 5000 },
    );
    expect(storeState.exportSkill).toHaveBeenCalledTimes(1);
    expect(storeState.exportSkill).toHaveBeenCalledWith(skill);
  });

  it("verifies and imports a bundle", async () => {
    const bundle = bundleManifest(
      { name: "team", title: "团队包" },
      [
        await skillBundleItem(
          "review",
          '{"version":1,"type":"skill","name":"review"}',
        ),
        await recipeBundleItem("代码审查", recipe.recipe),
      ],
    );
    render(<BundleSettings />);
    fireEvent.change(screen.getByLabelText("导入集合包 JSON"), {
      target: { value: JSON.stringify(bundle) },
    });
    fireEvent.click(screen.getByRole("button", { name: "校验并导入" }));

    expect(await screen.findByText("导入预览")).toBeInTheDocument();
    expect(screen.getAllByText(/review|代码审查/).length).toBeGreaterThan(0);
    expect(storeState.importSkill).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "确认导入" }));

    await waitFor(
      () =>
        expect(storeState.importSkill).toHaveBeenCalledWith(
          '{"version":1,"type":"skill","name":"review"}',
          false,
        ),
      { timeout: 5000 },
    );
    expect(storeState.saveRecipe).toHaveBeenCalledWith(recipe.recipe);
    expect(await screen.findByText(/已导入集合包/)).toBeInTheDocument();
  });

  it("clears a reviewed bundle preview when the pasted text changes", async () => {
    const bundle = bundleManifest(
      { name: "team", title: "团队包" },
      [
        await skillBundleItem(
          "review",
          '{"version":1,"type":"skill","name":"review"}',
        ),
      ],
    );
    render(<BundleSettings />);
    fireEvent.change(screen.getByLabelText("导入集合包 JSON"), {
      target: { value: JSON.stringify(bundle) },
    });
    fireEvent.click(screen.getByRole("button", { name: "校验并导入" }));
    expect(await screen.findByText("导入预览")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("导入集合包 JSON"), {
      target: { value: "{}" },
    });
    expect(screen.queryByText("导入预览")).not.toBeInTheDocument();
  });

  it("confirms executable frontmatter fields before importing a bundle skill", async () => {
    const riskyData = JSON.stringify({
      version: 1,
      type: "skill",
      name: "review",
      description: "d",
      content: "body",
      properties: { hooks: { PreToolUse: [] } },
    });
    const bundle = bundleManifest(
      { name: "team", title: "团队包" },
      [await skillBundleItem("review", riskyData)],
    );
    renderWithShortcuts(<BundleSettings />);
    fireEvent.change(screen.getByLabelText("导入集合包 JSON"), {
      target: { value: JSON.stringify(bundle) },
    });
    fireEvent.click(screen.getByRole("button", { name: "校验并导入" }));
    expect(await screen.findByText("导入预览")).toBeInTheDocument();
    expect(screen.getByText("可执行 frontmatter：hooks")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
    const dialog = await screen.findByRole("dialog", { name: /hooks/ });
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    expect(storeState.importSkill).not.toHaveBeenCalled();
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "确认导入" })).not.toBeDisabled(),
    );

    fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
    const second = await screen.findByRole("dialog", { name: /hooks/ });
    fireEvent.click(within(second).getByRole("button", { name: "确认" }));
    await waitFor(() =>
      expect(storeState.importSkill).toHaveBeenCalledWith(
        riskyData,
        false,
        { allowRiskyProperties: true },
      ),
    );
  });

  it("rejects a tampered bundle", async () => {
    const bundle = bundleManifest(
      { name: "team", title: "团队包" },
      [await skillBundleItem("review", "original")],
    );
    bundle.items[0] = { ...bundle.items[0], data: "tampered" } as never;
    render(<BundleSettings />);
    fireEvent.change(screen.getByLabelText("导入集合包 JSON"), {
      target: { value: JSON.stringify(bundle) },
    });
    fireEvent.click(screen.getByRole("button", { name: "校验并导入" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("哈希不匹配");
    expect(storeState.importSkill).not.toHaveBeenCalled();
  });
});
