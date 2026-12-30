import test from "node:test";
import assert from "node:assert/strict";
import { check, loadSources } from "./check-provider-presets.mjs";

test("current provider presets, catalogs and metadata are consistent", () => {
  assert.deepEqual(check(loadSources()), []);
});

test("detects model metadata context-limit drift", () => {
  const sources = loadSources();
  const drifted = {
    ...sources,
    modelMetadata: sources.modelMetadata.replace(
      /match: "qwen-max", contextLimit: [\d_]+/,
      'match: "qwen-max", contextLimit: 99_999',
    ),
  };
  assert.ok(
    check(drifted).some((finding) => finding.includes("qwen-max")),
    "expected qwen-max drift to be reported",
  );
});

test("detects a secret catalog that disagrees with the presets", () => {
  const sources = loadSources();
  const drifted = {
    ...sources,
    secrets: sources.secrets.replace('"DEEPSEEK_API_KEY"', '"WRONG_API_KEY"'),
  };
  assert.ok(
    check(drifted).some((finding) => finding.includes("secrets.rs")),
    "expected secrets.rs drift to be reported",
  );
});
