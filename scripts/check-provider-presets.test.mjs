import test from "node:test";
import assert from "node:assert/strict";
import { check, loadSources } from "./check-provider-presets.mjs";

test("providers.json drives Rust presets, catalogs and UI model metadata", () => {
  assert.deepEqual(check(loadSources()), []);
});

test("detects a preset that disagrees with the manifest", () => {
  const sources = loadSources();
  const manifest = JSON.parse(sources.providersJson);
  manifest.providers[0].preset.api_key_env = "WRONG_API_KEY";
  const drifted = { ...sources, providersJson: JSON.stringify(manifest) };
  assert.ok(
    check(drifted).some((finding) => finding.includes("WRONG_API_KEY")),
    "expected api_key_env drift to be reported",
  );
});

test("detects a Rust module that stops reading the manifest", () => {
  const sources = loadSources();
  const drifted = {
    ...sources,
    goose: sources.goose.replace('include_str!("../../../../ui/src/settings/providers.json")', '""'),
  };
  assert.ok(
    check(drifted).some((finding) => finding.includes("goose.rs")),
    "expected missing goose include to be reported",
  );
});

test("detects a model without a capability profile", () => {
  const sources = loadSources();
  const manifest = JSON.parse(sources.providersJson);
  const provider = manifest.providers[0];
  const modelName = provider.preset.models[0].name;
  delete provider.modelCapabilities[modelName];
  const drifted = { ...sources, providersJson: JSON.stringify(manifest) };
  assert.ok(
    check(drifted).some((finding) => finding.includes(modelName)),
    "expected missing capability profile to be reported",
  );
});

test("detects a provider copy kept inside the eval script", () => {
  const sources = loadSources();
  const drifted = {
    ...sources,
    evalPresets: {
      ...sources.evalPresets,
      "siduo-qwen": {
        ...sources.evalPresets["siduo-qwen"],
        baseUrl: "https://example.com/v1/chat/completions",
      },
    },
  };
  assert.ok(
    check(drifted).some(
      (finding) =>
        finding.includes("skill-trigger-eval.mjs") &&
        finding.includes("baseUrl"),
    ),
    "expected eval script base URL drift to be reported",
  );
});

test("detects eval presets whose models drift from the manifest", () => {
  const sources = loadSources();
  const drifted = {
    ...sources,
    evalProviderJson: () => ({
      models: [{ name: "hand-written-model", context_limit: 1 }],
    }),
  };
  assert.ok(
    check(drifted).some(
      (finding) =>
        finding.includes("skill-trigger-eval.mjs") &&
        finding.includes("hand-written-model"),
    ),
    "expected eval preset model drift to be reported",
  );
});

test("detects an eval matrix script that stops reading the manifest", () => {
  const drifted = { ...loadSources(), matrixScript: "param()" };
  assert.ok(
    check(drifted).some((finding) =>
      finding.includes("run-provider-matrix.ps1"),
    ),
    "expected matrix script without the manifest to be reported",
  );
});
