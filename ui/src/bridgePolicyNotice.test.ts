import { describe, expect, it } from "vitest";
import { bridgePolicyNotice } from "./bridgePolicyNotice";

describe("bridgePolicyNotice", () => {
  it("prefers the 1.1.0 governance key", () => {
    expect(
      bridgePolicyNotice({
        _meta: {
          siduo: {
            governance: {
              decision: "prompt",
              ruleId: "builtin.git-reset-hard",
              reasonKey: "governance.reason.git-discard",
              matched: "git",
            },
            bridgePolicy: {
              level: "warning",
              reason: "destructive-command",
              matched: "git",
            },
          },
        },
      }),
    ).toEqual({
      reasonKey: "governance.reason.git-discard",
      decision: "prompt",
      matched: "git",
    });
  });

  it("ignores an allow decision instead of warning about it", () => {
    expect(
      bridgePolicyNotice({
        _meta: {
          siduo: {
            governance: {
              decision: "allow",
              ruleId: "builtin.allow",
              reasonKey: "governance.reason.allowed",
            },
          },
        },
      }),
    ).toBeUndefined();
  });

  it("falls back to the legacy bridgePolicy shape for older bridges", () => {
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
