import { invoke, isTauri } from "@tauri-apps/api/core";
import type { GooseApp } from "./apps";

export interface ImportedNativeApp {
  name: string;
  message: string;
}

/** Host app library lives in the Tauri process; browser builds cannot reach it. */
export function hostAppsAvailable(): boolean {
  return typeof isTauri === "function" && isTauri();
}

export function appsPageDisabled(
  capability: "off" | "on" | "unknown",
  hostAvailable: boolean,
): boolean {
  return capability === "off" && !hostAvailable;
}

export async function listNativeApps(): Promise<GooseApp[]> {
  const apps = await invoke<GooseApp[]>("native_app_list");
  return apps.map((app) => ({ ...app, hostManaged: true }));
}

export async function importNativeApp(html: string): Promise<ImportedNativeApp> {
  return invoke<ImportedNativeApp>("native_app_import", { html });
}

/** Returns null when the Host library has no such app, so callers can fall back to goose. */
export async function exportNativeApp(name: string): Promise<string | null> {
  return invoke<string | null>("native_app_export", { name });
}

/** Returns false when the Host library has no such app, so callers can fall back to goose. */
export async function deleteNativeApp(name: string): Promise<boolean> {
  return invoke<boolean>("native_app_delete", { name });
}

/** Host entries win on a normalized name clash so their CRUD stays Host-owned. */
export function mergeHostAndGooseApps(
  hostApps: GooseApp[],
  gooseApps: GooseApp[],
): GooseApp[] {
  const seen = new Set<string>();
  const merged: GooseApp[] = [];
  for (const app of hostApps) {
    const key = app.name.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    merged.push({ ...app, hostManaged: true });
  }
  for (const app of gooseApps) {
    const key = app.name.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    merged.push(app);
  }
  return merged;
}
