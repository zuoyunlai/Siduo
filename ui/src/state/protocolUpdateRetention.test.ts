import { afterEach, describe, expect, it } from "vitest";
import {
  clearRetainedUpdates,
  clearRetainedUpdatesForBackend,
  getRetainedUpdates,
  MAX_RETAINED_PROTOCOL_UPDATES,
  MAX_RETAINED_SESSIONS,
  retainUnknownUpdate,
} from "./protocolUpdateRetention";

describe("protocolUpdateRetention", () => {
  afterEach(() => clearRetainedUpdates());

  it("keeps at most 64 kinds per session and evicts the oldest", () => {
    expect(MAX_RETAINED_PROTOCOL_UPDATES).toBe(64);
    for (let index = 0; index < 80; index += 1) {
      retainUnknownUpdate("bundled:s1", {
        sessionUpdate: `future_${index}`,
        index,
      });
    }
    const retained = getRetainedUpdates("bundled:s1");
    expect(retained).toHaveLength(64);
    const kinds = retained.map((entry) => entry.kind);
    expect(kinds[0]).toBe("future_16");
    expect(kinds.at(-1)).toBe("future_79");
  });

  it("keeps the latest payload for a repeated kind without growing", () => {
    retainUnknownUpdate("bundled:s1", { sessionUpdate: "notice_x", value: 1 });
    retainUnknownUpdate("bundled:s1", { sessionUpdate: "notice_x", value: 2 });
    const retained = getRetainedUpdates("bundled:s1");
    expect(retained).toHaveLength(1);
    expect(retained[0]).toMatchObject({
      kind: "notice_x",
      update: { sessionUpdate: "notice_x", value: 2 },
    });
  });

  it("isolates sessions and can clear one session", () => {
    retainUnknownUpdate("bundled:s1", { sessionUpdate: "k", value: "one" });
    retainUnknownUpdate("other:s1", { sessionUpdate: "k", value: "two" });
    expect(getRetainedUpdates("bundled:s1")[0].update).toMatchObject({
      value: "one",
    });
    expect(getRetainedUpdates("other:s1")[0].update).toMatchObject({
      value: "two",
    });
    clearRetainedUpdates("bundled:s1");
    expect(getRetainedUpdates("bundled:s1")).toEqual([]);
    expect(getRetainedUpdates("other:s1")).toHaveLength(1);
  });

  it("bounds retained sessions with LRU eviction and clears one backend prefix", () => {
    expect(MAX_RETAINED_SESSIONS).toBe(32);
    for (let index = 0; index < 33; index += 1) {
      retainUnknownUpdate(`b:s${index}`, {
        sessionUpdate: "k",
        value: index,
      });
    }
    expect(getRetainedUpdates("b:s0")).toEqual([]);
    expect(getRetainedUpdates("b:s32")).toHaveLength(1);
    // Refresh s1 so s2 becomes the oldest; adding s33 evicts s2, not s1.
    retainUnknownUpdate("b:s1", { sessionUpdate: "k2", value: 1 });
    retainUnknownUpdate("b:s33", { sessionUpdate: "k", value: 33 });
    expect(getRetainedUpdates("b:s1")).toHaveLength(2);
    expect(getRetainedUpdates("b:s2")).toEqual([]);
    retainUnknownUpdate("a:s1", { sessionUpdate: "k", value: 1 });
    clearRetainedUpdatesForBackend("b");
    expect(getRetainedUpdates("b:s1")).toEqual([]);
    expect(getRetainedUpdates("b:s32")).toEqual([]);
    expect(getRetainedUpdates("a:s1")).toHaveLength(1);
  });
});
