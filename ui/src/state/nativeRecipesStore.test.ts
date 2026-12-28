import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock, tauriRef } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  tauriRef: { current: true },
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => tauriRef.current,
}));

import type { RecipeEntry } from "../recipes";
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

function fakeConnection() {
  return {
    listRecipes: vi.fn(async () => [gooseEntry]),
    saveRecipe: vi.fn(async () => ({ id: "rpc-saved" })),
    parseRecipe: vi.fn(async () => gooseEntry.recipe),
    recipeToYaml: vi.fn(async () => "title: Goose Only\n"),
    deleteRecipe: vi.fn(async () => undefined),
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
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  afterEach(() => {
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  it("merges Host recipes with goose RPC recipes and keeps Host entries authoritative", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "host_recipe_list") return [hostEntry];
      return undefined;
    });
    const connection = fakeConnection();
    const store = storeWith(connection);

    const recipes = await store.getState().listRecipes();

    expect(recipes.map((entry) => entry.id)).toEqual(["code-review", "goose-only"]);
    expect(recipes[0].hostManaged).toBe(true);
    expect(recipes[1].hostManaged).toBeUndefined();
  });

  it("saves through goose when available and through Host otherwise", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "host_recipe_save") return { id: "host-saved", message: "ok" };
      return undefined;
    });
    const connection = fakeConnection();
    const store = storeWith(connection);

    await expect(
      store.getState().saveRecipe(gooseEntry.recipe),
    ).resolves.toBe("rpc-saved");
    expect(connection.saveRecipe).toHaveBeenCalledTimes(1);
    expect(invokeMock).not.toHaveBeenCalledWith(
      "host_recipe_save",
      expect.anything(),
    );

    const bareConnection = fakeConnection();
    delete (bareConnection as { saveRecipe?: unknown }).saveRecipe;
    const bareStore = storeWith(bareConnection);
    await expect(
      bareStore.getState().saveRecipe(gooseEntry.recipe),
    ).resolves.toBe("host-saved");
    expect(invokeMock).toHaveBeenCalledWith(
      "host_recipe_save",
      expect.objectContaining({ recipe: gooseEntry.recipe }),
    );
  });

  it("routes yaml conversion through Host and falls back to goose for delete misses", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "host_recipe_to_yaml") return "title: Code Review\n";
      if (command === "host_recipe_delete") return false;
      return undefined;
    });
    const connection = fakeConnection();
    const store = storeWith(connection);

    await expect(store.getState().recipeToYaml(hostEntry.recipe)).resolves.toBe(
      "title: Code Review\n",
    );
    expect(connection.recipeToYaml).not.toHaveBeenCalled();

    await store.getState().deleteRecipe("code-review");
    expect(connection.deleteRecipe).toHaveBeenCalledWith("code-review");
  });

  it("keeps the goose RPC path outside Tauri", async () => {
    tauriRef.current = false;
    const connection = fakeConnection();
    const store = storeWith(connection);

    await expect(store.getState().listRecipes()).resolves.toEqual([gooseEntry]);
    await expect(store.getState().recipeToYaml(gooseEntry.recipe)).resolves.toBe(
      "title: Goose Only\n",
    );
    await store.getState().deleteRecipe("goose-only");
    expect(connection.deleteRecipe).toHaveBeenCalledTimes(1);
    expect(invokeMock).not.toHaveBeenCalledWith("host_recipe_list", expect.anything());
  });
});
