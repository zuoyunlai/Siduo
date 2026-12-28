import { invoke, isTauri } from "@tauri-apps/api/core";
import type { GooseApp } from "./apps";
import { createVersionedStorage } from "./settings/schema";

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

/** Returns null when the Host library has no such app; the Host library is canonical. */
export async function exportNativeApp(name: string): Promise<string | null> {
  return invoke<string | null>("native_app_export", { name });
}

/** Returns false when the Host library has no such app; the Host library is canonical. */
export async function deleteNativeApp(name: string): Promise<boolean> {
  return invoke<boolean>("native_app_delete", { name });
}

/**
 * Rebuilds the goose `GooseApp.to_html()` document from a goose list entry
 * (`text` is the clean HTML with the JSON-LD metadata stripped) so the Host
 * library can import it during the one-time migration. Mirrors goose's
 * metadata injection points (`</head>`, `<html>`, or a wrapping document).
 */
export function gooseAppToHtml(app: GooseApp): string | null {
  if (typeof app.text !== "string" || app.text.length === 0) return null;
  const extras = app as GooseApp & {
    windowProps?: { width?: number; height?: number; resizable?: boolean };
    prd?: string;
  };
  const metadata: Record<string, unknown> = {
    "@context": "urn:goose.ai:schema",
    "@type": "GooseApp",
    name: app.name,
  };
  if (app.description) metadata.description = app.description;
  if (extras.windowProps) {
    const { width, height, resizable } = extras.windowProps;
    if (typeof width === "number") metadata.width = width;
    if (typeof height === "number") metadata.height = height;
    if (typeof resizable === "boolean") metadata.resizable = resizable;
  }
  if (app.mcpServers && app.mcpServers.length > 0) {
    metadata.mcpServers = app.mcpServers;
  }
  const metadataScript = `  <script type="application/ld+json">\n${JSON.stringify(metadata, null, 2)}\n  </script>`;
  const prdScript = extras.prd
    ? `  <script type="application/x-goose-prd">\n${extras.prd}\n  </script>`
    : "";
  const scripts = prdScript
    ? `${metadataScript}\n${prdScript}\n`
    : `${metadataScript}\n`;
  const html = app.text;
  const headPos = html.indexOf("</head>");
  if (headPos >= 0) {
    return `${html.slice(0, headPos)}${scripts}${html.slice(headPos)}`;
  }
  const htmlPos = html.indexOf("<html");
  if (htmlPos >= 0) {
    const close = html.indexOf(">", htmlPos);
    if (close >= 0) {
      return `${html.slice(0, close + 1)}\n<head>\n${scripts}</head>${html.slice(close + 1)}`;
    }
  }
  return `<html>\n<head>\n${scripts}</head>\n<body>\n${html}\n</body>\n</html>`;
}

/**
 * Legacy merge helper, kept for the one-time migration failure fallback: when
 * goose apps could not be copied into the Host library, that call still shows
 * both lists so goose entries stay visible and the next call retries the
 * migration. Host entries win on a normalized (case-insensitive) name clash.
 * Once the migration marker is set the catalog actions never merge and only
 * read the Host library.
 */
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

const HOST_APP_MIGRATION_KEY = "siduo.hostAppMigration";

const migrationStorage = createVersionedStorage<{ migrated: boolean }>({
  key: HOST_APP_MIGRATION_KEY,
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
 * One-time goose app → Host migration marker. The marker is global (not per
 * backend): the Host app library is global and canonical, so switching
 * backends must not re-import old goose data (which would resurrect entries
 * the user deleted from Host).
 */
export function hostAppsMigrated(): boolean {
  return migrationStorage.load().migrated;
}

export function markHostAppsMigrated(): void {
  migrationStorage.save({ migrated: true });
}

/** Uninstall/rollback and test cleanup for the one-time migration marker. */
export function resetHostAppsMigration(): void {
  try {
    globalThis.localStorage?.removeItem(HOST_APP_MIGRATION_KEY);
  } catch {
    // Storage may be unavailable; the in-memory behavior stays Host-only.
  }
}
