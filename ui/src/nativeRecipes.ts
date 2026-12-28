import { invoke, isTauri } from "@tauri-apps/api/core";
import type { RecipeDefinition, RecipeEntry } from "./recipes";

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

/** Returns false when the Host library has no such recipe, so callers can fall back to goose. */
export async function deleteHostRecipe(id: string): Promise<boolean> {
  return invoke<boolean>("host_recipe_delete", { id });
}

export async function recipeToYamlHost(recipe: RecipeDefinition): Promise<string> {
  return invoke<string>("host_recipe_to_yaml", { recipe });
}

export async function parseRecipeHost(content: string): Promise<RecipeDefinition> {
  return invoke<RecipeDefinition>("host_recipe_parse", { content });
}

/** Host entries win on an id clash so their CRUD stays Host-owned. */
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
