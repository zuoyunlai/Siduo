import type { TranscriptItem } from "./acp/transcript";
import { skillHits } from "./skillUsage";

const STORAGE_KEY = "siduo.skillUsage.v1";
// Keep enough hashed history that long transcripts are never rescanned as new
// hits; trimming used to evict ids after 2,000 entries and recount them on replay.
const SEEN_LIMIT = 100_000;

function hashId(id: string): string {
  let first = 0x811c9dc5;
  let second = 0x9e3779b9;
  for (let index = 0; index < id.length; index += 1) {
    const code = id.charCodeAt(index);
    first ^= code;
    first = Math.imul(first, 16777619) >>> 0;
    second ^= code + index;
    second = Math.imul(second, 2246822519) >>> 0;
  }
  return `${first.toString(16).padStart(8, "0")}${second
    .toString(16)
    .padStart(8, "0")}`;
}

function seenKey(entry: string): string {
  return entry.startsWith("h:") ? entry : `h:${hashId(entry)}`;
}

export interface SkillUsageTotals {
  counts: Record<string, number>;
  seen: string[];
}

export function loadSkillUsage(): SkillUsageTotals {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return { counts: {}, seen: [] };
    const parsed = JSON.parse(raw) as Partial<SkillUsageTotals>;
    const counts: Record<string, number> = {};
    if (parsed.counts && typeof parsed.counts === "object") {
      for (const [name, value] of Object.entries(parsed.counts)) {
        if (typeof value === "number" && Number.isFinite(value) && value > 0) {
          counts[name] = value;
        }
      }
    }
    const seen = Array.isArray(parsed.seen)
      ? parsed.seen.filter((id): id is string => typeof id === "string")
      : [];
    return { counts, seen };
  } catch {
    return { counts: {}, seen: [] };
  }
}

export function saveSkillUsage(totals: SkillUsageTotals): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(totals));
  } catch {
    // Storage full or unavailable: usage totals are best-effort.
  }
}

export function recordSkillUsage(
  items: TranscriptItem[] | null | undefined,
  totals: SkillUsageTotals = loadSkillUsage(),
): { totals: SkillUsageTotals; changed: boolean } {
  const seen = new Set(totals.seen.map(seenKey));
  const counts = { ...totals.counts };
  let changed = false;
  for (const hit of skillHits(items)) {
    const key = hit.id ? `h:${hashId(hit.id)}` : "";
    if (!key || seen.has(key)) continue;
    seen.add(key);
    counts[hit.name] = (counts[hit.name] ?? 0) + 1;
    changed = true;
  }
  if (!changed) return { totals, changed };
  const seenList = [...seen];
  const trimmed =
    seenList.length > SEEN_LIMIT ? seenList.slice(-SEEN_LIMIT) : seenList;
  return { totals: { counts, seen: trimmed }, changed: true };
}

export function totalFor(totals: SkillUsageTotals, name: string): number {
  return totals.counts[name] ?? 0;
}

interface TrackerOptions {
  load?: () => SkillUsageTotals;
  save?: (totals: SkillUsageTotals) => void;
  schedule?: (callback: () => void) => void;
}

export function createSkillUsageTracker(options: TrackerOptions = {}) {
  const load = options.load ?? loadSkillUsage;
  const save = options.save ?? saveSkillUsage;
  const schedule =
    options.schedule ??
    ((callback: () => void) => {
      window.setTimeout(callback, 500);
    });
  let totals: SkillUsageTotals | null = null;
  let pending: TranscriptItem[] | null = null;
  let scheduled = false;

  return (items: TranscriptItem[] | null | undefined) => {
    pending = items ?? null;
    if (scheduled) return;
    scheduled = true;
    schedule(() => {
      scheduled = false;
      const base = totals ?? load();
      const result = recordSkillUsage(pending, base);
      totals = result.totals;
      if (result.changed) save(result.totals);
    });
  };
}
