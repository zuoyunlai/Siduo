#!/usr/bin/env node
// Gate for the hand-mirrored contracts between the React UI and the Tauri host.
//
// Two pairs are easy to drift and are checked here:
// 1. Feature switches: `ui/src/features.ts` (`FEATURE_DEFINITIONS`, id +
//    defaultValue) must match Rust's `DEFAULTS` in `features.rs`, which is the
//    gate used by Tauri commands.
// 2. Thread wire shape: the fields of `SiduoThread` / `ThreadsFile` in
//    `ui/src/threads.ts` must match the serde structs in `thread_store.rs`
//    (camelCase on the wire).
//
// Scope is deliberately narrow: comments, labels and TypeScript-only fields
// stay out, and no code is generated. A field or default added on one side only
// fails the gate until both sides are updated together.
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const defaultPaths = {
  uiFeatures: join(root, "ui", "src", "features.ts"),
  rustFeatures: join(root, "apps", "desktop", "src-tauri", "src", "features.rs"),
  uiThreads: join(root, "ui", "src", "threads.ts"),
  rustThreads: join(root, "apps", "desktop", "src-tauri", "src", "thread_store.rs"),
};

function stripComments(text) {
  // Rust/TS block and line comments in the parsed regions never contain the
  // delimiters we rely on. Stripping them keeps commented-out entries from
  // being counted as live fields or defaults.
  return text
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\/\/[^\n]*/g, "");
}

function bracketBody(text, openIndex, open, close) {
  if (openIndex < 0 || text[openIndex] !== open) return null;
  let depth = 0;
  for (let index = openIndex; index < text.length; index += 1) {
    if (text[index] === open) depth += 1;
    else if (text[index] === close) {
      depth -= 1;
      if (depth === 0) return text.slice(openIndex + 1, index);
    }
  }
  return null;
}

function findBlockAfter(text, anchor, open, close) {
  const at = text.indexOf(anchor);
  if (at < 0) return null;
  const start = text.indexOf(open, at + anchor.length);
  if (start < 0) return null;
  return bracketBody(text, start, open, close);
}

function toCamel(snake) {
  return snake.replace(/_([a-z0-9])/g, (_, ch) => ch.toUpperCase());
}

export function parseUiFeatures(source) {
  const text = stripComments(source);
  const body = findBlockAfter(text, "FEATURE_DEFINITIONS", "[", "]");
  if (!body) throw new Error("ui features: FEATURE_DEFINITIONS block not found");
  const entries = [];
  const pattern = /\bid:\s*["']([^"']+)["'][\s\S]*?\bdefaultValue:\s*(true|false)\b/g;
  for (const match of body.matchAll(pattern)) {
    entries.push({ id: match[1], defaultValue: match[2] === "true" });
  }
  return entries;
}

export function parseRustFeatures(source) {
  const text = stripComments(source);
  const constants = new Map();
  for (const match of text.matchAll(/\bconst\s+([A-Z0-9_]+)\s*:\s*&str\s*=\s*"([^"]+)"\s*;/g)) {
    constants.set(match[1], match[2]);
  }
  const arrayMatch = text.match(/\bconst\s+DEFAULTS\s*:\s*\[\(&str,\s*bool\);\s*(\d+)\]\s*=\s*\[/);
  if (!arrayMatch) throw new Error("rust features: DEFAULTS block not found");
  const open = text.indexOf("[", arrayMatch.index + arrayMatch[0].length - 1);
  const body = bracketBody(text, open, "[", "]");
  if (!body) throw new Error("rust features: DEFAULTS block is not closed");
  const declaredCount = Number(arrayMatch[1]);
  const entries = [];
  for (const match of body.matchAll(/\(\s*([A-Z0-9_]+|"[^"]+")\s*,\s*(true|false)\s*\)/g)) {
    const rawId = match[1];
    const id = rawId.startsWith('"') ? rawId.slice(1, -1) : constants.get(rawId);
    entries.push({ id: id ?? rawId, defaultValue: match[2] === "true" });
  }
  return { entries, declaredCount };
}

function interfaceBody(source, name) {
  const text = stripComments(source);
  const match = text.match(new RegExp(`export\\s+interface\\s+${name}\\b[^{]*\\{`));
  if (!match) throw new Error(`ui threads: interface ${name} not found`);
  const open = match.index + match[0].length - 1;
  const body = bracketBody(text, open, "{", "}");
  if (body == null) throw new Error(`ui threads: interface ${name} is not closed`);
  return body;
}

function topLevelFields(body) {
  const fields = [];
  let depth = 0;
  for (const rawLine of body.split("\n")) {
    const line = rawLine.trim();
    if (depth === 0) {
      const match = line.match(/^(?:readonly\s+)?([A-Za-z_][A-Za-z0-9_]*)\??\s*:/);
      if (match) fields.push(match[1]);
    }
    depth += (line.match(/\{/g) ?? []).length - (line.match(/\}/g) ?? []).length;
  }
  return fields;
}

export function parseUiThreadTypes(source) {
  return {
    SiduoThread: topLevelFields(interfaceBody(source, "SiduoThread")),
    ThreadsFile: topLevelFields(interfaceBody(source, "ThreadsFile")),
  };
}

function rustStructBody(source, name) {
  const text = stripComments(source);
  const match = text.match(new RegExp(`\\bstruct\\s+${name}\\b[^{;]*\\{`));
  if (!match) throw new Error(`rust threads: struct ${name} not found`);
  const open = match.index + match[0].length - 1;
  const body = bracketBody(text, open, "{", "}");
  if (body == null) throw new Error(`rust threads: struct ${name} is not closed`);
  return body;
}

export function parseRustThreadTypes(source) {
  const fieldsOf = (name) =>
    [...rustStructBody(source, name).matchAll(/^\s*pub(?:\([^)]*\))?\s+([a-z0-9_]+)\s*:/gm)].map(
      (match) => toCamel(match[1]),
    );
  return {
    SiduoThread: fieldsOf("SiduoThread"),
    ThreadsFile: fieldsOf("ThreadsFile"),
  };
}

function compareNamedSet(label, uiList, rustList, errors) {
  const ui = new Set(uiList);
  const rust = new Set(rustList);
  if (ui.size !== uiList.length) errors.push(`${label}: duplicate field on UI side`);
  if (rust.size !== rustList.length) errors.push(`${label}: duplicate field on Rust side`);
  for (const field of ui) {
    if (!rust.has(field)) errors.push(`${label}: UI field '${field}' missing on Rust side`);
  }
  for (const field of rust) {
    if (!ui.has(field)) errors.push(`${label}: Rust field '${field}' missing on UI side`);
  }
}

function compareFeatureSets(uiEntries, rustEntries, errors) {
  if (uiEntries.length === 0) errors.push("features: no UI feature definitions parsed");
  if (rustEntries.length === 0) errors.push("features: no Rust defaults parsed");
  const ui = new Map();
  for (const entry of uiEntries) {
    if (ui.has(entry.id)) errors.push(`features: duplicate UI feature id '${entry.id}'`);
    ui.set(entry.id, entry.defaultValue);
  }
  const rust = new Map();
  for (const entry of rustEntries) {
    if (rust.has(entry.id)) errors.push(`features: duplicate Rust feature id '${entry.id}'`);
    rust.set(entry.id, entry.defaultValue);
  }
  for (const [id, defaultValue] of ui) {
    if (!rust.has(id)) {
      errors.push(`features: UI feature '${id}' missing from Rust DEFAULTS`);
    } else if (rust.get(id) !== defaultValue) {
      errors.push(
        `features: '${id}' default differs (UI ${defaultValue}, Rust ${rust.get(id)})`,
      );
    }
  }
  for (const id of rust.keys()) {
    if (!ui.has(id)) errors.push(`features: Rust feature '${id}' missing from UI FEATURE_DEFINITIONS`);
  }
}

export function checkCrossLayerContracts({ uiFeatures, rustFeatures, uiThreads, rustThreads }) {
  const errors = [];
  const uiFeatureEntries = parseUiFeatures(uiFeatures);
  const rustFeatureResult = parseRustFeatures(rustFeatures);
  if (rustFeatureResult.declaredCount !== rustFeatureResult.entries.length) {
    errors.push(
      `features: Rust DEFAULTS declares ${rustFeatureResult.declaredCount} entries but has ${rustFeatureResult.entries.length}`,
    );
  }
  compareFeatureSets(uiFeatureEntries, rustFeatureResult.entries, errors);

  const uiThreadTypes = parseUiThreadTypes(uiThreads);
  const rustThreadTypes = parseRustThreadTypes(rustThreads);
  for (const name of ["SiduoThread", "ThreadsFile"]) {
    compareNamedSet(`threads.${name}`, uiThreadTypes[name], rustThreadTypes[name], errors);
  }
  return {
    errors,
    featureCount: uiFeatureEntries.length,
    threadCounts: {
      SiduoThread: uiThreadTypes.SiduoThread.length,
      ThreadsFile: uiThreadTypes.ThreadsFile.length,
    },
  };
}

function readSources(paths) {
  const read = (key) => readFileSync(paths[key], "utf8");
  return {
    uiFeatures: read("uiFeatures"),
    rustFeatures: read("rustFeatures"),
    uiThreads: read("uiThreads"),
    rustThreads: read("rustThreads"),
  };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const paths = { ...defaultPaths };
  const rootArg = process.argv[2];
  if (rootArg) {
    paths.uiFeatures = join(rootArg, "ui", "src", "features.ts");
    paths.rustFeatures = join(rootArg, "apps", "desktop", "src-tauri", "src", "features.rs");
    paths.uiThreads = join(rootArg, "ui", "src", "threads.ts");
    paths.rustThreads = join(rootArg, "apps", "desktop", "src-tauri", "src", "thread_store.rs");
  }
  let result;
  try {
    result = checkCrossLayerContracts(readSources(paths));
  } catch (error) {
    console.error(`cross-layer-contracts: ${error instanceof Error ? error.message : error}`);
    process.exit(1);
  }
  if (result.errors.length > 0) {
    for (const error of result.errors) console.error(`cross-layer-contracts: ${error}`);
    process.exit(1);
  }
  console.log(
    `cross-layer-contracts ok: ${result.featureCount} feature flags, ` +
      `SiduoThread ${result.threadCounts.SiduoThread} fields, ` +
      `ThreadsFile ${result.threadCounts.ThreadsFile} fields`,
  );
}
