#!/usr/bin/env node
// Keeps the built-in provider presets, their Rust catalogs, and the UI model
// metadata in sync. Each of these lived in a separate hand-maintained list and
// drifted (context limits disagreed between goose.rs and modelMetadata.ts).
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const read = (relative) => readFileSync(resolve(ROOT, relative), "utf8");

function normalizeModelId(modelId) {
  const lower = modelId.trim().toLowerCase();
  return lower.includes("/") ? lower.slice(lower.lastIndexOf("/") + 1) : lower;
}

export function extractPresets(gooseSource) {
  const presets = [];
  for (const match of gooseSource.matchAll(
    /const (\w+)_PROVIDER_JSON: &str = r#"(.*?)"#;/gs,
  )) {
    presets.push(JSON.parse(match[2]));
  }
  return presets;
}

export function parseRustPresets(source) {
  const block = source.match(/const PRESETS: &\[\(&str, &str, &str\)\] = &\[([\s\S]*?)\];/)?.[1] ?? "";
  return [...block.matchAll(/\("([^"]+)",\s*"([^"]+)",\s*"([^"]+)"\)/g)].map(
    ([, short, file, name]) => ({ short, file, name }),
  );
}

export function parseBuiltinEnvMap(source) {
  const block = source.match(/const BUILTIN_API_KEY_ENVS: &\[\(&str, &str\)\] = &\[([\s\S]*?)\];/)?.[1] ?? "";
  return Object.fromEntries(
    [...block.matchAll(/\("([^"]+)",\s*"([^"]+)"\)/g)].map(([, short, env]) => [short, env]),
  );
}

export function parseSecretsProviders(source) {
  const block = source.match(/pub const PROVIDERS: \[\(&str, &str\); \d+\] = \[([\s\S]*?)\];/)?.[1] ?? "";
  return Object.fromEntries(
    [...block.matchAll(/\("([^"]+)",\s*"([^"]+)"\)/g)].map(([, short, env]) => [short, env]),
  );
}

export function parseGoosePresetFiles(source) {
  const block = source.match(/const PROVIDER_PRESETS: &\[\(&str, &str\)\] = &\[([\s\S]*?)\];/)?.[1] ?? "";
  return [...block.matchAll(/\("([^"]+)",\s*(?:&\w+|\w+)\)/g)].map(([, file]) => file);
}

/** Preset entries that are placeholders the user replaces with their own id. */
const PLACEHOLDER_MODEL_IDS = new Set(["ep-xxxxxxxx"]);

export function parseModelMetadata(source) {
  return [...source.matchAll(
    /\{\s*match:\s*"([^"]+)",\s*contextLimit:\s*([\d_]+),/g,
  )].map(([, match, limit]) => ({
    match,
    contextLimit: Number(limit.replaceAll("_", "")),
  }));
}

export function lookupContextLimit(metadata, modelId) {
  const name = normalizeModelId(modelId);
  let best = null;
  for (const entry of metadata) {
    if (name.startsWith(entry.match) && (!best || entry.match.length > best.match.length)) {
      best = entry;
    }
  }
  return best?.contextLimit ?? null;
}

export function check(sources) {
  const findings = [];
  const presets = extractPresets(sources.goose);
  const byShort = new Map(presets.map((preset) => [preset.name.replace(/^siduo-/, ""), preset]));
  const rustPresets = parseRustPresets(sources.providerModels);
  const envMap = parseBuiltinEnvMap(sources.providerModels);
  const secretMap = parseSecretsProviders(sources.secrets);
  const presetFiles = parseGoosePresetFiles(sources.goose);
  const metadata = parseModelMetadata(sources.modelMetadata);

  if (rustPresets.length === 0) findings.push("provider_models.rs: PRESETS not found");
  for (const entry of rustPresets) {
    const preset = byShort.get(entry.short);
    if (!preset) {
      findings.push(`provider_models.rs PRESETS references unknown preset "${entry.short}"`);
      continue;
    }
    if (preset.name !== entry.name) {
      findings.push(`provider_models.rs PRESETS name for ${entry.short} is ${entry.name}, preset has ${preset.name}`);
    }
    if (!presetFiles.includes(entry.file)) {
      findings.push(`goose.rs PROVIDER_PRESETS has no ${entry.file}`);
    }
    if (envMap[entry.short] !== preset.api_key_env) {
      findings.push(`provider_models.rs BUILTIN_API_KEY_ENVS[${entry.short}] = ${envMap[entry.short] ?? "missing"}, preset has ${preset.api_key_env}`);
    }
    if (secretMap[entry.short] !== preset.api_key_env) {
      findings.push(`secrets.rs PROVIDERS[${entry.short}] = ${secretMap[entry.short] ?? "missing"}, preset has ${preset.api_key_env}`);
    }
  }
  for (const preset of presets) {
    const short = preset.name.replace(/^siduo-/, "");
    if (!rustPresets.some((entry) => entry.short === short)) {
      findings.push(`goose.rs preset ${preset.name} is missing from provider_models.rs PRESETS`);
    }
    for (const model of preset.models ?? []) {
      if (PLACEHOLDER_MODEL_IDS.has(model.name)) continue;
      const meta = lookupContextLimit(metadata, model.name);
      if (meta !== model.context_limit) {
        findings.push(
          `modelMetadata.ts context limit for ${model.name} is ${meta ?? "missing"}, preset ${short} has ${model.context_limit}`,
        );
      }
    }
  }
  return findings;
}

export function loadSources() {
  return {
    goose: read("apps/desktop/src-tauri/src/goose.rs"),
    providerModels: read("apps/desktop/src-tauri/src/provider_models.rs"),
    secrets: read("apps/desktop/src-tauri/src/secrets.rs"),
    modelMetadata: read("ui/src/modelMetadata.ts"),
  };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const findings = check(loadSources());
  if (findings.length > 0) {
    console.error("Provider preset drift:");
    for (const finding of findings) console.error(`  - ${finding}`);
    process.exit(1);
  }
  console.log("provider presets, catalogs and model metadata are consistent");
}
