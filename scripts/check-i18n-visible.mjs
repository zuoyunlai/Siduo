#!/usr/bin/env node
// FR-017: catches user-visible Chinese literals that bypass t()/translate().
//
// Scope (see docs/specs/backend-contract/PRODUCT.md FR-017 / TECH.md batch 10):
//   - ui/src/**/*.tsx (non-test): JSX text nodes and visible attributes are
//     hard errors. There is no baseline for .tsx.
//   - ui/src/**/*.ts (non-test, excluding i18n.ts): user-visible sink fields
//     (see SINK_FIELDS) and `new Error("...")` literals. Existing hits live in
//     scripts/i18n-visible-baseline.json as a multiset of fingerprints and may
//     only shrink; any new occurrence (or count increase) fails.
//
// The scanner is deliberately lexical (no new dependency): comments are
// stripped, strings/templates are handled so `t("...")` / `translate("...")`
// are never reported, and template expressions are normalized to `${}` so a
// line's fingerprint stays stable when variable names change.
import {
  existsSync,
  readdirSync,
  readFileSync,
  mkdirSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export const SCAN_ROOT = "ui/src";
export const BASELINE_FILE = "scripts/i18n-visible-baseline.json";
export const BASELINE_VERSION = 1;

const CJK = /[\u4e00-\u9fff]/;

const VISIBLE_ATTRIBUTES = [
  "title",
  "aria-label",
  "placeholder",
  "label",
  "alt",
  "description",
  "confirmLabel",
  "cancelLabel",
  "ariaLabel",
  "tooltip",
];

const SINK_FIELDS = [
  "error",
  "notice",
  "suggestion",
  "message",
  "description",
  "title",
  "label",
  "summary",
  "detail",
  "text",
  "confirmLabel",
  "cancelLabel",
];

// Documented exemption (CLAUDE.md "i18n 的两类豁免" ①): the language switch
// entry itself must show the target language, so the button label stays "中文"
// even in the English UI. Keep this list exact and tiny; everything else in
// .tsx is a hard error.
export const JSX_EXEMPTIONS = [
  {
    file: "ui/src/components/settings/GeneralSettings.tsx",
    type: "jsx-text",
    text: "中文",
    reason:
      "Language switch entry must display the target language (CLAUDE.md i18n exemption 1)",
  },
];

function isTestFile(name) {
  return name.includes(".test.") || name.endsWith(".d.ts");
}

function isIgnoredDir(name) {
  return name === "node_modules" || name === "dist";
}

function normalizePath(file) {
  return file.split(sep).join("/");
}

/**
 * Replace comments with spaces, preserving newlines and string contents.
 * Unmatched quotes (apostrophes in JSX text) are left alone so text after them
 * is still scanned.
 */
function stripComments(code) {
  let out = "";
  let i = 0;
  const n = code.length;
  const mask = (ch) => (ch === "\n" ? "\n" : " ");

  while (i < n) {
    const c = code[i];
    const d = code[i + 1];
    if (c === "/" && d === "/") {
      while (i < n && code[i] !== "\n") {
        out += " ";
        i += 1;
      }
      continue;
    }
    if (c === "/" && d === "*") {
      out += "  ";
      i += 2;
      while (i < n && !(code[i] === "*" && code[i + 1] === "/")) {
        out += mask(code[i]);
        i += 1;
      }
      if (i < n) {
        out += "  ";
        i += 2;
      }
      continue;
    }
    if (c === '"' || c === "'") {
      // Only treat this as a string literal if it closes on the same line.
      let j = i + 1;
      let closed = false;
      while (j < n && code[j] !== "\n") {
        if (code[j] === "\\") {
          j += 2;
          continue;
        }
        if (code[j] === c) {
          closed = true;
          break;
        }
        j += 1;
      }
      if (!closed) {
        out += c;
        i += 1;
        continue;
      }
      out += c;
      i += 1;
      while (i < n) {
        if (code[i] === "\\") {
          out += code[i];
          out += code[i + 1] === "\n" ? "\n" : " ";
          i += 2;
          continue;
        }
        out += code[i];
        if (code[i] === c) {
          i += 1;
          break;
        }
        i += 1;
      }
      continue;
    }
    if (c === "`") {
      out += c;
      i += 1;
      while (i < n) {
        if (code[i] === "\\") {
          out += code[i];
          out += code[i + 1] === "\n" ? "\n" : " ";
          i += 2;
          continue;
        }
        out += code[i];
        if (code[i] === "`") {
          i += 1;
          break;
        }
        i += 1;
      }
      continue;
    }
    out += c;
    i += 1;
  }
  return out;
}

/** Mask comments and all string/template literals; only JSX text remains. */
function maskStringsAndComments(code) {
  let out = "";
  let i = 0;
  const n = code.length;

  while (i < n) {
    const c = code[i];
    const d = code[i + 1];
    if (c === "/" && d === "/") {
      while (i < n && code[i] !== "\n") {
        out += " ";
        i += 1;
      }
      continue;
    }
    if (c === "/" && d === "*") {
      out += "  ";
      i += 2;
      while (i < n && !(code[i] === "*" && code[i + 1] === "/")) {
        out += code[i] === "\n" ? "\n" : " ";
        i += 1;
      }
      if (i < n) {
        out += "  ";
        i += 2;
      }
      continue;
    }
    if (c === '"' || c === "'") {
      let j = i + 1;
      let closed = false;
      while (j < n && code[j] !== "\n") {
        if (code[j] === "\\") {
          j += 2;
          continue;
        }
        if (code[j] === c) {
          closed = true;
          break;
        }
        j += 1;
      }
      if (!closed) {
        out += c;
        i += 1;
        continue;
      }
      out += " ";
      i += 1;
      while (i < n) {
        if (code[i] === "\\") {
          out += code[i + 1] === "\n" ? "\n " : "  ";
          i += 2;
          continue;
        }
        if (code[i] === c) {
          out += " ";
          i += 1;
          break;
        }
        out += code[i] === "\n" ? "\n" : " ";
        i += 1;
      }
      continue;
    }
    if (c === "`") {
      out += " ";
      i += 1;
      while (i < n) {
        if (code[i] === "\\") {
          out += code[i + 1] === "\n" ? "\n " : "  ";
          i += 2;
          continue;
        }
        if (code[i] === "`") {
          out += " ";
          i += 1;
          break;
        }
        out += code[i] === "\n" ? "\n" : " ";
        i += 1;
      }
      continue;
    }
    out += c;
    i += 1;
  }
  return out;
}

// Matches t("...") / translate("...") (single/double/template literal argument).
const TRANSLATION_CALL =
  /\b(?:t|translate)\(\s*(?:"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`(?:[^`\\]|\\.)*`)\s*\)/g;

/** Remove t()/translate() wrapped literals so only untranslated text remains. */
function removeTranslatedCalls(text) {
  return text.replace(TRANSLATION_CALL, "");
}

/** Normalize `${...}` template expressions to `${}` (balanced brace scan). */
function normalizeTemplateExpressions(text) {
  let out = "";
  let i = 0;
  while (i < text.length) {
    if (text[i] === "$" && text[i + 1] === "{") {
      let depth = 1;
      let j = i + 2;
      let quote = null;
      while (j < text.length && depth > 0) {
        const ch = text[j];
        if (quote) {
          if (ch === "\\") {
            j += 2;
            continue;
          }
          if (ch === quote) quote = null;
          j += 1;
          continue;
        }
        if (ch === '"' || ch === "'" || ch === "`") {
          quote = ch;
          j += 1;
          continue;
        }
        if (ch === "{") depth += 1;
        else if (ch === "}") depth -= 1;
        j += 1;
      }
      out += "${}";
      i = j;
      continue;
    }
    out += text[i];
    i += 1;
  }
  return out;
}

/** Fingerprint text normalization: strip t() wrappers, `${...}` -> `${}`, collapse whitespace. */
export function normalizeText(text) {
  const stripped = removeTranslatedCalls(text);
  const templated = normalizeTemplateExpressions(stripped);
  return templated.trim().replace(/\s+/g, " ");
}

export function hasUnwrappedCjk(text) {
  return CJK.test(removeTranslatedCalls(text));
}

function lineAt(text, index) {
  let line = 1;
  for (let i = 0; i < index; i += 1) {
    if (text[i] === "\n") line += 1;
  }
  return line;
}

export function fingerprintOf(file, type, text) {
  return `${normalizePath(file)}|${type}|${normalizeText(text)}`;
}

function makeHit(file, line, type, rawText) {
  const text = rawText.trim();
  return {
    file: normalizePath(file),
    line,
    type,
    text,
    normalized: normalizeText(rawText),
    fingerprint: fingerprintOf(file, type, rawText),
  };
}

function isExemptJsxText(file, text) {
  const normalizedFile = normalizePath(file);
  const normalizedText = normalizeText(text);
  return JSX_EXEMPTIONS.some(
    (entry) =>
      entry.type === "jsx-text" &&
      entry.file === normalizedFile &&
      entry.text === normalizedText,
  );
}

/** Scan a single .tsx source for raw Chinese JSX text and visible attributes. */
export function scanTsx(file, content) {
  const hits = [];

  const withoutComments = stripComments(content);
  const attrPattern = new RegExp(
    `\\b(${VISIBLE_ATTRIBUTES.map((name) => name.replace("-", "\\-")).join("|")})\\s*=\\s*(?:"([^"\\n]*)"|'([^'\\n]*)'|\\{\\s*(?:"([^"\\n]*)"|'([^'\\n]*)'|\`([^\`]*)\`)\\s*\\})`,
    "g",
  );
  let match;
  while ((match = attrPattern.exec(withoutComments)) !== null) {
    const value = [match[2], match[3], match[4], match[5], match[6]].find(
      (candidate) => candidate !== undefined,
    );
    if (value === undefined || !hasUnwrappedCjk(value)) continue;
    hits.push(makeHit(file, lineAt(withoutComments, match.index), "jsx-attr", value));
  }

  // Any CJK left after masking comments and string literals is JSX text.
  const masked = maskStringsAndComments(content);
  const maskedLines = masked.split(/\r?\n/);
  const originalLines = content.split(/\r?\n/);
  for (let index = 0; index < maskedLines.length; index += 1) {
    if (!CJK.test(maskedLines[index])) continue;
    const line = originalLines[index] ?? "";
    const text = line.trim();
    if (isExemptJsxText(file, text)) continue;
    hits.push(makeHit(file, index + 1, "jsx-text", text));
  }

  return hits;
}

/** Scan a single .ts source for user-visible sink literals and new Error("..."). */
export function scanTs(file, content) {
  const hits = [];
  const code = stripComments(content);

  const sinkPattern = new RegExp(
    `\\b(${SINK_FIELDS.join("|")})\\s*:\\s*("(?:[^"\\\\\\n]|\\\\.)*"|'(?:[^'\\\\\\n]|\\\\.)*'|\`(?:[^\`\\\\]|\\\\.)*\`)`,
    "g",
  );
  let match;
  while ((match = sinkPattern.exec(code)) !== null) {
    const inner = match[2].slice(1, -1);
    if (!hasUnwrappedCjk(inner)) continue;
    hits.push(
      makeHit(file, lineAt(code, match.index), "ts-sink", inner),
    );
  }

  const errorPattern =
    /\bnew\s+Error\s*\(\s*("(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|`(?:[^`\\]|\\.)*`)/g;
  while ((match = errorPattern.exec(code)) !== null) {
    const inner = match[1].slice(1, -1);
    if (!hasUnwrappedCjk(inner)) continue;
    hits.push(
      makeHit(file, lineAt(code, match.index), "ts-sink", inner),
    );
  }

  return hits;
}

/**
 * Lexical token stream for `.ts` (comments skipped, strings/templates kept
 * whole) used by the all-literal scan below. No dependency; template
 * expressions are kept inside the token and normalized later.
 */
function tsTokens(code) {
  const tokens = [];
  let i = 0;
  while (i < code.length) {
    const c = code[i];
    const d = code[i + 1];
    if (c === "/" && d === "/") {
      while (i < code.length && code[i] !== "\n") i += 1;
      continue;
    }
    if (c === "/" && d === "*") {
      i += 2;
      while (i < code.length && !(code[i] === "*" && code[i + 1] === "/")) i += 1;
      i += 2;
      continue;
    }
    if (c === '"' || c === "'") {
      const start = i;
      let j = i + 1;
      let value = "";
      while (j < code.length && code[j] !== c && code[j] !== "\n") {
        if (code[j] === "\\") {
          value += code[j] + (code[j + 1] ?? "");
          j += 2;
          continue;
        }
        value += code[j];
        j += 1;
      }
      if (j < code.length && code[j] === c) {
        tokens.push({ type: "string", value, idx: start });
        i = j + 1;
        continue;
      }
      i += 1;
      continue;
    }
    if (c === "`") {
      const start = i;
      let j = i + 1;
      let value = "";
      while (j < code.length) {
        if (code[j] === "\\") {
          value += code[j] + (code[j + 1] ?? "");
          j += 2;
          continue;
        }
        if (code[j] === "`") break;
        if (code[j] === "$" && code[j + 1] === "{") {
          let depth = 1;
          let k = j + 2;
          let expr = "${";
          while (k < code.length && depth > 0) {
            const ch = code[k];
            if (ch === "{") depth += 1;
            else if (ch === "}") {
              depth -= 1;
              if (depth === 0) {
                expr += ch;
                k += 1;
                break;
              }
            }
            expr += ch;
            k += 1;
          }
          value += expr;
          j = k;
          continue;
        }
        value += code[j];
        j += 1;
      }
      if (j < code.length && code[j] === "`") {
        tokens.push({ type: "string", value, idx: start });
        i = j + 1;
        continue;
      }
      i = code.length;
      continue;
    }
    if (/[A-Za-z_$]/.test(c)) {
      const start = i;
      while (i < code.length && /[A-Za-z0-9_$]/.test(code[i])) i += 1;
      tokens.push({ type: "ident", value: code.slice(start, i), idx: start });
      continue;
    }
    if (!/\s/.test(c)) tokens.push({ type: "punct", value: c, idx: i });
    i += 1;
  }
  return tokens;
}

/**
 * Scan every Chinese string/template literal in a `.ts` file that is not a
 * direct `t()`/`translate()` argument and not already a sink/`new Error` hit.
 * Covers non-sink key tables and zh-only constants; existing legacy occurrences
 * live in the shrink-only baseline, so any new unwrapped literal fails.
 */
export function scanTsLiterals(file, content) {
  const hits = [];
  const tokens = tsTokens(content);
  for (let k = 0; k < tokens.length; k += 1) {
    const tok = tokens[k];
    if (tok.type !== "string" || !CJK.test(tok.value)) continue;
    const prev = tokens[k - 1];
    const prev2 = tokens[k - 2];
    const prev3 = tokens[k - 3];
    if (
      prev?.type === "punct" &&
      prev.value === "(" &&
      prev2?.type === "ident" &&
      (prev2.value === "t" || prev2.value === "translate")
    ) {
      continue;
    }
    if (
      prev?.type === "punct" &&
      prev.value === ":" &&
      prev2?.type === "ident" &&
      SINK_FIELDS.includes(prev2.value)
    ) {
      continue;
    }
    if (
      prev?.type === "punct" &&
      prev.value === "(" &&
      prev2?.type === "ident" &&
      prev2.value === "Error" &&
      prev3?.type === "ident" &&
      prev3.value === "new"
    ) {
      continue;
    }
    hits.push(makeHit(file, lineAt(content, tok.idx), "ts-literal", tok.value));
  }
  return hits;
}

function walkSourceFiles(dir, out = []) {
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (!isIgnoredDir(entry.name)) walkSourceFiles(full, out);
      continue;
    }
    if (isTestFile(entry.name)) continue;
    if (entry.name === "i18n.ts") continue;
    if (entry.name.endsWith(".tsx") || entry.name.endsWith(".ts")) {
      out.push(full);
    }
  }
  return out;
}

/** Scan ui/src under repoRoot. */
export function scanRepository(repoRoot) {
  const sourceRoot = join(repoRoot, ...SCAN_ROOT.split("/"));
  const files = walkSourceFiles(sourceRoot).sort();
  const tsxHits = [];
  const tsHits = [];
  const tsLiteralHits = [];
  for (const full of files) {
    const content = readFileSync(full, "utf8");
    const rel = normalizePath(relative(repoRoot, full));
    if (full.endsWith(".tsx")) {
      tsxHits.push(...scanTsx(rel, content));
    } else {
      tsHits.push(...scanTs(rel, content));
      tsLiteralHits.push(...scanTsLiterals(rel, content));
    }
  }
  const sortHits = (hits) =>
    hits.sort(
      (a, b) =>
        a.file.localeCompare(b.file) ||
        a.line - b.line ||
        a.type.localeCompare(b.type) ||
        a.fingerprint.localeCompare(b.fingerprint),
    );
  sortHits(tsxHits);
  sortHits(tsHits);
  sortHits(tsLiteralHits);
  return { filesScanned: files.length, tsxHits, tsHits, tsLiteralHits };
}

export function buildBaselineEntries(tsHits, existingEntries = []) {
  const notes = new Map(
    existingEntries
      .filter((entry) => typeof entry?.note === "string")
      .map((entry) => [entry.fingerprint, entry.note]),
  );
  const counts = new Map();
  for (const hit of tsHits) {
    counts.set(hit.fingerprint, (counts.get(hit.fingerprint) ?? 0) + 1);
  }
  return [...counts.entries()]
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([fingerprint, count]) => {
      const entry = { fingerprint, count };
      if (notes.has(fingerprint)) entry.note = notes.get(fingerprint);
      return entry;
    });
}

export function readBaseline(baselinePath) {
  if (!existsSync(baselinePath)) {
    throw new Error(
      `baseline file not found: ${normalizePath(baselinePath)} (run with --write-baseline after review)`,
    );
  }
  let parsed;
  try {
    parsed = JSON.parse(readFileSync(baselinePath, "utf8"));
  } catch (error) {
    throw new Error(`baseline is not valid JSON: ${normalizePath(baselinePath)}: ${error instanceof Error ? error.message : String(error)}`);
  }
  if (
    !parsed ||
    typeof parsed !== "object" ||
    parsed.version !== BASELINE_VERSION ||
    !Array.isArray(parsed.entries)
  ) {
    throw new Error(
      `baseline must be { version: ${BASELINE_VERSION}, entries: [...] }: ${normalizePath(baselinePath)}`,
    );
  }
  const seen = new Set();
  for (const entry of parsed.entries) {
    if (
      !entry ||
      typeof entry !== "object" ||
      typeof entry.fingerprint !== "string" ||
      !Number.isInteger(entry.count) ||
      entry.count < 1
    ) {
      throw new Error(
        `invalid baseline entry (need string fingerprint and positive integer count): ${JSON.stringify(entry)}`,
      );
    }
    const [, type] = entry.fingerprint.split("|");
    if (type === "jsx-text" || type === "jsx-attr") {
      throw new Error(
        `baseline must not contain .tsx entries (${entry.fingerprint}); .tsx has no whitelist`,
      );
    }
    if (seen.has(entry.fingerprint)) {
      throw new Error(`duplicate baseline fingerprint: ${entry.fingerprint}`);
    }
    seen.add(entry.fingerprint);
  }
  return parsed;
}

export function writeBaselineFile(baselinePath, entries) {
  mkdirSync(dirname(baselinePath), { recursive: true });
  const body = {
    version: BASELINE_VERSION,
    entries,
  };
  writeFileSync(baselinePath, `${JSON.stringify(body, null, 2)}\n`, "utf8");
}

/**
 * Check repository against baseline. Returns structured result; CLI sets exit code.
 * writeBaseline refuses when .tsx hits exist (they cannot be whitelisted).
 */
export function runCheck({
  repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), ".."),
  baselinePath = join(repoRoot, BASELINE_FILE),
  writeBaseline = false,
} = {}) {
  const { filesScanned, tsxHits, tsHits, tsLiteralHits } = scanRepository(repoRoot);
  const allTsHits = [...tsHits, ...tsLiteralHits];

  if (writeBaseline) {
    if (tsxHits.length > 0) {
      return {
        exitCode: 1,
        filesScanned,
        tsxHits,
        tsHits,
        tsLiteralHits,
        findings: tsxHits.map((hit) => ({ ...hit, reason: "tsx" })),
        errors: [
          "refusing to write baseline: .tsx has visible Chinese hits (no whitelist)",
        ],
        wroteBaseline: false,
      };
    }
    let existingEntries = [];
    if (existsSync(baselinePath)) {
      try {
        existingEntries = readBaseline(baselinePath).entries;
      } catch {
        existingEntries = [];
      }
    }
    const entries = buildBaselineEntries(allTsHits, existingEntries);
    writeBaselineFile(baselinePath, entries);
    return {
      exitCode: 0,
      filesScanned,
      tsxHits,
      tsHits,
      tsLiteralHits,
      findings: [],
      errors: [],
      entries,
      wroteBaseline: true,
    };
  }

  let baseline;
  try {
    baseline = readBaseline(baselinePath);
  } catch (error) {
    return {
      exitCode: 1,
      filesScanned,
      tsxHits,
      tsHits,
      tsLiteralHits,
      findings: tsxHits.map((hit) => ({ ...hit, reason: "tsx" })),
      errors: [error instanceof Error ? error.message : String(error)],
      wroteBaseline: false,
    };
  }

  const allowed = new Map(
    baseline.entries.map((entry) => [entry.fingerprint, entry.count]),
  );
  const groups = new Map();
  for (const hit of allTsHits) {
    const list = groups.get(hit.fingerprint) ?? [];
    list.push(hit);
    groups.set(hit.fingerprint, list);
  }

  const findings = tsxHits.map((hit) => ({ ...hit, reason: "tsx" }));
  let baselinedOccurrences = 0;
  for (const [fingerprint, list] of [...groups.entries()].sort(([a], [b]) =>
    a < b ? -1 : a > b ? 1 : 0,
  )) {
    const count = allowed.get(fingerprint) ?? 0;
    baselinedOccurrences += Math.min(count, list.length);
    const excess = list.length - count;
    if (excess <= 0) continue;
    for (const hit of list.slice(count)) {
      findings.push({
        ...hit,
        reason: count > 0 ? "baseline-count-exceeded" : "unbaselined",
      });
    }
  }
  findings.sort(
    (a, b) =>
      a.file.localeCompare(b.file) ||
      a.line - b.line ||
      a.type.localeCompare(b.type) ||
      a.fingerprint.localeCompare(b.fingerprint),
  );

  return {
    exitCode: findings.length > 0 ? 1 : 0,
    filesScanned,
    tsxHits,
    tsHits,
    tsLiteralHits,
    findings,
    errors: [],
    baselineEntries: baseline.entries.length,
    baselinedOccurrences,
    wroteBaseline: false,
  };
}

function formatFinding(finding) {
  return `${finding.file}:${finding.line} [${finding.type}] ${finding.text}`;
}

function main(argv) {
  let writeBaseline = false;
  for (const arg of argv) {
    if (arg === "--write-baseline") {
      writeBaseline = true;
    } else {
      console.error(`check-i18n-visible: unknown argument: ${arg}`);
      process.exitCode = 1;
      return;
    }
  }

  const result = runCheck({ writeBaseline });
  if (result.errors.length > 0) {
    for (const error of result.errors) console.error(`check-i18n-visible: ${error}`);
  }
  if (writeBaseline && result.wroteBaseline) {
    console.log(
      `check-i18n-visible: wrote ${BASELINE_FILE} with ${result.entries.length} fingerprints (${result.tsHits.length + result.tsLiteralHits.length} .ts occurrences); .tsx hits: ${result.tsxHits.length}`,
    );
  }
  if (result.exitCode !== 0) {
    if (result.errors.length > 0 && result.findings.length === 0) {
      process.exitCode = 1;
      return;
    }
    if (writeBaseline) {
      console.error(
        `check-i18n-visible: failed (${result.tsxHits.length} .tsx hits, ${result.findings.length} findings)`,
      );
    } else {
      const tsxCount = result.tsxHits.length;
      const newCount = result.findings.length - tsxCount;
      console.error(
        `check-i18n-visible: failed — ${tsxCount} .tsx visible Chinese hit(s), ${newCount} unbaselined/excess .ts hit(s)`,
      );
    }
    for (const finding of result.findings) {
      console.error(`  ${formatFinding(finding)}  (${finding.reason})`);
    }
    process.exitCode = 1;
    return;
  }
  if (!writeBaseline && result.exitCode === 0) {
    console.log(
      `check-i18n-visible: OK — .tsx hits 0 (${result.filesScanned} files scanned); .ts ${result.tsHits.length + result.tsLiteralHits.length} occurrences within baseline (${result.baselineEntries} entries, ${result.baselinedOccurrences} matched)`,
    );
  }
  process.exitCode = result.exitCode;
}

const invokedPath = process.argv[1]
  ? pathToFileURL(resolve(process.argv[1])).href
  : "";
if (import.meta.url === invokedPath) {
  main(process.argv.slice(2));
}
