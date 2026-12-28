#!/usr/bin/env node
// Warns when a change touches model-visible surfaces without substantive eval evidence.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export const SURFACES = [
  {
    label: "goose prompt / tool schema",
    match:
      /^patches\/goose\/.*(prompt|hint|context|tool|schema|skill|subagent|compact)/i,
  },
  {
    label: "engine settings",
    match:
      /^(ui\/src\/settings\/engine\.json|apps\/desktop\/src-tauri\/src\/engine_settings\.rs)$/,
  },
  {
    label: "provider presets",
    match: /^apps\/desktop\/src-tauri\/src\/provider_models\.rs$/,
  },
  {
    label: "context injection format",
    match:
      /^ui\/src\/(markdownMentions|contextChips|attachments|harnessStatus)\.(ts|tsx)$/,
  },
];

// An eval note needs at least this many non-whitespace-trimmed characters of
// NEW content before it counts as evidence. 1-char/empty/whitespace-only files,
// deletions, mode changes and pure renames do not count.
export const MIN_EVAL_EVIDENCE_CHARS = 20;

function normalize(path) {
  return path.replace(/\\/g, "/").replace(/^"|"$/g, "");
}

export function classify(paths) {
  const surfaces = [];
  const evalFiles = [];
  for (const raw of paths) {
    const path = normalize(raw);
    if (path.startsWith("docs/evaluation/")) {
      evalFiles.push(path);
      continue;
    }
    for (const surface of SURFACES) {
      if (surface.match.test(path)) {
        surfaces.push({ path, label: surface.label });
      }
    }
  }
  return { surfaces, evalFiles };
}

export function isSubstantiveEvidence(text) {
  return (
    typeof text === "string" &&
    text.trim().length >= MIN_EVAL_EVIDENCE_CHARS
  );
}

function lookupEvalContent(contents, path) {
  if (!contents) return "";
  if (contents instanceof Map) {
    if (contents.has(path)) return contents.get(path) ?? "";
    for (const [key, value] of contents) {
      if (normalize(key) === path) return value ?? "";
    }
    return "";
  }
  if (typeof contents === "function") return contents(path) ?? "";
  if (typeof contents === "object") {
    if (Object.prototype.hasOwnProperty.call(contents, path)) {
      return contents[path] ?? "";
    }
    for (const [key, value] of Object.entries(contents)) {
      if (normalize(key) === path) return value ?? "";
    }
    return "";
  }
  return "";
}

/**
 * @param {string[]} paths changed paths
 * @param {{ evalContents?: Map<string,string>|Record<string,string>|Function,
 *           evidenceText?: string|Function }} [options]
 *   evalContents maps each docs/evaluation/ path to its NEW (added) text.
 *   evidenceText is a convenience for callers that only have one added text.
 */
export function evaluate(paths, options = {}) {
  const { surfaces, evalFiles } = classify(paths);
  const evidence = [];
  for (const path of evalFiles) {
    let extra = options.evidenceText;
    if (typeof extra === "function") extra = extra(path);
    const texts = [lookupEvalContent(options.evalContents, path)];
    if (typeof extra === "string") texts.push(extra);
    if (texts.some((text) => isSubstantiveEvidence(text))) {
      evidence.push(path);
    }
  }
  return {
    surfaces,
    evalFiles,
    evidence,
    needsEval: surfaces.length > 0 && evidence.length === 0,
  };
}

function git(root, args) {
  return execFileSync("git", args, { cwd: root, encoding: "utf8" });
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

function baseCandidates(root) {
  const candidates = [];
  if (process.env.MODEL_SURFACE_BASE) {
    candidates.push(process.env.MODEL_SURFACE_BASE);
  }
  if (process.env.GITHUB_BASE_REF) {
    candidates.push(`origin/${process.env.GITHUB_BASE_REF}`);
  }
  candidates.push("origin/main", "main");
  return candidates;
}

export function changedPaths(root = process.cwd(), base) {
  const paths = new Set();
  const status = git(root, ["status", "--porcelain"]);
  for (const line of status.split(/\r?\n/).filter(Boolean)) {
    const raw = line.slice(3).trim();
    const arrow = raw.indexOf(" -> ");
    paths.add(normalize(arrow >= 0 ? raw.slice(arrow + 4) : raw));
  }

  // Working-tree status alone misses committed changes that are not pushed yet.
  for (const ref of base ? [base] : baseCandidates(root)) {
    try {
      const diff = git(root, ["diff", "--name-only", `${ref}...HEAD`]);
      for (const path of diff.split(/\r?\n/).filter(Boolean)) {
        paths.add(normalize(path));
      }
      break;
    } catch {
      // Missing base (shallow clone, no remote) falls back to the working tree.
    }
  }
  return [...paths];
}

/**
 * Extract added lines from a unified diff, grouped by destination path.
 * Only lines inside hunks are considered, and blank added lines are dropped.
 * Rename-only/mode-only/deletion-only sections therefore yield no content.
 */
export function parseDiffAddedLines(diffText) {
  const map = new Map();
  let current = null;
  let inHunk = false;
  for (const line of diffText.split(/\r?\n/)) {
    if (line.startsWith("diff --git ")) {
      current = null;
      inHunk = false;
      continue;
    }
    if (!inHunk) {
      if (line.startsWith("+++ ")) {
        const target = line.slice(4).trim();
        if (target === "/dev/null") {
          current = null;
        } else {
          const path = normalize(target.startsWith("b/") ? target.slice(2) : target);
          current = path;
          if (!map.has(path)) map.set(path, []);
        }
      }
      if (line.startsWith("@@")) inHunk = true;
      continue;
    }
    if (line.startsWith("@@")) continue;
    if (line.startsWith("+") && current !== null) {
      const added = line.slice(1);
      if (added.trim().length > 0) map.get(current).push(added);
    }
  }
  const result = new Map();
  for (const [path, lines] of map) {
    result.set(path, lines.join("\n"));
  }
  return result;
}

function resolveDiffRef(root, base) {
  const candidates = base ? [base] : [...baseCandidates(root), "HEAD"];
  for (const ref of candidates) {
    if (gitQuiet(root, ["rev-parse", "--verify", "--quiet", `${ref}^{commit}`]) !== null) {
      return ref;
    }
  }
  return null;
}

function isTracked(root, path) {
  return gitQuiet(root, ["ls-files", "--error-unmatch", "--", path]) !== null;
}

/**
 * Collect the NEW text of changed docs/evaluation/ files.
 * - tracked changes: added non-blank lines from `git diff <base-or-HEAD>` (rename-only
 *   and deletion-only produce empty text);
 * - untracked files: full working-tree content;
 * - no git base/repo: full working-tree content (working tree / uncommitted only).
 */
export function collectEvalContents(root = process.cwd(), paths, base) {
  const { evalFiles } = classify(paths);
  const contents = {};
  const inRepo =
    gitQuiet(root, ["rev-parse", "--is-inside-work-tree"])?.trim() === "true";
  let diffMap = new Map();
  if (inRepo) {
    const ref = resolveDiffRef(root, base);
    if (ref) {
      const diff = gitQuiet(root, [
        "diff",
        "--no-color",
        "--unified=0",
        "--find-renames",
        ref,
        "--",
        "docs/evaluation",
      ]);
      if (diff !== null) diffMap = parseDiffAddedLines(diff);
    }
  }
  for (const path of evalFiles) {
    let text = diffMap.get(path) ?? "";
    if (!text) {
      const full = join(root, path);
      const exists = existsSync(full);
      const untracked = !inRepo || !isTracked(root, path);
      if (exists && untracked) text = readFileSync(full, "utf8");
    }
    contents[path] = text;
  }
  return contents;
}

const invokedDirectly =
  process.argv[1] &&
  pathToFileURL(resolve(process.argv[1])).href.toLowerCase() ===
    pathToFileURL(fileURLToPath(import.meta.url)).href.toLowerCase();

if (invokedDirectly) {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const strict = process.argv.includes("--strict");
  const paths = changedPaths(root);
  const result = evaluate(paths, { evalContents: collectEvalContents(root, paths) });
  for (const surface of result.surfaces) {
    console.warn(
      `warning: model-visible surface changed: ${surface.path} (${surface.label})`,
    );
  }
  if (result.needsEval) {
    const message =
      result.evalFiles.length > 0
        ? "model-visible surfaces changed but docs/evaluation/ changes contain no substantive new evidence (empty/whitespace/rename-only changes do not count); add eval results or explain why none is needed (see docs/model-visible-surface.md)"
        : "model-visible surfaces changed without evidence under docs/evaluation/; run an eval or explain why none is needed (see docs/model-visible-surface.md)";
    if (strict) {
      console.error(`error: ${message}`);
      process.exit(1);
    }
    console.warn(`warning: ${message}`);
  } else if (result.surfaces.length > 0) {
    console.log(
      `model-visible surfaces changed; eval evidence present (${result.evidence.length} file(s))`,
    );
  } else {
    console.log("no model-visible surfaces changed");
  }
}
