import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import {
  MIN_EVAL_EVIDENCE_CHARS,
  changedPaths,
  classify,
  collectEvalContents,
  evaluate,
  isSubstantiveEvidence,
  parseDiffAddedLines,
} from "./check-model-surface.mjs";

const SURFACE = "patches/goose/0060-hint-fix.patch";
const EVAL_PATH = "docs/evaluation/2026-12-28-eval.md";
const SUBSTANTIVE =
  "Model eval rerun on 2026-12-28: 20/20 cases preserved the prompt contract.";
const SHORT = "x".repeat(MIN_EVAL_EVIDENCE_CHARS - 1);
const EXACT_PLUS = "x".repeat(MIN_EVAL_EVIDENCE_CHARS);

function git(dir, ...args) {
  return execFileSync("git", args, { cwd: dir, encoding: "utf8" });
}

function initRepo(dir) {
  git(dir, "init", "-q", "-b", "main");
  git(dir, "config", "user.email", "test@example.com");
  git(dir, "config", "user.name", "test");
}

test("flags model-visible surfaces", () => {
  const result = classify([
    "patches/goose/0060-prompt-change.patch",
    "ui/src/settings/engine.json",
    "apps/desktop/src-tauri/src/provider_models.rs",
    "ui/src/attachments.ts",
    "ui/src/harnessStatus.ts",
  ]);

  assert.equal(result.surfaces.length, 5);
  assert.ok(
    result.surfaces.some(
      (surface) => surface.label === "goose prompt / tool schema",
    ),
  );
  assert.ok(
    result.surfaces.some((surface) => surface.label === "engine settings"),
  );
});

test("ignores non-model-visible files", () => {
  const result = classify([
    "ui/src/components/StatusBar.tsx",
    "patches/goose/0001-windows-utf8-shell.patch",
  ]);

  assert.deepEqual(result.surfaces, []);
});

test("threshold: at least 20 trimmed characters count as substantive evidence", () => {
  // Documented rule: trim().length >= MIN_EVAL_EVIDENCE_CHARS (20).
  assert.equal(MIN_EVAL_EVIDENCE_CHARS, 20);
  assert.equal(isSubstantiveEvidence(""), false);
  assert.equal(isSubstantiveEvidence("   \n\t  "), false);
  assert.equal(isSubstantiveEvidence(SHORT), false);
  assert.equal(isSubstantiveEvidence(EXACT_PLUS), true);
  assert.equal(isSubstantiveEvidence(`  ${EXACT_PLUS}  `), true);
});

test("requires substantive eval evidence for surface changes", () => {
  // No content supplied at all: a path alone is not evidence anymore.
  assert.equal(evaluate([SURFACE]).needsEval, true);
  // Surface + empty eval file.
  assert.equal(
    evaluate([SURFACE, EVAL_PATH], { evalContents: { [EVAL_PATH]: "" } }).needsEval,
    true,
  );
  // Surface + whitespace-only eval file.
  assert.equal(
    evaluate([SURFACE, EVAL_PATH], {
      evalContents: { [EVAL_PATH]: "  \n\t\n  " },
    }).needsEval,
    true,
  );
  // Surface + too-short eval content (< 20 chars).
  assert.equal(
    evaluate([SURFACE, EVAL_PATH], {
      evalContents: { [EVAL_PATH]: SHORT },
    }).needsEval,
    true,
  );
  // Surface + substantive new content.
  assert.equal(
    evaluate([SURFACE, EVAL_PATH], {
      evalContents: { [EVAL_PATH]: SUBSTANTIVE },
    }).needsEval,
    false,
  );
  // evidenceText convenience option.
  assert.equal(
    evaluate([SURFACE, EVAL_PATH], { evidenceText: SUBSTANTIVE }).needsEval,
    false,
  );
});

test("eval-only changes do not require eval evidence", () => {
  const result = evaluate([EVAL_PATH], {
    evalContents: { [EVAL_PATH]: "" },
  });
  assert.deepEqual(result.surfaces, []);
  assert.equal(result.needsEval, false);
});

test("normalizes backslashes and quoted paths", () => {
  const result = classify([
    "ui\\src\\attachments.ts",
    '"ui/src/settings/engine.json"',
  ]);

  assert.equal(result.surfaces.length, 2);
});

test("parseDiffAddedLines keeps only non-blank added lines per file", () => {
  const diff = [
    "diff --git a/docs/evaluation/a.md b/docs/evaluation/a.md",
    "index 111..222 100644",
    "--- a/docs/evaluation/a.md",
    "+++ b/docs/evaluation/a.md",
    "@@ -1,2 +1,4 @@",
    " old",
    "++++ header-like added line",
    "+",
    "+   ",
    "+real result line",
    "diff --git a/docs/evaluation/b.md b/docs/evaluation/b.md",
    "deleted file mode 100644",
    "diff --git a/docs/evaluation/old.md b/docs/evaluation/new.md",
    "similarity index 100%",
    "rename from docs/evaluation/old.md",
    "rename to docs/evaluation/new.md",
    "--- a/docs/evaluation/old.md",
    "+++ b/docs/evaluation/new.md",
  ].join("\n");
  const map = parseDiffAddedLines(diff);
  assert.equal(map.get("docs/evaluation/a.md"), "+++ header-like added line\nreal result line");
  assert.equal(map.get("docs/evaluation/new.md"), "");
});

test("includes commits ahead of the base branch and uncommitted files", () => {
  const dir = mkdtempSync(join(tmpdir(), "model-surface-"));
  try {
    initRepo(dir);
    writeFileSync(join(dir, "readme.txt"), "base");
    git(dir, "add", ".");
    git(dir, "commit", "-q", "-m", "base");
    git(dir, "checkout", "-q", "-b", "feature");
    mkdirSync(join(dir, "patches"));
    writeFileSync(join(dir, "patches", "0060-hint.patch"), "x");
    git(dir, "add", ".");
    git(dir, "commit", "-q", "-m", "committed surface change");
    writeFileSync(join(dir, "dirty.txt"), "x");

    const paths = changedPaths(dir, "main");

    assert.ok(paths.includes("patches/0060-hint.patch"));
    assert.ok(paths.includes("dirty.txt"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("collectEvalContents: empty untracked eval file is not evidence", () => {
  const dir = mkdtempSync(join(tmpdir(), "model-surface-"));
  try {
    initRepo(dir);
    writeFileSync(join(dir, "readme.txt"), "base");
    git(dir, "add", ".");
    git(dir, "commit", "-q", "-m", "base");
    mkdirSync(join(dir, "docs", "evaluation"), { recursive: true });
    writeFileSync(join(dir, "docs", "evaluation", "empty.md"), "  \n");
    const paths = ["patches/goose/0060-hint-fix.patch", "docs/evaluation/empty.md"];
    const contents = collectEvalContents(dir, paths, "main");
    assert.equal(contents["docs/evaluation/empty.md"], "  \n");
    assert.equal(evaluate(paths, { evalContents: contents }).needsEval, true);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("collectEvalContents: untracked eval file with content is evidence", () => {
  const dir = mkdtempSync(join(tmpdir(), "model-surface-"));
  try {
    initRepo(dir);
    writeFileSync(join(dir, "readme.txt"), "base");
    git(dir, "add", ".");
    git(dir, "commit", "-q", "-m", "base");
    mkdirSync(join(dir, "docs", "evaluation"), { recursive: true });
    writeFileSync(join(dir, "docs", "evaluation", "2026-12-28-eval.md"), SUBSTANTIVE + "\n");
    const paths = ["patches/goose/0060-hint-fix.patch", EVAL_PATH];
    const contents = collectEvalContents(dir, paths, "main");
    assert.equal(evaluate(paths, { evalContents: contents }).needsEval, false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("collectEvalContents: working tree without base uses git diff HEAD", () => {
  const dir = mkdtempSync(join(tmpdir(), "model-surface-"));
  try {
    initRepo(dir);
    mkdirSync(join(dir, "docs", "evaluation"), { recursive: true });
    writeFileSync(join(dir, "docs", "evaluation", "eval.md"), "old line\n");
    git(dir, "add", ".");
    git(dir, "commit", "-q", "-m", "base");
    // Modify tracked eval file without any base branch argument.
    writeFileSync(
      join(dir, "docs", "evaluation", "eval.md"),
      `old line\n${SUBSTANTIVE}\n`,
    );
    const paths = changedPaths(dir);
    const contents = collectEvalContents(dir, paths);
    assert.equal(evaluate(paths, { evalContents: contents }).needsEval, false);
    assert.ok(contents["docs/evaluation/eval.md"].includes(SUBSTANTIVE));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("collectEvalContents: deletion-only and rename-only do not count", () => {
  const dir = mkdtempSync(join(tmpdir(), "model-surface-"));
  try {
    initRepo(dir);
    mkdirSync(join(dir, "docs", "evaluation"), { recursive: true });
    writeFileSync(
      join(dir, "docs", "evaluation", "kept.md"),
      SUBSTANTIVE + "\n",
    );
    writeFileSync(
      join(dir, "docs", "evaluation", "moved.md"),
      SUBSTANTIVE + "\n",
    );
    git(dir, "add", ".");
    git(dir, "commit", "-q", "-m", "base");

    // Rename-only: staged git mv, no content change.
    git(dir, "mv", "docs/evaluation/moved.md", "docs/evaluation/renamed.md");
    const renamePaths = changedPaths(dir, "main");
    const renameContents = collectEvalContents(dir, renamePaths, "main");
    assert.equal(
      evaluate([SURFACE, ...renamePaths], { evalContents: renameContents }).needsEval,
      true,
    );

    // Deletion-only.
    rmSync(join(dir, "docs", "evaluation", "kept.md"));
    const deletePaths = changedPaths(dir, "main");
    const deleteContents = collectEvalContents(dir, deletePaths, "main");
    assert.equal(
      evaluate([SURFACE, ...deletePaths], { evalContents: deleteContents }).needsEval,
      true,
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
