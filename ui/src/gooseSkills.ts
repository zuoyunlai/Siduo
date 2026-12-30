import type { AcpConnection } from "./acp/connection";
import { listNativeSkills } from "./nativeSkills";
import type { SkillEntry } from "./skills";

function normalizePath(path: string): string {
  let normalized = path.replace(/\\/g, "/");
  if (normalized.startsWith("//?/UNC/")) {
    normalized = `//${normalized.slice(8)}`;
  } else if (normalized.startsWith("//?/")) {
    normalized = normalized.slice(4);
  }
  return normalized.replace(/\/+$/, "").toLowerCase();
}

/**
 * Mirrors the order in goose's `all_skill_dirs_with_snapshot`: project
 * `.agents`/`.goose`/`.claude`, project plugins, global `~/.agents`, config-dir
 * skills, other global dirs, user plugins, builtin.
 */
function gooseRank(entry: SkillEntry): number {
  if (entry.type === "builtinSkill" || entry.path.startsWith("builtin://")) {
    return 6;
  }
  const path = normalizePath(entry.path);
  const plugin = path.includes("/plugins/");
  if (!entry.global) return plugin ? 1 : 0;
  if (path.includes("/.agents/skills")) return 2;
  if (path.includes("/goose/config/skills")) return 3;
  if (plugin) return 5;
  return 4;
}

/**
 * Merges Host-owned `.agents/skills` entries with the read-only source layers
 * goose reports (plugins, config-dir skills, builtin, other global dirs).
 * Shadowing is recomputed by the goose directory priority so Host-authoritative
 * entries can shadow plugin/global entries exactly as goose does on load.
 */
export function mergeGooseSkillLayers(
  hostEntries: SkillEntry[],
  rpcLayers: SkillEntry[],
): SkillEntry[] {
  const hostPaths = new Set(hostEntries.map((entry) => normalizePath(entry.path)));
  const extras = rpcLayers
    .filter((entry) => !hostPaths.has(normalizePath(entry.path)))
    .map((entry) => ({ ...entry, hostManaged: false }));
  const combined = [
    ...hostEntries.map((entry) => ({ ...entry, hostManaged: true })),
    ...extras,
  ];
  const ordered = combined
    .map((entry, index) => ({ entry, index, rank: gooseRank(entry) }))
    .sort((left, right) => left.rank - right.rank || left.index - right.index)
    .map(({ entry }) => entry);
  const seen = new Set<string>();
  return ordered.map((entry) => {
    const key = entry.name.toLowerCase();
    const shadowed = seen.has(key);
    seen.add(key);
    const properties = { ...(entry.properties ?? {}) };
    if (shadowed) {
      properties.shadowed = true;
    } else {
      delete properties.shadowed;
    }
    return { ...entry, properties };
  });
}

export async function listGooseSkillLayers(
  conn: AcpConnection,
  workspace: string,
): Promise<SkillEntry[]> {
  const hostEntries = await listNativeSkills(workspace).catch(() => []);
  let rpcLayers: SkillEntry[] = [];
  try {
    if (conn.listSkillLayers) {
      rpcLayers = await conn.listSkillLayers(workspace);
    } else if (conn.listSkills) {
      rpcLayers = await conn.listSkills(workspace);
    }
  } catch {
    rpcLayers = [];
  }
  return mergeGooseSkillLayers(hostEntries, rpcLayers);
}
