#!/usr/bin/env node
// Fails when machine-readable truth and the docs that summarize it drift apart:
//   (a) ADR 0009 patch statistics match scripts/patch-weight-baseline.json
//   (b) patches/goose/README.md patch table covers every patches/goose/*.patch
//   (c) docs/specs/README.md index covers every docs/specs/<id>/ directory
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ADR_FILE = "docs/adr/0009-backend-contract-layers.md";
const BASELINE_FILE = "scripts/patch-weight-baseline.json";
const PATCH_DIR = "patches/goose";
const PATCH_README = "patches/goose/README.md";
const SPECS_DIR = "docs/specs";
const SPECS_README = "docs/specs/README.md";

// Baselines fields that ADR 0009 must quote with the current value.
const ADR_NUMBER_FIELDS = [
  "patches",
  "added",
  "removed",
  "internalUnion",
  "privateInProcessPatches",
  "privateInProcessAdded",
  "privateInProcessRemoved",
  "privateInProcessProductionAdded",
  "privateInProcessTestAdded",
];

function readText(root, rel) {
  const full = join(root, rel);
  if (!existsSync(full)) return null;
  return readFileSync(full, "utf8");
}

// Strip thousands separators between digits so 15,593 and 15593 compare equal.
function normalizeNumbers(text) {
  return text.replace(/(?<=\d),(?=\d)/g, "");
}

function containsNumber(text, value) {
  const normalized = normalizeNumbers(text);
  const pattern = new RegExp(`(?<![\\d.])${String(value)}(?![\\d.])`);
  return pattern.test(normalized);
}

function markdownSection(text, title) {
  const lines = text.split(/\r?\n/);
  let start = -1;
  let level = 0;
  for (let index = 0; index < lines.length; index += 1) {
    const match = lines[index].match(/^(#{1,6})\s+(.+?)\s*$/);
    if (!match) continue;
    if (start === -1) {
      if (match[2].trim() === title) {
        start = index;
        level = match[1].length;
      }
      continue;
    }
    if (match[1].length <= level) {
      return lines.slice(start, index).join("\n");
    }
  }
  return start === -1 ? null : lines.slice(start).join("\n");
}

function checkAdrNumbers(root, findings) {
  const baselineText = readText(root, BASELINE_FILE);
  const adr = readText(root, ADR_FILE);
  if (baselineText === null) {
    findings.push(`${BASELINE_FILE}: file not found`);
    return;
  }
  if (adr === null) {
    findings.push(`${ADR_FILE}: file not found`);
    return;
  }
  let baseline;
  try {
    baseline = JSON.parse(baselineText);
  } catch (error) {
    findings.push(`${BASELINE_FILE}: invalid JSON (${error.message})`);
    return;
  }
  for (const field of ADR_NUMBER_FIELDS) {
    const value = baseline[field];
    if (typeof value !== "number" || !Number.isFinite(value)) {
      findings.push(
        `${BASELINE_FILE}: missing numeric field "${field}" (needed to verify ADR 0009)`,
      );
      continue;
    }
    if (!containsNumber(adr, value)) {
      findings.push(
        `${ADR_FILE}: missing current patch statistic ${field}=${value} from ${BASELINE_FILE}`,
      );
    }
  }
  if (typeof baseline.patches === "number") {
    const ratio = new RegExp(`(?<!\\d)${baseline.patches}\\s*/\\s*${baseline.patches}(?!\\d)`);
    if (!ratio.test(normalizeNumbers(adr))) {
      findings.push(
        `${ADR_FILE}: missing current coverage ratio ${baseline.patches}/${baseline.patches} (patch attribution coverage in ${BASELINE_FILE})`,
      );
    }
  }
}

function checkPatchReadme(root, findings) {
  const patchDir = join(root, PATCH_DIR);
  if (!existsSync(patchDir)) {
    findings.push(`${PATCH_DIR}: directory not found`);
    return;
  }
  const patchFiles = readdirSync(patchDir)
    .filter((name) => name.endsWith(".patch"))
    .sort();
  const expected = new Map();
  for (const file of patchFiles) {
    const id = file.slice(0, 4);
    if (!/^\d{4}$/.test(id)) {
      findings.push(`${PATCH_DIR}/${file}: filename does not start with 4 digits`);
      continue;
    }
    if (!expected.has(id)) expected.set(id, []);
    expected.get(id).push(file);
  }
  for (const [id, files] of expected) {
    if (files.length > 1) {
      findings.push(
        `${PATCH_DIR}: duplicate patch number ${id} across ${files.join(", ")}`,
      );
    }
  }

  const readme = readText(root, PATCH_README);
  if (readme === null) {
    findings.push(`${PATCH_README}: file not found`);
    return;
  }
  const section = markdownSection(readme, "补丁一览");
  if (section === null) {
    findings.push(`${PATCH_README}: missing "## 补丁一览" table section`);
    return;
  }
  const listed = [];
  for (const line of section.split(/\r?\n/)) {
    const match = line.match(/^\|\s*(\d{4})\s*\|/);
    if (match) listed.push(match[1]);
  }
  const counts = new Map();
  for (const id of listed) counts.set(id, (counts.get(id) ?? 0) + 1);
  for (const [id, count] of counts) {
    if (count > 1) {
      findings.push(`${PATCH_README}: patch table lists ${id} ${count} times`);
    }
  }
  for (const id of expected.keys()) {
    if (!counts.has(id)) {
      findings.push(
        `${PATCH_README}: patch table is missing ${id} (${expected.get(id).join(", ")})`,
      );
    }
  }
  for (const id of counts.keys()) {
    if (!expected.has(id)) {
      findings.push(
        `${PATCH_README}: patch table lists unknown patch ${id} (no ${PATCH_DIR}/${id}-*.patch)`,
      );
    }
  }
}

function parseSpecIndex(text) {
  const rows = [];
  for (const line of text.split(/\r?\n/)) {
    const match = line.match(
      /^\|\s*`([A-Za-z0-9][A-Za-z0-9_-]*)\/`\s*\|\s*([^|]*?)\s*\|\s*(.*?)\s*\|\s*$/,
    );
    if (!match) continue;
    rows.push({
      id: match[1],
      status: match[2].replace(/`/g, "").trim(),
      description: match[3].trim(),
    });
  }
  return rows;
}

function checkSpecsIndex(root, findings) {
  const specsDir = join(root, SPECS_DIR);
  if (!existsSync(specsDir)) {
    findings.push(`${SPECS_DIR}: directory not found`);
    return;
  }
  const expected = readdirSync(specsDir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && !entry.name.startsWith("_"))
    .map((entry) => entry.name)
    .sort();

  const readme = readText(root, SPECS_README);
  if (readme === null) {
    findings.push(`${SPECS_README}: file not found`);
    return;
  }
  const rows = parseSpecIndex(readme);
  const counts = new Map();
  for (const row of rows) counts.set(row.id, (counts.get(row.id) ?? 0) + 1);
  for (const [id, count] of counts) {
    if (count > 1) {
      findings.push(`${SPECS_README}: spec index lists ${id}/ ${count} times`);
    }
  }
  for (const id of expected) {
    if (!counts.has(id)) {
      findings.push(`${SPECS_README}: spec index is missing ${id}/`);
    }
  }
  for (const row of rows) {
    if (!expected.includes(row.id)) {
      findings.push(`${SPECS_README}: spec index lists non-existent directory ${row.id}/`);
      continue;
    }
    if (!row.status) {
      findings.push(`${SPECS_README}: spec index row ${row.id}/ has no status`);
      continue;
    }
    const product = readText(root, `${SPECS_DIR}/${row.id}/PRODUCT.md`);
    if (product === null) continue;
    const statusMatch = product.match(/^-\s*状态[：:]\s*(\S+)/m);
    if (!statusMatch) continue;
    const actual = statusMatch[1].replace(/`/g, "");
    if (actual !== row.status) {
      findings.push(
        `${SPECS_README}: spec index status for ${row.id}/ is "${row.status}" but ${SPECS_DIR}/${row.id}/PRODUCT.md says "${actual}"`,
      );
    }
  }
}

export function checkDocFacts(root = process.cwd()) {
  const findings = [];
  checkAdrNumbers(root, findings);
  checkPatchReadme(root, findings);
  checkSpecsIndex(root, findings);
  return findings;
}

const invokedDirectly =
  process.argv[1] &&
  pathToFileURL(resolve(process.argv[1])).href.toLowerCase() ===
    pathToFileURL(fileURLToPath(import.meta.url)).href.toLowerCase();

if (invokedDirectly) {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const findings = checkDocFacts(root);
  if (findings.length > 0) {
    for (const finding of findings) {
      console.error(`error: ${finding}`);
    }
    process.exit(1);
  }
  console.log("doc facts ok");
}
