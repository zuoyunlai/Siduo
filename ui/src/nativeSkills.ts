import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Availability } from "./backendCapabilities";
import type { SkillEntry, SkillInput } from "./skills";

/** Host-provided skill directory for a backend preset (currently claude-code). */
export interface NativeSkillScope {
  preset: string;
  projectDir: string;
  globalDir: string;
}

export interface NativeSkillProviderState {
  loading: boolean;
  scope: NativeSkillScope | null;
}

export interface NativeSkillSupportingFile {
  path: string;
  content: string;
}

/** Human-readable backend name for the native skill-managed presets. */
export function nativeSkillBackendName(preset: string): string {
  switch (preset) {
    case "claude-code":
      return "Claude Code";
    case "codex":
      return "Codex";
    case "gemini":
      return "Gemini CLI";
    case "qwen-code":
      return "Qwen Code";
    case "kimi":
      return "Kimi Code";
    case "qoder":
      return "Qoder";
    case "codebuddy":
      return "CodeBuddy";
    default:
      return preset;
  }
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
    const scope = await invoke<NativeSkillScope | null>("native_skill_scope", {
      workspace,
    });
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
): Promise<SkillEntry[]> {
  const imported = await invoke<SkillEntry[]>("native_skill_import", {
    workspace,
    data,
    global,
  });
  return Array.isArray(imported) ? imported : [];
}
