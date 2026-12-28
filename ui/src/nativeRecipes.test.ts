import { afterEach, describe, expect, it, vi } from "vitest";

const { invokeMock, tauriRef } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  tauriRef: { current: true },
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => tauriRef.current,
}));

import {
  deleteHostRecipe,
  hostRecipesMigrated,
  hostRecipesAvailable,
  listHostRecipes,
  markHostRecipesMigrated,
  mergeHostAndGooseRecipes,
  parseRecipeHost,
  recipeToYamlHost,
  recipesPageDisabled,
  resetHostRecipesMigration,
  saveHostRecipe,
} from "./nativeRecipes";
import type { RecipeEntry } from "./recipes";

const hostEntry: RecipeEntry = {
  id: "code-review",
  recipe: {
    version: "1.0.0",
    title: "Code Review",
    description: "review changes",
  },
  file_path: "C:\\Users\\me\\.siduo\\library\\recipes\\code-review.yaml",
  last_modified: "1",
};

describe("host recipe wrappers", () => {
  afterEach(() => {
    invokeMock.mockReset();
    tauriRef.current = true;
    localStorage.clear();
  });

  it("reports Host availability and gates the page honestly", () => {
    expect(hostRecipesAvailable()).toBe(true);
    tauriRef.current = false;
    expect(hostRecipesAvailable()).toBe(false);
    expect(recipesPageDisabled("off", true)).toBe(false);
    expect(recipesPageDisabled("off", false)).toBe(true);
    expect(recipesPageDisabled("unknown", false)).toBe(false);
  });

  it("forwards list/save/delete/yaml/parse commands", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "host_recipe_list") return [hostEntry];
      if (command === "host_recipe_save") return { id: "new", message: "ok" };
      if (command === "host_recipe_delete") return true;
      if (command === "host_recipe_to_yaml") return "title: Code Review\n";
      if (command === "host_recipe_parse") return hostEntry.recipe;
      return undefined;
    });

    await expect(listHostRecipes()).resolves.toEqual([hostEntry]);
    const saved = await saveHostRecipe(hostEntry.recipe, "new");
    expect(saved.id).toBe("new");
    expect(invokeMock).toHaveBeenCalledWith("host_recipe_save", {
      recipe: hostEntry.recipe,
      id: "new",
    });
    await expect(deleteHostRecipe("new")).resolves.toBe(true);
    await expect(recipeToYamlHost(hostEntry.recipe)).resolves.toBe("title: Code Review\n");
    await expect(parseRecipeHost("title: Code Review\n")).resolves.toBe(hostEntry.recipe);
  });

  it("preserves false results so callers can report the miss", async () => {
    invokeMock.mockResolvedValueOnce(false);
    await expect(deleteHostRecipe("ghost")).resolves.toBe(false);
  });

  it("merges Host entries first and lets them win over same-id RPC entries", () => {
    const gooseEntry: RecipeEntry = { ...hostEntry, hostManaged: undefined };
    const gooseOnly: RecipeEntry = {
      ...hostEntry,
      id: "goose-only",
      hostManaged: undefined,
    };
    const merged = mergeHostAndGooseRecipes([hostEntry], [gooseEntry, gooseOnly]);
    expect(merged.map((entry) => entry.id)).toEqual(["code-review", "goose-only"]);
    expect(merged[0].hostManaged).toBe(true);
    expect(merged[1].hostManaged).toBeUndefined();
  });

  it("persists, resets and reads the versioned recipe migration marker", () => {
    resetHostRecipesMigration();
    expect(hostRecipesMigrated()).toBe(false);
    markHostRecipesMigrated();
    expect(localStorage.getItem("siduo.hostRecipeMigration")).toContain(
      '"version":1',
    );
    expect(hostRecipesMigrated()).toBe(true);
    resetHostRecipesMigration();
    expect(hostRecipesMigrated()).toBe(false);
  });
});
