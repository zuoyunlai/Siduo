#!/usr/bin/env node
// Guards the single provider manifest (ui/src/settings/providers.json) that
// drives the Rust presets, the Rust provider catalog and the UI model metadata.
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { PROVIDER_PRESETS, providerJson } from "./skill-trigger-eval.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const read = (relative) => readFileSync(resolve(ROOT, relative), "utf8");

const PROVIDERS_INCLUDE = 'include_str!("../../../../ui/src/settings/providers.json")';
const REQUIRED_FIELDS = [
  "short",
  "id",
  "file",
  "apiKeyEnv",
  "displayName",
  "family",
  "badge",
  "tone",
  "preset",
  "modelCapabilities",
];

export function check(sources) {
  const findings = [];
  let manifest;
  try {
    manifest = JSON.parse(sources.providersJson);
  } catch (error) {
    return [`ui/src/settings/providers.json is not valid JSON: ${error.message}`];
  }
  if (manifest.version !== 1) {
    findings.push(`providers.json version is ${manifest.version}, expected 1`);
  }
  const providers = Array.isArray(manifest.providers) ? manifest.providers : [];
  if (providers.length === 0) {
    findings.push("providers.json lists no providers");
  }
  const seen = { id: new Set(), file: new Set(), env: new Set(), short: new Set() };
  for (const provider of providers) {
    const label = provider.short || provider.id || "(unnamed)";
    for (const field of REQUIRED_FIELDS) {
      if (provider[field] === undefined || provider[field] === "") {
        findings.push(`${label}: missing field "${field}"`);
      }
    }
    for (const [key, set] of [
      ["id", seen.id],
      ["file", seen.file],
      ["apiKeyEnv", seen.env],
      ["short", seen.short],
    ]) {
      if (set.has(provider[key])) findings.push(`${label}: duplicate ${key} ${provider[key]}`);
      set.add(provider[key]);
    }
    const preset = provider.preset ?? {};
    if (preset.name !== provider.id) {
      findings.push(`${label}: preset.name ${preset.name} != id ${provider.id}`);
    }
    if (preset.api_key_env !== provider.apiKeyEnv) {
      findings.push(`${label}: preset.api_key_env ${preset.api_key_env} != apiKeyEnv ${provider.apiKeyEnv}`);
    }
    if (provider.file !== `${provider.short}.json`) {
      findings.push(`${label}: file ${provider.file} should be ${provider.short}.json`);
    }
    if (typeof preset.base_url !== "string" || !preset.base_url.startsWith("https://")) {
      findings.push(`${label}: preset.base_url must be https`);
    }
    const models = Array.isArray(preset.models) ? preset.models : [];
    if (models.length === 0) findings.push(`${label}: preset lists no models`);
    const modelNames = new Set();
    for (const model of models) {
      if (!model.name || typeof model.name !== "string") {
        findings.push(`${label}: model without a name`);
        continue;
      }
      if (modelNames.has(model.name)) findings.push(`${label}: duplicate model ${model.name}`);
      modelNames.add(model.name);
      if (!(typeof model.context_limit === "number" && model.context_limit > 0)) {
        findings.push(`${label}: model ${model.name} has no positive context_limit`);
      }
    }
    const capabilities = provider.modelCapabilities ?? {};
    for (const name of modelNames) {
      if (!capabilities[name]) findings.push(`${label}: model ${name} has no capability profile`);
    }
    for (const name of Object.keys(capabilities)) {
      if (!modelNames.has(name)) findings.push(`${label}: capability profile for unknown model ${name}`);
    }
    for (const key of [
      "timeout_seconds",
      "max_retries",
      "initial_retry_interval_ms",
      "max_retry_interval_ms",
    ]) {
      if (typeof preset[key] !== "number") findings.push(`${label}: preset.${key} is missing`);
    }
  }

  if (!sources.goose.includes(PROVIDERS_INCLUDE)) {
    findings.push("goose.rs does not include providers.json");
  }
  for (const legacy of ["_PROVIDER_JSON", "CAPABILITIES_JSON", "PROVIDER_PRESETS"]) {
    if (sources.goose.includes(legacy)) {
      findings.push(`goose.rs still hand-maintains ${legacy}`);
    }
  }
  if (!sources.providerModels.includes(PROVIDERS_INCLUDE)) {
    findings.push("provider_models.rs does not include providers.json");
  }
  for (const legacy of ["const PRESETS", "BUILTIN_API_KEY_ENVS"]) {
    if (sources.providerModels.includes(legacy)) {
      findings.push(`provider_models.rs still hand-maintains ${legacy}`);
    }
  }
  if (sources.secrets.includes("pub const PROVIDERS")) {
    findings.push("secrets.rs still hand-maintains PROVIDERS");
  }
  if (!sources.secrets.includes("builtin_provider_envs")) {
    findings.push("secrets.rs does not derive provider env vars from provider_models");
  }
  if (!sources.modelMetadata.includes('from "./settings/providers.json"')) {
    findings.push("modelMetadata.ts does not import providers.json");
  }
  findings.push(...evalPresetFindings(providers, sources));
  return findings;
}

// The eval scripts used to keep a second copy of every provider. They now read
// the manifest; compare what they expose at runtime with what the manifest
// says, so a hand-written copy fails instead of silently drifting.
function evalPresetFindings(providers, sources) {
  const findings = [];
  const presets = sources.evalPresets ?? {};
  for (const provider of providers) {
    const label = provider.short || provider.id;
    const preset = presets[provider.id];
    if (!preset) {
      findings.push(`skill-trigger-eval.mjs has no preset for ${provider.id}`);
      continue;
    }
    for (const [field, expected] of [
      ["file", provider.file],
      ["env", provider.apiKeyEnv],
      ["baseUrl", provider.preset?.base_url],
      ["displayName", provider.preset?.display_name],
    ]) {
      if (preset[field] !== expected) {
        findings.push(
          `skill-trigger-eval.mjs ${label}: ${field} ${preset[field]} != manifest ${expected}`,
        );
      }
    }
    const expectedModels = (provider.preset?.models ?? []).map(
      (model) => `${model.name}:${model.context_limit}`,
    );
    let actualModels = [];
    try {
      actualModels = sources.evalProviderJson(provider.id).models.map(
        (model) => `${model.name}:${model.context_limit}`,
      );
    } catch (error) {
      findings.push(`skill-trigger-eval.mjs ${label}: ${error.message}`);
      continue;
    }
    if (expectedModels.join(",") !== actualModels.join(",")) {
      findings.push(
        `skill-trigger-eval.mjs ${label}: models ${actualModels.join(",")} != manifest ${expectedModels.join(",")}`,
      );
    }
  }
  if (!sources.evalScript.includes("ui/src/settings/providers.json")) {
    findings.push("skill-trigger-eval.mjs does not read providers.json");
  }
  if (!sources.matrixScript.includes("providers.json")) {
    findings.push("run-provider-matrix.ps1 does not read providers.json");
  }
  return findings;
}

export function loadSources() {
  return {
    providersJson: read("ui/src/settings/providers.json"),
    goose: read("apps/desktop/src-tauri/src/goose.rs"),
    providerModels: read("apps/desktop/src-tauri/src/provider_models.rs"),
    secrets: read("apps/desktop/src-tauri/src/secrets.rs"),
    modelMetadata: read("ui/src/modelMetadata.ts"),
    evalScript: read("scripts/skill-trigger-eval.mjs"),
    matrixScript: read("scripts/run-provider-matrix.ps1"),
    evalPresets: PROVIDER_PRESETS,
    evalProviderJson: providerJson,
  };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const findings = check(loadSources());
  if (findings.length > 0) {
    console.error("Provider manifest drift:");
    for (const finding of findings) console.error(`  - ${finding}`);
    process.exit(1);
  }
  console.log("providers.json drives Rust presets, catalogs and UI model metadata");
}
