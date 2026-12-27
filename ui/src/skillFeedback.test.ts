import { beforeEach, describe, expect, it } from "vitest";
import {
  loadSkillFeedback,
  recordSkillOutcome,
  skillOutcomeStats,
} from "./skillFeedback";
import { loadSkillUsage, saveSkillUsage, totalFor } from "./skillUsageStore";

describe("skillFeedback", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("records explicit outcomes and derives the success rate from them", () => {
    expect(skillOutcomeStats(loadSkillFeedback(), "verify").successRate).toBeNull();

    let map = recordSkillOutcome(
      "verify",
      "useful",
      Date.parse("2026-12-27T12:00:00.000Z"),
    );
    expect(skillOutcomeStats(map, "verify")).toMatchObject({
      total: 1,
      useful: 1,
      successRate: 1,
      lastAt: "2026-12-27T12:00:00.000Z",
    });

    map = recordSkillOutcome("verify", "useful");
    map = recordSkillOutcome("verify", "failed");
    expect(skillOutcomeStats(map, "verify")).toMatchObject({
      total: 3,
      useful: 2,
      partial: 0,
      failed: 1,
      successRate: 2 / 3,
    });
  });

  it("persists outcomes across loads", () => {
    recordSkillOutcome("review", "partial");
    expect(skillOutcomeStats(loadSkillFeedback(), "review")).toMatchObject({
      total: 1,
      partial: 1,
      successRate: 0,
    });
  });

  it("keeps the existing load counts untouched", () => {
    saveSkillUsage({ counts: { verify: 4 }, seen: ["a"] });
    recordSkillOutcome("verify", "useful");

    expect(totalFor(loadSkillUsage(), "verify")).toBe(4);
    expect(loadSkillUsage().seen).toEqual(["a"]);
    expect(window.localStorage.getItem("zoder.skillUsage.v1")).toContain(
      '"counts"',
    );
    expect(window.localStorage.getItem("zoder.skillFeedback.v1")).toContain(
      '"useful":1',
    );
  });

  it("sanitizes malformed storage and ignores invalid entries", () => {
    window.localStorage.setItem("zoder.skillFeedback.v1", "{not json");
    expect(loadSkillFeedback()).toEqual({});

    window.localStorage.setItem(
      "zoder.skillFeedback.v1",
      JSON.stringify({
        version: 1,
        value: {
          good: { useful: 2.9, partial: -1, failed: "x", lastAt: 42 },
          zero: { useful: 0, partial: 0, failed: 0 },
          "": { useful: 1 },
          bad: null,
          long: {
            useful: 1,
            partial: 0,
            failed: 0,
            lastAt: "2026-12-27T00:00:00.000Z",
          },
        },
      }),
    );

    const loaded = loadSkillFeedback();
    expect(loaded.good).toEqual({
      useful: 2,
      partial: 0,
      failed: 0,
      lastAt: null,
    });
    expect(loaded.long).toBeDefined();
    expect(loaded.zero).toBeUndefined();
    expect(loaded.bad).toBeUndefined();
    expect(Object.keys(loaded)).not.toContain("");
  });

  it("ignores blank skill names", () => {
    expect(recordSkillOutcome("   ", "useful")).toEqual({});
    expect(loadSkillFeedback()).toEqual({});
  });

  it("stores only counts and a timestamp", () => {
    recordSkillOutcome(
      "verify",
      "useful",
      Date.parse("2026-12-27T12:00:00.000Z"),
    );
    const raw = JSON.parse(
      window.localStorage.getItem("zoder.skillFeedback.v1") ?? "{}",
    );
    expect(raw).toEqual({
      version: 1,
      value: {
        verify: {
          useful: 1,
          partial: 0,
          failed: 0,
          lastAt: "2026-12-27T12:00:00.000Z",
        },
      },
    });
  });
});
