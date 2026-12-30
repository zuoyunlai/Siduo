import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Availability } from "./backendCapabilities";
import type { SkillEntry, SkillInput } from "./skills";

/** Host-provided skill directory for a backend preset (currently claude-code). */
export interface NativeSkillScope {
  preset: string;
  displayName?: string;
  projectDir: string;
  globalDir: string;
}

/** One row exported from the Rust adapter facts table (`native_skill_targets`). */
export interface NativeSkillTarget {
  preset: string;
  displayName: string;
  projectDir: string;
  globalDir: string;
  projectable: boolean;
  projectionDir: string | null;
  bindingId: string | null;
  nativeSwitch: boolean;
}

export interface NativeSkillProviderState {
  loading: boolean;
  scope: NativeSkillScope | null;
  targets: NativeSkillTarget[];
}

export interface NativeSkillSupportingFile {
  path: string;
  content: string;
}

let nativeSkillTargetsCache: NativeSkillTarget[] | null = null;
let nativeSkillTargetsPromise: Promise<NativeSkillTarget[]> | null = null;

function normalizeNativeSkillTargets(raw: unknown): NativeSkillTarget[] {
  if (!Array.isArray(raw)) return [];
  const targets: NativeSkillTarget[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object") continue;
    const record = item as Record<string, unknown>;
    if (
      typeof record.preset !== "string" ||
      typeof record.displayName !== "string" ||
      typeof record.projectDir !== "string" ||
      typeof record.globalDir !== "string"
    ) {
      continue;
    }
    const projectionDir =
      typeof record.projectionDir === "string" ? record.projectionDir : null;
    targets.push({
      preset: record.preset,
      displayName: record.displayName,
      projectDir: record.projectDir,
      globalDir: record.globalDir,
      projectable:
        typeof record.projectable === "boolean"
          ? record.projectable
          : projectionDir !== null,
      projectionDir,
      bindingId: typeof record.bindingId === "string" ? record.bindingId : null,
      nativeSwitch: record.nativeSwitch === true,
    });
  }
  return targets;
}

/** Targets already loaded from the Host, or an empty list before load. */
export function cachedNativeSkillTargets(): readonly NativeSkillTarget[] {
  return nativeSkillTargetsCache ?? [];
}

/** Test seam: inject (or clear) the exported target cache without IPC. */
export function setNativeSkillTargetsForTest(
  targets: readonly NativeSkillTarget[] | null,
): void {
  nativeSkillTargetsCache = targets ? [...targets] : null;
  nativeSkillTargetsPromise = null;
}

/**
 * Loads the adapter facts table exported by Rust once per session. Fails
 * closed to an empty list outside Tauri or when the command is unavailable,
 * so callers fall back to the raw preset instead of crashing.
 */
export async function loadNativeSkillTargets(): Promise<NativeSkillTarget[]> {
  if (nativeSkillTargetsCache) return nativeSkillTargetsCache;
  if (nativeSkillTargetsPromise) return nativeSkillTargetsPromise;
  nativeSkillTargetsPromise = (async () => {
    try {
      if (typeof isTauri !== "function" || !isTauri()) return [];
      const raw = await invoke<unknown>("native_skill_targets");
      const targets = normalizeNativeSkillTargets(raw);
      nativeSkillTargetsCache = targets;
      return targets;
    } catch {
      return [];
    } finally {
      nativeSkillTargetsPromise = null;
    }
  })();
  return nativeSkillTargetsPromise;
}

/**
 * Human-readable backend name for a native skill-managed preset, resolved from
 * the exported targets table. Falls back to the scope-provided label and then
 * to the raw preset when the table has not loaded.
 */
export function nativeSkillBackendName(
  preset: string,
  targets: readonly NativeSkillTarget[] = cachedNativeSkillTargets(),
  fallback?: string,
): string {
  if (!preset) return preset;
  const exported = targets.find((target) => target.preset === preset);
  if (exported) return exported.displayName;
  return fallback || preset;
}

/**
 * Only a backend whose goose-extension skills family is `off` AND whose host
 * native skill scope is unavailable gets the unsupported page. While the scope
 * is still loading we keep the page attemptable (unknown is not off).
 */
export function skillPageDisabled(
  capability: Availability,
  provider: NativeSkillProviderState,
): boolean {
  return capability === "off" && !provider.loading && provider.scope === null;
}

export async function nativeSkillScope(
  workspace: string,
): Promise<NativeSkillScope | null> {
  try {
    if (!workspace || typeof isTauri !== "function" || !isTauri()) return null;
    const [scope] = await Promise.all([
      invoke<NativeSkillScope | null>("native_skill_scope", { workspace }),
      loadNativeSkillTargets(),
    ]);
    if (
      !scope ||
      typeof scope !== "object" ||
      typeof scope.preset !== "string" ||
      typeof scope.projectDir !== "string" ||
      typeof scope.globalDir !== "string"
    ) {
      return null;
    }
    return scope;
  } catch {
    return null;
  }
}

export async function listNativeSkills(
  workspace: string,
): Promise<SkillEntry[]> {
  const entries = await invoke<SkillEntry[]>("native_skill_list", {
    workspace,
  });
  return Array.isArray(entries) ? entries : [];
}

export async function createNativeSkill(
  workspace: string,
  input: SkillInput,
): Promise<void> {
  await invoke("native_skill_create", { workspace, input });
}

export async function updateNativeSkill(
  workspace: string,
  entry: SkillEntry,
  input: Pick<SkillInput, "name" | "description" | "content">,
): Promise<void> {
  await invoke("native_skill_update", {
    workspace,
    path: entry.path,
    global: entry.global,
    name: input.name,
    description: input.description,
    content: input.content,
  });
}

export async function deleteNativeSkill(
  workspace: string,
  entry: SkillEntry,
): Promise<void> {
  await invoke("native_skill_delete", {
    workspace,
    path: entry.path,
    global: entry.global,
  });
}

export function exportNativeSkill(
  entry: SkillEntry,
  supportingFiles: NativeSkillSupportingFile[] = [],
): {
  json: string;
  filename: string;
} {
  const payload: Record<string, unknown> = {
    version: 1,
    type: "skill",
    name: entry.name,
    description: entry.description,
    content: entry.content,
  };
  if (entry.properties && Object.keys(entry.properties).length > 0) {
    payload.properties = entry.properties;
  }
  if (supportingFiles.length > 0) {
    payload.supportingFiles = supportingFiles;
  }
  return {
    json: JSON.stringify(payload, null, 2),
    filename: `${entry.name}.skill.json`,
  };
}

/**
 * Exports a Host-managed skill together with its supporting files. The list
 * command returns paths only, so the file contents are read from the Host on
 * demand through `native_skill_supporting_files`; skills without supporting
 * files keep the original five-field version 1 shape.
 */
export async function exportNativeSkillWithFiles(
  workspace: string,
  entry: SkillEntry,
): Promise<{ json: string; filename: string }> {
  let supportingFiles: NativeSkillSupportingFile[] = [];
  if (entry.supportingFiles && entry.supportingFiles.length > 0) {
    const read = await invoke<NativeSkillSupportingFile[]>(
      "native_skill_supporting_files",
      { workspace, path: entry.path, global: entry.global },
    );
    if (Array.isArray(read)) supportingFiles = read;
  }
  return exportNativeSkill(entry, supportingFiles);
}

export async function importNativeSkills(
  workspace: string,
  data: string,
  global: boolean,
  allowRiskyProperties = false,
): Promise<SkillEntry[]> {
  const args: Record<string, unknown> = { workspace, data, global };
  if (allowRiskyProperties) args.allowRiskyProperties = true;
  const imported = await invoke<SkillEntry[]>("native_skill_import", args);
  return Array.isArray(imported) ? imported : [];
}
