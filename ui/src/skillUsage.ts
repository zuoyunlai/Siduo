import type { TranscriptItem } from "./acp/transcript";

const SKILL_TOOL_NAMES = new Set(["load_skill", "skill"]);

function isSkillToolName(toolName: string): boolean {
  return SKILL_TOOL_NAMES.has(toolName) || toolName.endsWith("__load_skill");
}

function skillNameFromInput(rawInput: Record<string, unknown> | undefined): string | null {
  if (!rawInput) return null;
  for (const key of ["name", "skill", "skill_name"]) {
    const value = rawInput[key];
    if (typeof value === "string" && value.trim()) return value.trim();
  }
  return null;
}

export function skillNameFromTitle(title: string): string | null {
  const separator = title.indexOf("·");
  if (separator === -1) return null;
  const name = title.slice(separator + 1).trim();
  return name ? name : null;
}

export interface SkillHit {
  id: string;
  name: string;
}

export function skillHits(items: TranscriptItem[] | null | undefined): SkillHit[] {
  const hits: SkillHit[] = [];
  if (!items) return hits;
  for (const item of items) {
    if (item.kind !== "tool") continue;
    const tool = (item.toolName ?? "").toLowerCase();
    const title = item.title ?? "";
    const isSkillTool =
      isSkillToolName(tool) || /^load\s+skill\b/i.test(title);
    if (!isSkillTool) continue;
    const name =
      skillNameFromTitle(title) ?? skillNameFromInput(item.rawInput);
    if (!name) continue;
    hits.push({ id: item.id || item.toolCallId, name });
  }
  return hits;
}

export function skillUsage(
  items: TranscriptItem[] | null | undefined,
): Map<string, number> {
  const counts = new Map<string, number>();
  for (const hit of skillHits(items)) {
    counts.set(hit.name, (counts.get(hit.name) ?? 0) + 1);
  }
  return counts;
}
