import { invoke } from "@tauri-apps/api/core";

export type LibraryPlanAction = "no-change" | "will-update" | "will-link" | "left-alone";

export interface LibraryPlanEntry {
  target: string;
  relativeFile: string;
  action: LibraryPlanAction;
  reason?: string;
}

export interface LibraryUpdatePlan {
  skill: string;
  canonicalHash: string;
  entries: LibraryPlanEntry[];
  digest: string;
}

export interface LibraryApplyOutcome {
  updated: number;
  linked: number;
  fallbackCopied: number;
  skipped: number;
}

export interface LibraryRemoveOutcome {
  removed: number;
  retainedModified: number;
}

export interface LibrarySkillDetail {
  name: string;
  description: string;
  content: string;
}

export interface LibrarySkillInput extends LibrarySkillDetail {
  create: boolean;
}

export async function listLibrarySkills(workspace: string): Promise<string[]> {
  const listed = await invoke<unknown>("library_list", { workspace });
  return Array.isArray(listed)
    ? listed.filter((item): item is string => typeof item === "string")
    : [];
}

export function planLibrarySkill(
  workspace: string,
  skill: string,
  junction = false,
): Promise<LibraryUpdatePlan> {
  return invoke<LibraryUpdatePlan>("library_plan", { workspace, skill, junction });
}

export function applyLibraryPlan(
  workspace: string,
  skill: string,
  digest: string,
  junction = false,
): Promise<LibraryApplyOutcome> {
  return invoke<LibraryApplyOutcome>("library_apply", { workspace, skill, digest, junction });
}

export function removeLibrarySkill(workspace: string, skill: string): Promise<LibraryRemoveOutcome> {
  return invoke<LibraryRemoveOutcome>("library_remove", { workspace, skill });
}

export interface LibraryProjectionBinding {
  hostId: string;
  backendId: string;
  workspaceId?: string;
  delivery: "copy" | "junction";
  state: "on" | "off";
}

export async function listLibraryBindings(
  workspace: string,
): Promise<LibraryProjectionBinding[]> {
  const listed = await invoke<unknown>("library_bindings_list", { workspace });
  return Array.isArray(listed) ? (listed as LibraryProjectionBinding[]) : [];
}

export async function setLibraryBinding(
  workspace: string,
  binding: LibraryProjectionBinding,
): Promise<LibraryProjectionBinding[]> {
  const saved = await invoke<unknown>("library_binding_set", {
    workspace,
    binding,
  });
  return Array.isArray(saved) ? (saved as LibraryProjectionBinding[]) : [];
}

export function copyLibrarySkillRemote(
  workspace: string,
  skill: string,
  destination: string,
): Promise<string> {
  return invoke<string>("library_copy_remote", { workspace, skill, destination });
}

export function getLibrarySkill(
  workspace: string,
  skill: string,
): Promise<LibrarySkillDetail> {
  return invoke<LibrarySkillDetail>("library_skill_get", { workspace, skill });
}

export function saveLibrarySkill(
  workspace: string,
  input: LibrarySkillInput,
): Promise<LibrarySkillDetail> {
  return invoke<LibrarySkillDetail>("library_skill_save", { workspace, input });
}

export function deleteLibrarySkill(
  workspace: string,
  skill: string,
): Promise<void> {
  return invoke("library_skill_delete", { workspace, skill });
}

export async function listGlobalLibrarySkills(): Promise<string[]> {
  const listed = await invoke<unknown>("library_global_skill_list");
  return Array.isArray(listed)
    ? listed.filter((item): item is string => typeof item === "string")
    : [];
}

export function getGlobalLibrarySkill(
  skill: string,
): Promise<LibrarySkillDetail> {
  return invoke<LibrarySkillDetail>("library_global_skill_get", { skill });
}

export function saveGlobalLibrarySkill(
  input: LibrarySkillInput,
): Promise<LibrarySkillDetail> {
  return invoke<LibrarySkillDetail>("library_global_skill_save", { input });
}

export function deleteGlobalLibrarySkill(skill: string): Promise<void> {
  return invoke("library_global_skill_delete", { skill });
}

export function copyGlobalLibrarySkillToWorkspace(
  workspace: string,
  skill: string,
): Promise<void> {
  return invoke("library_global_skill_copy_to_workspace", {
    workspace,
    skill,
  });
}
