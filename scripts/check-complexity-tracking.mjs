#!/usr/bin/env node
// Fails when this change introduces dependencies, a new spec directory or a new
// source directory
// without any changed spec TECH.md documenting substantive complexity tracking.
//
// Legacy specs are allowed to keep "无" as long as this change neither touches
// dependency manifests/locks nor adds a new spec directory.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { sectionBody } from "./check-specs.mjs";
import { changedPaths } from "./check-model-surface.mjs";

export const MIN_COMPLEXITY_CHARS = 20;

export const DEPENDENCY_FILES = [
  "apps/desktop/src-tauri/Cargo.toml",
  "apps/desktop/src-tauri/Cargo.lock",
  "Cargo.toml",
  "Cargo.lock",
  "ui/package.json",
  "ui/package-lock.json",
];

const DEPENDENCY_SET = new Set(DEPENDENCY_FILES);
const SPEC_FILE_RE = /^docs\/specs\/([^/]+)\/(PRODUCT|TECH)\.md$/;
const COMPLEXITY_ALIASES = ["复杂度跟踪", "Complexity Tracking"];

export const SOURCE_ROOTS = [
  "apps/desktop/src-tauri/src/",
  "ui/src/",
];

const PLACEHOLDER_WORDS = new Set([
  "无",
  "暂无",
  "没有",
  "不适用",
  "不需要",
  "无需",
  "略",
  "待补充",
  "待定",
  "待填写",
  "none",
  "no",
  "n/a",
  "na",
  "nil",
  "null",
  "tbd",
  "todo",
]);

function normalize(path) {
  return path.replace(/\\/g, "/").replace(/^"|"$/g, "");
}

export function isDependencyFile(path) {
  const normalized = normalize(path);
  if (DEPENDENCY_SET.has(normalized)) return true;
  // Treat any nested Cargo.lock as a dependency lock change too.
  return /(^|\/)Cargo\.lock$/.test(normalized);
}

function normalizeComplexity(text) {
  return (text ?? "")
    .replace(/<!--[\s\S]*?-->/g, " ")
    .replace(/[`*_~]/g, "")
    .replace(/^\s*(?:[-*+]|\d+[.)])\s+/gm, "")
    .replace(/\s+/g, " ")
    .trim();
}

/**
 * Placeholder rules:
 * - empty / whitespace-only / comments-only -> placeholder
 * - a single placeholder word (case-insensitive, optional list marker,
 *   emphasis, trailing punctuation such as "无。") -> placeholder
 * - fewer than MIN_COMPLEXITY_CHARS (20) non-whitespace characters -> placeholder
 * Anything else counts as substantive complexity tracking.
 */
export function isPlaceholderComplexity(body) {
  const normalized = normalizeComplexity(body);
  if (normalized.length === 0) return true;
  const stripped = normalized
    .replace(/^[|>\s]+/, "")
    .replace(/[。.!！;；:：,，、|]+$/g, "")
    .trim()
    .toLowerCase();
  if (PLACEHOLDER_WORDS.has(stripped)) return true;
  if (/^[-—–·•\s|]+$/.test(stripped)) return true;
  const compact = normalized.replace(/\s+/g, "");
  return compact.length < MIN_COMPLEXITY_CHARS;
}

export function complexityBodyForTech(text) {
  if (text === null || text === undefined) return null;
  return sectionBody(text, COMPLEXITY_ALIASES);
}

function gitQuiet(root, args) {
  try {
    return execFileSync("git", args, {
      cwd: root,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    });
  } catch {
    return null;
  }
}

function resolveBaseRef(root, base) {
  const candidates = [];
  if (base) candidates.push(base);
  else {
    if (process.env.MODEL_SURFACE_BASE) candidates.push(process.env.MODEL_SURFACE_BASE);
    if (process.env.GITHUB_BASE_REF) {
      candidates.push(`origin/${process.env.GITHUB_BASE_REF}`);
    }
    candidates.push("origin/main", "main", "HEAD");
  }
  for (const ref of candidates) {
    if (gitQuiet(root, ["rev-parse", "--verify", "--quiet", `${ref}^{commit}`]) !== null) {
      return ref;
    }
  }
  return null;
}

/**
 * A spec is "new" when neither its PRODUCT.md nor TECH.md exists in the base
 * ref (or, without git history, the files are untracked).
 */
export function detectNewSpecs(root, paths, base) {
  const ids = new Set();
  for (const raw of paths) {
    const match = normalize(raw).match(SPEC_FILE_RE);
    if (match && !match[1].startsWith("_")) ids.add(match[1]);
  }
  if (ids.size === 0) return [];
  const inRepo =
    gitQuiet(root, ["rev-parse", "--is-inside-work-tree"])?.trim() === "true";
  if (!inRepo) return [];
  const ref = resolveBaseRef(root, base);
  const result = [];
  for (const id of ids) {
    if (ref) {
      const hasProduct =
        gitQuiet(root, ["cat-file", "-e", `${ref}:docs/specs/${id}/PRODUCT.md`]) !== null;
      const hasTech =
        gitQuiet(root, ["cat-file", "-e", `${ref}:docs/specs/${id}/TECH.md`]) !== null;
      if (!hasProduct && !hasTech) result.push(id);
    } else {
      const untrackedProduct =
        gitQuiet(root, ["ls-files", "--error-unmatch", "--", `docs/specs/${id}/PRODUCT.md`]) === null &&
        existsSync(join(root, "docs/specs", id, "PRODUCT.md"));
      const untrackedTech =
        gitQuiet(root, ["ls-files", "--error-unmatch", "--", `docs/specs/${id}/TECH.md`]) === null &&
        existsSync(join(root, "docs/specs", id, "TECH.md"));
      if (untrackedProduct || untrackedTech) result.push(id);
    }
  }
  return result;
}

/**
 * Source directories (under SOURCE_ROOTS) implied by changed paths that do not
 * exist in the base ref (or are untracked when no ref is available).
 */
export function detectNewSourceDirs(root, paths, base) {
  const dirs = new Set();
  for (const raw of paths) {
    const path = normalize(raw);
    const rootMatch = SOURCE_ROOTS.find((prefix) => path.startsWith(prefix));
    if (!rootMatch) continue;
    const rest = path.slice(rootMatch.length);
    const parts = rest.split("/");
    parts.pop(); // drop the file name
    let acc = rootMatch.slice(0, -1);
    for (const part of parts) {
      acc = `${acc}/${part}`;
      dirs.add(acc);
    }
  }
  if (dirs.size === 0) return [];
  const inRepo =
    gitQuiet(root, ["rev-parse", "--is-inside-work-tree"])?.trim() === "true";
  if (!inRepo) return [];
  const ref = resolveBaseRef(root, base);
  if (ref) {
    const baseDirs = new Set();
    const listed = gitQuiet(root, [
      "ls-tree",
      "-r",
      "-d",
      "--name-only",
      ref,
      "--",
      ...SOURCE_ROOTS.map((prefix) => prefix.slice(0, -1)),
    ]);
    for (const line of (listed ?? "").split(/\r?\n/).filter(Boolean)) {
      baseDirs.add(normalize(line));
    }
    return [...dirs].filter((dir) => !baseDirs.has(dir)).sort();
  }
  const untracked = gitQuiet(root, [
    "ls-files",
    "--others",
    "--exclude-standard",
    "--",
    ...SOURCE_ROOTS.map((prefix) => prefix.slice(0, -1)),
  ]);
  const untrackedDirs = new Set();
  for (const line of (untracked ?? "").split(/\r?\n/).filter(Boolean)) {
    const path = normalize(line);
    const rootMatch = SOURCE_ROOTS.find((prefix) => path.startsWith(prefix));
    if (!rootMatch) continue;
    const parts = path.slice(rootMatch.length).split("/");
    parts.pop();
    let acc = rootMatch.slice(0, -1);
    for (const part of parts) {
      acc = `${acc}/${part}`;
      untrackedDirs.add(acc);
    }
  }
  return [...dirs].filter((dir) => untrackedDirs.has(dir)).sort();
}

/**
 * @param {string} root repository root
 * @param {string[]} paths changed paths (working tree + diff vs base)
 * @param {{ newSpecs?: string[], newSourceDirs?: string[],
 *           branch?: string, allowDependabot?: boolean }} [options]
 * @returns {{ requiresSubstantive: boolean, dependencyChanges: string[],
 *             newSpecs: string[], specs: Array<object>, substantive: string[],
 *             findings: string[], dependabotExempt?: boolean }}
 */
export function checkComplexityTracking(root = process.cwd(), paths = [], options = {}) {
  const changed = paths.map(normalize);
  const dependencyChanges = changed.filter(isDependencyFile);

  // Dependabot branches only bump version numbers in lock files; they do not
  // introduce new abstractions, specs, or source directories. The complexity
  // gate exists to force a written justification for *new* dependencies, not
  // for routine version bumps. Detect the branch by name (dependabot/*) and
  // skip the gate entirely when the diff is limited to dependency files plus
  // the files dependabot normally touches.
  const branch =
    options.branch ??
    options.dependabotBranch ??
    process.env.GITHUB_HEAD_REF ??
    gitQuiet(root, ["rev-parse", "--abbrev-ref", "HEAD"])?.trim();
  const isDependabotBranch = typeof branch === "string" && /^dependabot\//.test(branch);
  const nonDependencyChanged = changed.filter(
    (p) => !isDependencyFile(p) && !p.startsWith(".github/workflows/"),
  );
  const dependabotExempt =
    isDependabotBranch && dependencyChanges.length > 0 && nonDependencyChanged.length === 0;

  const specFlags = new Map();
  for (const path of changed) {
    const match = path.match(SPEC_FILE_RE);
    if (!match) continue;
    const [, id, kind] = match;
    if (id.startsWith("_")) continue;
    if (!specFlags.has(id)) specFlags.set(id, { PRODUCT: false, TECH: false });
    specFlags.get(id)[kind] = true;
  }

  const specs = [];
  for (const [id, flags] of specFlags) {
    const techFile = join(root, "docs/specs", id, "TECH.md");
    let techText = null;
    if (existsSync(techFile)) techText = readFileSync(techFile, "utf8");
    const body = complexityBodyForTech(techText);
    const placeholder = body === null || isPlaceholderComplexity(body);
    specs.push({
      id,
      productChanged: flags.PRODUCT,
      techChanged: flags.TECH,
      techExists: techText !== null,
      placeholder,
      substantive: !placeholder && body !== null,
    });
  }

  const newSpecs = options.newSpecs ?? detectNewSpecs(root, changed, options.base);
  const newSpecSet = new Set(newSpecs);
  const newSpecChanged = specs.filter((spec) => newSpecSet.has(spec.id));
  const newSourceDirs =
    options.newSourceDirs ?? detectNewSourceDirs(root, changed, options.base);
  const requiresSubstantive =
    !dependabotExempt &&
    (dependencyChanges.length > 0 ||
      newSpecChanged.length > 0 ||
      newSourceDirs.length > 0);
  const substantive = specs.filter((spec) => spec.substantive).map((spec) => spec.id);

  const findings = [];
  if (dependabotExempt) {
    // Dependabot-only lock bump: skip the gate but still surface a debug line
    // so the presubmit log shows why it was bypassed.
    findings.push(
      `dependabot branch (${branch}): only dependency files changed (${dependencyChanges.join(", ")}); complexity gate exempt`,
    );
  } else if (requiresSubstantive && substantive.length === 0) {
    for (const spec of specs) {
      if (spec.placeholder) {
        findings.push(
          `docs/specs/${spec.id}/TECH.md: ## 复杂度跟踪 is empty or a placeholder ("无"/"暂无"/"N/A"/"TBD"); record why the added dependency/abstraction is needed and why a simpler approach is insufficient`,
        );
      }
    }
    if (specs.length === 0) {
      const reasons = [];
      if (dependencyChanges.length > 0) {
        reasons.push(`dependency manifest/lock changed (${dependencyChanges.join(", ")})`);
      }
      if (newSpecChanged.length > 0) {
        reasons.push(
          `new spec ${newSpecChanged.map((spec) => spec.id).join(", ")}`,
        );
      }
      if (newSourceDirs.length > 0) {
        reasons.push(`new source directory (${newSourceDirs.join(", ")})`);
      }
      const reason = reasons.join("; ");
      findings.push(
        `this change touches ${reason} but no docs/specs/<id>/TECH.md was changed; update the affected spec's ## 复杂度跟踪 with why the simpler approach is insufficient`,
      );
    }
    if (dependencyChanges.length > 0) {
      findings.push(
        `dependency manifest/lock changed (${dependencyChanges.join(", ")}) without any changed docs/specs/*/TECH.md carrying substantive ## 复杂度跟踪 content (min ${MIN_COMPLEXITY_CHARS} non-whitespace characters; "无"/placeholder is not accepted here)`,
      );
    }
    if (newSourceDirs.length > 0) {
      findings.push(
        `new source directory added (${newSourceDirs.join(", ")}) without any changed docs/specs/*/TECH.md carrying substantive ## 复杂度跟踪 content (min ${MIN_COMPLEXITY_CHARS} non-whitespace characters; explain why the new abstraction is needed and why a simpler approach is insufficient)`,
      );
    }
  }

  return {
    requiresSubstantive,
    dependencyChanges,
    newSpecs: newSpecs.filter((id) => specFlags.has(id)),
    newSourceDirs,
    specs,
    substantive,
    findings: dependabotExempt ? [] : findings,
    dependabotExempt,
  };
}

const invokedDirectly =
  process.argv[1] &&
  pathToFileURL(resolve(process.argv[1])).href.toLowerCase() ===
    pathToFileURL(fileURLToPath(import.meta.url)).href.toLowerCase();

if (invokedDirectly) {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const paths = changedPaths(root);
  const result = checkComplexityTracking(root, paths);
  if (result.findings.length > 0) {
    for (const finding of result.findings) {
      console.error(`error: ${finding}`);
    }
    process.exit(1);
  }
  if (result.dependabotExempt) {
    console.log(
      `complexity tracking ok (dependabot branch, ${result.dependencyChanges.length} lock file(s) bumped; no new abstractions)`,
    );
  } else if (result.requiresSubstantive) {
    console.log(
      `complexity tracking ok (substantive: ${result.substantive.join(", ")})`,
    );
  } else {
    console.log("complexity tracking ok (no dependency/new-spec change; legacy 无 allowed)");
  }
}
