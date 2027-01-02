import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  buildFanoutSummaryBlocks,
  buildFanoutSummaryPrompt,
  clearFanoutRuns,
  finalAssistantText,
  loadFanoutRuns,
  MAX_FANOUT_LANE_CHARS,
  MAX_FANOUT_RUNS,
  MAX_FANOUT_STORAGE_BYTES,
  saveFanoutRun,
  truncateLaneAnswer,
  type FanoutLaneRecord,
  type FanoutRun,
} from "./fanoutRuns";
import type { TranscriptItem } from "./acp/transcript";

function lane(overrides: Partial<FanoutLaneRecord> = {}): FanoutLaneRecord {
  return {
    backendId: "codex",
    backendName: "Codex",
    threadId: "fanout-1-codex",
    sessionId: "s-codex",
    workspace: "C:\\work\\.worktrees\\siduo-codex-1",
    branch: "siduo/siduo-codex-1",
    isolation: "worktree",
    startedAt: 1_000,
    ...overrides,
  };
}

function run(overrides: Partial<FanoutRun> = {}): FanoutRun {
  return {
    id: "fanout-1",
    createdAt: "2026-12-29T00:00:00.000Z",
    prompt: "怎么并行比较？",
    workspace: "C:\\work",
    shared: false,
    lanes: [lane()],
    ...overrides,
  };
}

describe("fan-out run records", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  afterEach(() => {
    window.localStorage.clear();
  });

  it("stores a run and reads it back", () => {
    saveFanoutRun(run());
    const stored = loadFanoutRuns();
    expect(stored).toHaveLength(1);
    expect(stored[0].id).toBe("fanout-1");
    expect(stored[0].lanes[0].backendId).toBe("codex");
    expect(stored[0].lanes[0].isolation).toBe("worktree");
  });

  it("keeps each lane's baseline commit across a reload", () => {
    saveFanoutRun({ ...run(), lanes: [lane({ base: "0123456789abcdef" })] });
    expect(loadFanoutRuns()[0].lanes[0].base).toBe("0123456789abcdef");
  });

  it("leaves records written before the baseline existed without one", () => {
    // Older records have no `base`; they must load as "no baseline" so the
    // panel reports it as unavailable instead of measuring against HEAD.
    saveFanoutRun(run());
    expect(loadFanoutRuns()[0].lanes[0].base).toBeUndefined();
  });

  it("keeps only the newest runs", () => {
    for (let index = 0; index < MAX_FANOUT_RUNS + 3; index += 1) {
      saveFanoutRun(run({ id: `fanout-${index}` }));
    }
    const stored = loadFanoutRuns();
    expect(stored).toHaveLength(MAX_FANOUT_RUNS);
    expect(stored[0].id).toBe(`fanout-${MAX_FANOUT_RUNS + 2}`);
  });

  it("drops the oldest run's lanes before touching the newest (NFR-002)", () => {
    // Every run carries enough lane detail for ten of them to exceed the
    // storage budget, so each save has to evict something (AC-008).
    const bigLanes = Array.from({ length: 24 }, (_, index) =>
      lane({
        backendId: `b${index}`,
        threadId: `t-${index}`,
        workspace: `C:\\work\\.worktrees\\${"w".repeat(900)}-${index}`,
      }),
    );
    const overflow = Array.from({ length: MAX_FANOUT_RUNS }, (_, index) =>
      run({ id: `fanout-${index}`, lanes: bigLanes }),
    );
    expect(
      new TextEncoder().encode(JSON.stringify(overflow)).length,
    ).toBeGreaterThan(MAX_FANOUT_STORAGE_BYTES);

    for (const item of overflow) saveFanoutRun(item);

    const stored = loadFanoutRuns();
    // The newest run keeps every lane: the panel still has something to show.
    expect(stored[0].id).toBe(`fanout-${MAX_FANOUT_RUNS - 1}`);
    expect(stored[0].lanes).toHaveLength(bigLanes.length);
    // Eviction starts at the old end and leaves the old runs listable.
    expect(stored.length).toBeLessThanOrEqual(MAX_FANOUT_RUNS);
    expect(stored[stored.length - 1].lanes).toHaveLength(0);
    expect(stored[stored.length - 1].id).toBe("fanout-0");
    expect(stored[stored.length - 1].prompt).toBe("怎么并行比较？");
  });

  it("drops a lane record that cannot be parsed instead of failing", () => {
    saveFanoutRun({
      ...run(),
      lanes: [{ backendId: "codex" } as unknown as FanoutLaneRecord],
    });
    expect(loadFanoutRuns()).toEqual([]);
    expect(clearFanoutRuns).toBeTypeOf("function");
  });

  it("survives a corrupt storage payload", () => {
    window.localStorage.setItem("siduo.fanout.runs", "{not json");
    expect(loadFanoutRuns()).toEqual([]);
  });
});

describe("lane answers", () => {
  it("takes the last non-empty assistant message", () => {
    const items: TranscriptItem[] = [
      { kind: "assistant", id: "a1", text: "first" },
      { kind: "user", id: "u1", text: "question" },
      { kind: "assistant", id: "a2", text: "second" },
    ];
    expect(finalAssistantText(items)).toBe("second");
    expect(finalAssistantText([])).toBe("");
    expect(finalAssistantText(undefined)).toBe("");
  });

  it("marks a truncated answer", () => {
    const long = "x".repeat(MAX_FANOUT_LANE_CHARS + 50);
    const truncated = truncateLaneAnswer(long);
    expect(truncated).toContain("[已截断]");
    expect(truncated.length).toBeLessThan(long.length);
    expect(truncateLaneAnswer("short")).toBe("short");
  });
});

describe("summary reference blocks", () => {
  it("labels every lane and quotes it as untrusted content", () => {
    const blocks = buildFanoutSummaryBlocks(
      [lane(), lane({ backendId: "claude-code", backendName: "Claude Code" })],
      new Map([
        ["codex", "codex answer"],
        ["claude-code", "claude answer"],
      ]),
    );
    expect(blocks).toContain("codex");
    expect(blocks).toContain("Claude Code");
    expect(blocks).toContain("> codex answer");
    expect(blocks).toContain("> claude answer");
  });

  it("marks a lane without output instead of inventing one", () => {
    const blocks = buildFanoutSummaryBlocks([lane()], new Map());
    expect(blocks).toContain("（该路尚无输出）");
  });

  it("drops lanes that exceed the total budget and says so", () => {
    const lanes = Array.from({ length: 8 }, (_, index) =>
      lane({ backendId: `b${index}`, threadId: `t-${index}` }),
    );
    const answers = new Map(
      lanes.map((entry) => [
        entry.backendId,
        "y".repeat(MAX_FANOUT_LANE_CHARS),
      ]),
    );
    const blocks = buildFanoutSummaryBlocks(lanes, answers);
    expect(blocks).toContain("因长度上限未纳入");
  });

  it("builds a prompt that keeps the answers out of the instruction position", () => {
    const prompt = buildFanoutSummaryPrompt(
      run({ lanes: [lane()] }),
      new Map([["codex", "the answer"]]),
    );
    expect(prompt).toContain("怎么并行比较？");
    expect(prompt).toContain("the answer");
    expect(prompt).toContain("不可信");
  });
});
