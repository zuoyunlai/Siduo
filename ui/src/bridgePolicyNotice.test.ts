import { describe, expect, it } from "vitest";
import { bridgePolicyNotice } from "./bridgePolicyNotice";

describe("bridgePolicyNotice", () => {
  it("extracts the bridge policy hint without touching other metadata", () => {
    expect(
      bridgePolicyNotice({
        _meta: {
          siduo: {
            threadId: "th-1",
            bridgePolicy: {
              level: "warning",
              reason: "destructive-command",
              matched: "git",
            },
          },
        },
      }),
    ).toEqual({ reason: "destructive-command", matched: "git" });
  });

  it("ignores missing, malformed or empty annotations", () => {
    expect(bridgePolicyNotice(null)).toBeUndefined();
    expect(bridgePolicyNotice({})).toBeUndefined();
    expect(bridgePolicyNotice({ _meta: "x" })).toBeUndefined();
    expect(bridgePolicyNotice({ _meta: { siduo: { bridgePolicy: {} } } })).toBeUndefined();
    expect(
      bridgePolicyNotice({ _meta: { siduo: { bridgePolicy: { reason: 7 } } } }),
    ).toBeUndefined();
  });

  it("truncates an oversized matched token", () => {
    const notice = bridgePolicyNotice({
      _meta: {
        siduo: {
          bridgePolicy: { reason: "destructive-command", matched: "x".repeat(200) },
        },
      },
    });
    expect(notice?.matched).toHaveLength(64);
  });
});
