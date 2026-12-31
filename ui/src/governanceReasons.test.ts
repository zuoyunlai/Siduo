import { describe, expect, it } from "vitest";
import {
  GOVERNANCE_REASON_TEXT,
  governanceReasonText,
  hasEnglishTranslation,
  setLanguage,
  translate,
} from "./i18n";
import builtinRules from "../../apps/desktop/src-tauri/src/governance/builtin_rules.json";

/** Reason keys the built-in rule set can emit. */
const BUILTIN_REASON_KEYS = (builtinRules as { rules: { reasonKey: string }[] })
  .rules.map((rule) => rule.reasonKey);

/**
 * The Rust evaluator names reasons; the UI owns the copy. These keys are the
 * contract between them (see `governance/builtin_rules.json` and the fail-closed
 * paths in `governance/policy.rs`).
 */
const REASONS_FROM_RUST = [
  ...new Set([
    ...BUILTIN_REASON_KEYS,
    "governance.reason.policy-load-error",
    "governance.reason.governance-timeout",
    "governance.reason.complex-command",
    "governance.reason.user-rule",
    "governance.reason.allowed",
    "governance.reason.hook-ticket-invalid",
  ]),
];

describe("governanceReasons", () => {
  it("covers every reason key the host evaluator can emit", () => {
    for (const key of REASONS_FROM_RUST) {
      expect(governanceReasonText(key), key).toBeTruthy();
    }
  });

  it("has an English translation for every reason sentence", () => {
    for (const [key, text] of Object.entries(GOVERNANCE_REASON_TEXT)) {
      expect(hasEnglishTranslation(text), key).toBe(true);
    }
  });

  it("renders the run-time reason in both languages", () => {
    setLanguage("zh");
    expect(
      translate(
        governanceReasonText("governance.reason.rm-recursive") ?? "",
        { matched: "rm" },
      ),
    ).toContain("rm");
    setLanguage("en");
    expect(
      translate(
        governanceReasonText("governance.reason.rm-recursive") ?? "",
        { matched: "rm" },
      ),
    ).toContain("blocked it by policy");
  });

  it("returns undefined for unknown or missing keys", () => {
    expect(governanceReasonText(undefined)).toBeUndefined();
    expect(governanceReasonText("governance.reason.unknown")).toBeUndefined();
  });
});
