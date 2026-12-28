import { invoke, isTauri } from "@tauri-apps/api/core";
import type { RecipeDefinition, RecipeEntry } from "./recipes";
import { createVersionedStorage } from "./settings/schema";

export interface SavedHostRecipe {
  id: string;
  message: string;
}

/** Host recipe library lives in the Tauri process; browser builds cannot reach it. */
export function hostRecipesAvailable(): boolean {
  return typeof isTauri === "function" && isTauri();
}

export function recipesPageDisabled(
  capability: "off" | "on" | "unknown",
  hostAvailable: boolean,
): boolean {
  return capability === "off" && !hostAvailable;
}

export async function listHostRecipes(): Promise<RecipeEntry[]> {
  return invoke<RecipeEntry[]>("host_recipe_list");
}

export async function saveHostRecipe(
  recipe: RecipeDefinition,
  id?: string,
): Promise<SavedHostRecipe> {
  return invoke<SavedHostRecipe>("host_recipe_save", { recipe, id });
}

/** Returns false when the Host library has no such recipe; the Host library is canonical. */
export async function deleteHostRecipe(id: string): Promise<boolean> {
  return invoke<boolean>("host_recipe_delete", { id });
}

export async function recipeToYamlHost(recipe: RecipeDefinition): Promise<string> {
  return invoke<string>("host_recipe_to_yaml", { recipe });
}

export async function parseRecipeHost(content: string): Promise<RecipeDefinition> {
  return invoke<RecipeDefinition>("host_recipe_parse", { content });
}

/**
 * Legacy merge helper, kept for the one-time migration failure fallback: when
 * goose recipes could not be copied into the Host library, that call still
 * shows both lists so goose entries stay visible and the next call retries the
 * migration. Host entries win on an id clash. Once the migration marker is
 * set the catalog actions never merge and only read the Host library.
 */
export function mergeHostAndGooseRecipes(
  hostRecipes: RecipeEntry[],
  gooseRecipes: RecipeEntry[],
): RecipeEntry[] {
  const seen = new Set<string>();
  const merged: RecipeEntry[] = [];
  for (const entry of hostRecipes) {
    if (seen.has(entry.id)) continue;
    seen.add(entry.id);
    merged.push({ ...entry, hostManaged: true });
  }
  for (const entry of gooseRecipes) {
    if (seen.has(entry.id)) continue;
    seen.add(entry.id);
    merged.push(entry);
  }
  return merged;
}

const HOST_RECIPE_MIGRATION_KEY = "siduo.hostRecipeMigration";

const migrationStorage = createVersionedStorage<{ migrated: boolean }>({
  key: HOST_RECIPE_MIGRATION_KEY,
  version: 1,
  empty: () => ({ migrated: false }),
  parse: (value) => {
    if (!value || typeof value !== "object" || Array.isArray(value)) {
      return undefined;
    }
    const migrated = (value as { migrated?: unknown }).migrated;
    return typeof migrated === "boolean" ? { migrated } : undefined;
  },
});

/**
 * One-time goose recipe → Host migration marker. The marker is global (not
 * per backend): the Host recipe library is global and canonical, so switching
 * backends must not re-import old goose data (which would resurrect entries
 * the user deleted from Host).
 */
export function hostRecipesMigrated(): boolean {
  return migrationStorage.load().migrated;
}

export function markHostRecipesMigrated(): void {
  migrationStorage.save({ migrated: true });
}

/** Uninstall/rollback and test cleanup for the one-time migration marker. */
export function resetHostRecipesMigration(): void {
  try {
    globalThis.localStorage?.removeItem(HOST_RECIPE_MIGRATION_KEY);
  } catch {
    // Storage may be unavailable; the in-memory behavior stays Host-only.
  }
}
