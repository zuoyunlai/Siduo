import { createVersionedStorage } from "./settings/schema";

export type SkillOutcome = "useful" | "partial" | "failed";

export interface SkillOutcomeCounts {
  useful: number;
  partial: number;
  failed: number;
  lastAt: string | null;
}

export type SkillFeedbackMap = Record<string, SkillOutcomeCounts>;

const MAX_COUNT = 1_000_000_000;

function cleanCount(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value) || value <= 0) {
    return 0;
  }
  return Math.min(Math.floor(value), MAX_COUNT);
}

function parseEntry(value: unknown): SkillOutcomeCounts | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const record = value as Record<string, unknown>;
  const useful = cleanCount(record.useful);
  const partial = cleanCount(record.partial);
  const failed = cleanCount(record.failed);
  if (useful + partial + failed === 0) return null;
  const lastAt =
    typeof record.lastAt === "string" && record.lastAt.trim() !== ""
      ? record.lastAt
      : null;
  return { useful, partial, failed, lastAt };
}

function parseFeedback(value: unknown): SkillFeedbackMap {
  const out: SkillFeedbackMap = {};
  if (!value || typeof value !== "object" || Array.isArray(value)) return out;
  for (const [rawName, rawEntry] of Object.entries(
    value as Record<string, unknown>,
  )) {
    const name = rawName.trim();
    if (!name || name.length > 200) continue;
    const entry = parseEntry(rawEntry);
    if (entry) out[name] = entry;
  }
  return out;
}

const storage = createVersionedStorage<SkillFeedbackMap>({
  key: "siduo.skillFeedback.v1",
  version: 1,
  empty: () => ({}),
  parse: parseFeedback,
});

export function loadSkillFeedback(): SkillFeedbackMap {
  return storage.load();
}

export interface SkillOutcomeStats {
  total: number;
  useful: number;
  partial: number;
  failed: number;
  successRate: number | null;
  lastAt: string | null;
}

export function skillOutcomeStats(
  feedback: SkillFeedbackMap,
  name: string,
): SkillOutcomeStats {
  const entry = feedback[name];
  if (!entry) {
    return {
      total: 0,
      useful: 0,
      partial: 0,
      failed: 0,
      successRate: null,
      lastAt: null,
    };
  }
  const total = entry.useful + entry.partial + entry.failed;
  return {
    total,
    useful: entry.useful,
    partial: entry.partial,
    failed: entry.failed,
    successRate: total > 0 ? entry.useful / total : null,
    lastAt: entry.lastAt,
  };
}

export function recordSkillOutcome(
  name: string,
  outcome: SkillOutcome,
  now: number = Date.now(),
): SkillFeedbackMap {
  const trimmed = name.trim();
  if (!trimmed) return storage.load();
  const current = storage.load();
  const previous = current[trimmed] ?? {
    useful: 0,
    partial: 0,
    failed: 0,
    lastAt: null,
  };
  const next: SkillFeedbackMap = {
    ...current,
    [trimmed]: {
      ...previous,
      [outcome]: Math.min(previous[outcome] + 1, MAX_COUNT),
      lastAt: new Date(now).toISOString(),
    },
  };
  storage.save(next);
  return next;
}
