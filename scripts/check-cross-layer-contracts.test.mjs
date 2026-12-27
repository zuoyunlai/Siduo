import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  checkCrossLayerContracts,
  parseRustFeatures,
  parseUiFeatures,
  parseUiThreadTypes,
} from "./check-cross-layer-contracts.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const actual = {
  uiFeatures: readFileSync(join(root, "ui", "src", "features.ts"), "utf8"),
  rustFeatures: readFileSync(
    join(root, "apps", "desktop", "src-tauri", "src", "features.rs"),
    "utf8",
  ),
  uiThreads: readFileSync(join(root, "ui", "src", "threads.ts"), "utf8"),
  rustThreads: readFileSync(
    join(root, "apps", "desktop", "src-tauri", "src", "thread_store.rs"),
    "utf8",
  ),
};

const uiFeatures = [
  "export const FEATURE_DEFINITIONS = [",
  '  { id: "Alpha", label: "a", description: "one", defaultValue: true, group: "recommended" },',
  '  { id: "Beta", label: "b", description: "two", defaultValue: false, group: "advanced" },',
  "] as const;",
].join("\n");

const rustFeatures = [
  'pub const ALPHA: &str = "Alpha";',
  'pub const BETA: &str = "Beta";',
  "pub const DEFAULTS: [(&str, bool); 2] = [",
  "    (ALPHA, true),",
  "    (BETA, false),",
  "];",
].join("\n");

const uiThreads = [
  "export interface ZoderThread {",
  "  threadId: string;",
  "  acpSessionId?: string;",
  "  config?: { nestedField: string };",
  "}",
  "export interface ThreadsFile {",
  "  version: number;",
  "  threads: ZoderThread[];",
  "}",
].join("\n");

const rustThreads = [
  "#[derive(Serialize)]",
  '#[serde(rename_all = "camelCase")]',
  "pub struct ZoderThread {",
  "    pub thread_id: String,",
  "    pub acp_session_id: Option<String>,",
  "    pub config: Option<Value>,",
  "}",
  "pub struct ThreadsFile {",
  "    pub version: u32,",
  "    pub threads: Vec<ZoderThread>,",
  "}",
].join("\n");

function fixture(overrides = {}) {
  return { uiFeatures, rustFeatures, uiThreads, rustThreads, ...overrides };
}

test("current repository sources match (features and thread wire types)", () => {
  const result = checkCrossLayerContracts(actual);
  assert.deepEqual(result.errors, []);
  assert.equal(result.featureCount, 16);
  assert.equal(result.threadCounts.ZoderThread, 14);
  assert.equal(result.threadCounts.ThreadsFile, 2);
});

test("minimal fixture is accepted", () => {
  const result = checkCrossLayerContracts(fixture());
  assert.deepEqual(result.errors, []);
  assert.equal(result.featureCount, 2);
});

test("a UI default that differs from Rust fails", () => {
  const drifted = uiFeatures.replace(
    'id: "Alpha", label: "a", description: "one", defaultValue: true',
    'id: "Alpha", label: "a", description: "one", defaultValue: false',
  );
  assert.notEqual(drifted, uiFeatures, "fixture replacement must match");
  const result = checkCrossLayerContracts(fixture({ uiFeatures: drifted }));
  assert.ok(
    result.errors.some((error) => error.includes("'Alpha' default differs")),
    `expected a default mismatch, got: ${result.errors.join("; ")}`,
  );
});

test("a feature present on only one side fails both directions", () => {
  const extraUi = uiFeatures.replace(
    "] as const;",
    '  { id: "Gamma", label: "g", description: "three", defaultValue: true, group: "experimental" },\n] as const;',
  );
  const missingUi = uiFeatures.replace(/^.*id: "Beta".*\n/m, "");
  const extraError = checkCrossLayerContracts(fixture({ uiFeatures: extraUi })).errors;
  assert.ok(extraError.some((error) => error.includes("UI feature 'Gamma' missing from Rust DEFAULTS")));
  const missingError = checkCrossLayerContracts(fixture({ uiFeatures: missingUi })).errors;
  assert.ok(
    missingError.some((error) => error.includes("Rust feature 'Beta' missing from UI FEATURE_DEFINITIONS")),
  );
});

test("the Rust DEFAULTS declared length is checked", () => {
  const wrongLength = rustFeatures.replace("[(&str, bool); 2]", "[(&str, bool); 3]");
  const result = checkCrossLayerContracts(fixture({ rustFeatures: wrongLength }));
  assert.ok(result.errors.some((error) => error.includes("declares 3 entries but has 2")));
});

test("a thread field missing on the UI side is reported", () => {
  const result = checkCrossLayerContracts(
    fixture({ rustThreads: rustThreads.replace("    pub acp_session_id: Option<String>,\n", "    pub acp_session_id: Option<String>,\n    pub extra_field: bool,\n") }),
  );
  assert.ok(result.errors.some((error) => error.includes("Rust field 'extraField' missing on UI side")));
});

test("a thread field missing on the Rust side is reported", () => {
  const result = checkCrossLayerContracts(
    fixture({
      rustThreads: rustThreads.replace("    pub acp_session_id: Option<String>,\n", ""),
    }),
  );
  assert.ok(result.errors.some((error) => error.includes("UI field 'acpSessionId' missing on Rust side")));
});

test("UI interface parsing ignores nested object fields and comments", () => {
  const parsed = parseUiThreadTypes(uiThreads);
  assert.deepEqual(parsed.ZoderThread, ["threadId", "acpSessionId", "config"]);
  const withComment = uiFeatures.replace(
    '  { id: "Beta"',
    '  // { id: "Ghost", label: "g", defaultValue: true },\n  { id: "Beta"',
  );
  assert.deepEqual(
    parseUiFeatures(withComment).map((entry) => entry.id),
    ["Alpha", "Beta"],
  );
});

test("Rust feature parsing resolves const ids and ignores commented defaults", () => {
  const withComment = rustFeatures.replace(
    "    (BETA, false),",
    '    // (BETA, true),\n    (BETA, false),',
  );
  const parsed = parseRustFeatures(withComment);
  assert.equal(parsed.declaredCount, 2);
  assert.deepEqual(parsed.entries, [
    { id: "Alpha", defaultValue: true },
    { id: "Beta", defaultValue: false },
  ]);
});
