import { afterEach, describe, expect, it } from "vitest";
import {
  governanceBlockedNotice,
  governanceBlockedTargetsSession,
} from "./governanceBlocked";
import { setLanguage } from "./i18n";

afterEach(() => setLanguage("zh"));

describe("governanceBlockedNotice", () => {
  it("renders the rule id and the rule's own pattern from the reasonKey", () => {
    const notice = governanceBlockedNotice({
      sessionId: "s1",
      ruleId: "builtin.rm-recursive",
      reasonKey: "governance.reason.rm-recursive",
      matched: "rm -rf",
      intentHash: "abc",
    });
    expect(notice).toContain("builtin.rm-recursive");
    expect(notice).toContain("rm -rf");
    expect(notice).toContain("递归强制删除");
  });

  it("falls back to the generic sentence for an unknown reasonKey", () => {
    const notice = governanceBlockedNotice({
      ruleId: "builtin.unknown",
      reasonKey: "governance.reason.from-a-newer-build",
    });
    expect(notice).toContain("builtin.unknown");
    expect(notice).toContain("命中了保护规则");
  });

  it("still renders without a rule id and ignores malformed payloads", () => {
    expect(governanceBlockedNotice(null)).toContain("命中了保护规则");
    expect(governanceBlockedNotice({})).toContain("命中了保护规则");
    expect(governanceBlockedNotice("not-an-object")).toContain("命中了保护规则");
  });

  it("follows the UI language", () => {
    setLanguage("en");
    const notice = governanceBlockedNotice({
      ruleId: "builtin.rm-recursive",
      reasonKey: "governance.reason.rm-recursive",
      matched: "rm -rf",
    });
    expect(notice).toContain("Blocked one tool call");
    expect(notice).not.toContain("阻止");
  });
});

describe("governanceBlockedTargetsSession", () => {
  it("only shows the refusal of the session on screen", () => {
    expect(governanceBlockedTargetsSession({ sessionId: "s1" }, "s1")).toBe(true);
    expect(governanceBlockedTargetsSession({ sessionId: "s2" }, "s1")).toBe(
      false,
    );
  });

  it("still shows a refusal that names no session", () => {
    expect(
      governanceBlockedTargetsSession({ ruleId: "governance.hook-ticket-invalid" }, "s1"),
    ).toBe(true);
    expect(governanceBlockedTargetsSession(null, "s1")).toBe(true);
    expect(governanceBlockedTargetsSession({ sessionId: "s1" }, null)).toBe(true);
  });
});
