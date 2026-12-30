import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock, tauriRef } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  tauriRef: { current: true },
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => tauriRef.current,
}));

import type { RecipeDefinition, RecipeEntry } from "../recipes";
import {
  hostRecipesMigrated,
  markHostRecipesMigrated,
  resetHostRecipesMigration,
} from "../nativeRecipes";
import { createAppStore } from "./store";

const hostEntry: RecipeEntry = {
  id: "code-review",
  recipe: {
    version: "1.0.0",
    title: "Code Review",
    description: "host copy",
  },
  file_path: "C:\\Users\\me\\.siduo\\library\\recipes\\code-review.yaml",
  last_modified: "1",
};
const gooseEntry: RecipeEntry = {
  id: "goose-only",
  recipe: {
    version: "1.0.0",
    title: "Goose Only",
    description: "goose copy",
  },
  file_path: "C:\\goose\\goose-only.yaml",
  last_modified: "2",
};

function slug(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

interface HostState {
  recipes: RecipeEntry[];
  failSave: boolean;
  saved: Array<{ recipe: RecipeDefinition; id?: string }>;
}

/** Simulates the real Host recipe commands (explicit ids only update). */
function installHost(recipes: RecipeEntry[]): HostState {
  const state: HostState = { recipes: [...recipes], failSave: false, saved: [] };
  invokeMock.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (command === "host_recipe_list") return [...state.recipes];
    if (command === "host_recipe_save") {
      const recipe = args?.recipe as RecipeDefinition;
      const explicitId = typeof args?.id === "string" ? args.id : undefined;
      state.saved.push({ recipe, id: explicitId });
      if (state.failSave) throw new Error("disk full");
      if (explicitId) {
        const existing = state.recipes.find((entry) => entry.id === explicitId);
        if (!existing) throw new Error("配方不存在，无法更新");
        existing.recipe = recipe;
        return { id: explicitId, message: "ok" };
      }
      const base = slug(recipe.title);
      let id = base;
      let counter = 2;
      while (state.recipes.some((entry) => entry.id === id)) {
        id = `${base}-${counter}`;
        counter += 1;
      }
      state.recipes.push({
        id,
        recipe,
        file_path: `C:\\Users\\me\\.siduo\\library\\recipes\\${id}.yaml`,
        last_modified: "0",
      });
      return { id, message: "ok" };
    }
    if (command === "host_recipe_delete") {
      const index = state.recipes.findIndex((entry) => entry.id === args?.id);
      if (index < 0) return false;
      state.recipes.splice(index, 1);
      return true;
    }
    if (command === "host_recipe_to_yaml") return "title: Code Review\n";
    if (command === "host_recipe_parse") return hostEntry.recipe;
    return undefined;
  });
  return state;
}

function fakeConnection(recipes: RecipeEntry[] = [gooseEntry]) {
  return {
    listRecipes: vi.fn(async () => recipes),
    saveRecipe: vi.fn(async () => ({ id: "rpc-saved" })),
    parseRecipe: vi.fn(async () => gooseEntry.recipe),
    recipeToYaml: vi.fn(async () => "title: Goose Only\n"),
    deleteRecipe: vi.fn(async () => undefined),
    initialize: vi.fn(async () => ({ protocolVersion: 1 })),
    onSessionUpdate: vi.fn(),
    onPermissionRequest: vi.fn(),
    onClosed: vi.fn(),
  };
}

function storeWith(connection: ReturnType<typeof fakeConnection>) {
  return createAppStore(async () => connection as never, {
    acpUrl: "ws://127.0.0.1:1/acp",
    token: "token",
    cwd: "G:\\work",
  });
}

describe("recipe actions with the Host recipe library", () => {
  beforeEach(() => {
    localStorage.clear();
    resetHostRecipesMigration();
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  afterEach(() => {
    localStorage.clear();
    resetHostRecipesMigration();
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  it("lists only Host recipes once migrated and never resurrects deleted goose entries", async () => {
    markHostRecipesMigrated();
    const state = installHost([hostEntry]);
    const gooseCopy: RecipeEntry = {
      ...hostEntry,
      recipe: { ...hostEntry.recipe, description: "goose copy" },
    };
    const connection = fakeConnection([gooseCopy, gooseEntry]);
    const store = storeWith(connection);

    const recipes = await store.getState().listRecipes();
    expect(recipes.map((entry) => entry.id)).toEqual(["code-review"]);
    expect(recipes[0]).toMatchObject({ hostManaged: true });
    expect(recipes[0].recipe.description).toBe("host copy");
    // The canonical Host list never consults goose RPC after migration.
    expect(connection.listRecipes).not.toHaveBeenCalled();

    await store.getState().deleteRecipe("code-review");
    expect(invokeMock).toHaveBeenCalledWith("host_recipe_delete", { id: "code-review" });
    expect(connection.deleteRecipe).not.toHaveBeenCalled();
    expect(state.recipes).toEqual([]);

    await expect(store.getState().listRecipes()).resolves.toEqual([]);
    expect(connection.listRecipes).not.toHaveBeenCalled();
  });

  it("reports a Host delete miss as an error without falling back to goose", async () => {
    markHostRecipesMigrated();
    installHost([]);
    const connection = fakeConnection();
    const store = storeWith(connection);

    await expect(store.getState().deleteRecipe("goose-only")).rejects.toThrow(
      "不存在",
    );
    expect(connection.deleteRecipe).not.toHaveBeenCalled();
    expect(invokeMock).toHaveBeenCalledWith("host_recipe_delete", {
      id: "goose-only",
    });
  });

  it("always saves to Host even when goose RPC save is available", async () => {
    markHostRecipesMigrated();
    const state = installHost([]);
    const connection = fakeConnection();
    const store = storeWith(connection);

    await expect(store.getState().saveRecipe(gooseEntry.recipe)).resolves.toBe(
      "goose-only",
    );
    expect(connection.saveRecipe).not.toHaveBeenCalled();
    expect(state.saved).toEqual([{ recipe: gooseEntry.recipe, id: undefined }]);
  });

  it("routes parse and yaml conversion through Host once available", async () => {
    markHostRecipesMigrated();
    installHost([hostEntry]);
    const connection = fakeConnection();
    const store = storeWith(connection);

    await expect(store.getState().recipeToYaml(hostEntry.recipe)).resolves.toBe(
      "title: Code Review\n",
    );
    await expect(store.getState().parseRecipe("title: Code Review\n")).resolves.toEqual(
      hostEntry.recipe,
    );
    expect(connection.recipeToYaml).not.toHaveBeenCalled();
    expect(connection.parseRecipe).not.toHaveBeenCalled();
  });

  it("migrates goose-only recipes on first list and keeps Host entries on conflicts", async () => {
    const state = installHost([hostEntry]);
    const gooseCopy: RecipeEntry = {
      ...hostEntry,
      recipe: { ...hostEntry.recipe, description: "goose copy" },
    };
    const connection = fakeConnection([gooseCopy, gooseEntry]);
    const store = storeWith(connection);

    const recipes = await store.getState().listRecipes();

    expect(recipes.map((entry) => entry.id)).toEqual(["code-review", "goose-only"]);
    expect(recipes.every((entry) => entry.hostManaged === true)).toBe(true);
    expect(recipes[0].recipe.description).toBe("host copy");
    expect(recipes[1].recipe).toEqual(gooseEntry.recipe);
    // Only the goose-only recipe was written; the Host copy was preserved.
    expect(state.saved).toHaveLength(1);
    expect(state.saved[0]).toEqual({ recipe: gooseEntry.recipe, id: undefined });
    expect(hostRecipesMigrated()).toBe(true);

    connection.listRecipes.mockClear();
    const again = await store.getState().listRecipes();
    expect(again.map((entry) => entry.id)).toEqual(["code-review", "goose-only"]);
    expect(again.every((entry) => entry.hostManaged === true)).toBe(true);
    expect(connection.listRecipes).not.toHaveBeenCalled();
  });

  it("does not mark migration when saving a goose recipe fails and retries on the next call", async () => {
    const state = installHost([]);
    const connection = fakeConnection([gooseEntry]);
    const store = storeWith(connection);
    state.failSave = true;

    const first = await store.getState().listRecipes();
    // Failed migration keeps the goose entry visible through the legacy merge.
    expect(first.map((entry) => entry.id)).toEqual(["goose-only"]);
    expect(first[0].hostManaged).toBeUndefined();
    expect(hostRecipesMigrated()).toBe(false);

    state.failSave = false;
    connection.listRecipes.mockClear();
    const second = await store.getState().listRecipes();
    expect(second.map((entry) => entry.id)).toEqual(["goose-only"]);
    expect(second[0].hostManaged).toBe(true);
    expect(hostRecipesMigrated()).toBe(true);
    expect(connection.listRecipes).toHaveBeenCalledTimes(1);

    connection.listRecipes.mockClear();
    await store.getState().listRecipes();
    expect(connection.listRecipes).not.toHaveBeenCalled();
  });

  it("keeps the Host list usable and retries when the goose list cannot be read", async () => {
    const state = installHost([hostEntry]);
    const connection = fakeConnection([gooseEntry]);
    connection.listRecipes.mockRejectedValue(new Error("backend offline"));
    const store = storeWith(connection);

    const first = await store.getState().listRecipes();
    expect(first.map((entry) => entry.id)).toEqual(["code-review"]);
    expect(first[0].hostManaged).toBe(true);
    expect(hostRecipesMigrated()).toBe(false);

    connection.listRecipes.mockResolvedValue([gooseEntry]);
    const second = await store.getState().listRecipes();
    expect(second.map((entry) => entry.id)).toEqual(["code-review", "goose-only"]);
    expect(second.every((entry) => entry.hostManaged === true)).toBe(true);
    expect(state.recipes.map((entry) => entry.id)).toContain("goose-only");
    expect(hostRecipesMigrated()).toBe(true);
  });

  it("keeps the goose RPC path outside Tauri", async () => {
    tauriRef.current = false;
    const connection = fakeConnection();
    const store = storeWith(connection);

    await expect(store.getState().listRecipes()).resolves.toEqual([gooseEntry]);
    await expect(store.getState().saveRecipe(gooseEntry.recipe)).resolves.toBe(
      "rpc-saved",
    );
    await expect(store.getState().recipeToYaml(gooseEntry.recipe)).resolves.toBe(
      "title: Goose Only\n",
    );
    await store.getState().deleteRecipe("goose-only");
    expect(connection.saveRecipe).toHaveBeenCalledTimes(1);
    expect(connection.deleteRecipe).toHaveBeenCalledTimes(1);
    expect(invokeMock).not.toHaveBeenCalled();
    expect(hostRecipesMigrated()).toBe(false);
  });
});
