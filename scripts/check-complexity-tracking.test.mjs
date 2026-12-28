import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import {
  MIN_COMPLEXITY_CHARS,
  checkComplexityTracking,
  isDependencyFile,
  isPlaceholderComplexity,
} from "./check-complexity-tracking.mjs";

const SUBSTANTIVE =
  "新增了一个解析依赖，因为现有工具链无法满足该格式且手写解析更易出错；更简单的复用方案已验证不可行。";

function tech(complexityBody) {
  return [
    "# Demo — Tech",
    "## 现状代码",
    "## 方案要点",
    "## 风险",
    "## 测试",
    "## 回滚",
    "## 宪法检查",
    "## 复杂度跟踪",
    complexityBody,
  ].join("\n");
}

function withRoot(specs, run) {
  const root = mkdtempSync(join(tmpdir(), "complexity-"));
  try {
    for (const [id, body] of Object.entries(specs)) {
      const dir = join(root, "docs", "specs", id);
      mkdirSync(dir, { recursive: true });
      writeFileSync(join(dir, "PRODUCT.md"), `# ${id}\n\n- 状态：已实现\n`);
      writeFileSync(join(dir, "TECH.md"), tech(body));
    }
    return run(root);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test("recognizes placeholder complexity tracking", () => {
  assert.equal(MIN_COMPLEXITY_CHARS, 20);
  for (const value of [
    "",
    "   \n\t ",
    "无",
    "无。",
    "  无。  ",
    "`无`",
    "- 无",
    "**无**",
    "NONE",
    "None.",
    "N/A",
    "n/a",
    "TBD",
    "TODO",
    "暂无。",
    "待补充",
    "<!-- todo -->",
    "无",
    "x".repeat(MIN_COMPLEXITY_CHARS - 1),
  ]) {
    assert.equal(isPlaceholderComplexity(value), true, `placeholder: ${JSON.stringify(value)}`);
  }
  assert.equal(isPlaceholderComplexity(SUBSTANTIVE), false);
});

test("no dependency change: legacy 无 passes even for a changed spec", () => {
  withRoot({ legacy: "无。" }, (root) => {
    const result = checkComplexityTracking(root, [
      "docs/specs/legacy/PRODUCT.md",
      "docs/specs/legacy/TECH.md",
      "ui/src/components/Example.tsx",
    ]);
    assert.equal(result.requiresSubstantive, false);
    assert.deepEqual(result.findings, []);
  });
});

test("Cargo.lock/Cargo.toml change + all placeholders fails", () => {
  for (const dep of [
    "apps/desktop/src-tauri/Cargo.toml",
    "apps/desktop/src-tauri/Cargo.lock",
    "Cargo.lock",
  ]) {
    withRoot({ alpha: "无。", beta: "  " }, (root) => {
      const result = checkComplexityTracking(root, [
        dep,
        "docs/specs/alpha/TECH.md",
        "docs/specs/beta/TECH.md",
      ]);
      assert.equal(result.requiresSubstantive, true);
      assert.ok(result.findings.length > 0);
      assert.ok(result.findings.some((f) => f.includes("alpha/TECH.md")));
      assert.ok(result.findings.some((f) => f.includes("beta/TECH.md")));
      assert.ok(result.findings.some((f) => f.includes(dep)));
    });
  }
});

test("ui/package.json and ui/package-lock.json changes are dependency changes", () => {
  assert.equal(isDependencyFile("ui/package.json"), true);
  assert.equal(isDependencyFile("ui/package-lock.json"), true);
  assert.equal(isDependencyFile("apps/desktop/src-tauri/Cargo.toml"), true);
  assert.equal(isDependencyFile("ui/src/App.tsx"), false);
  for (const dep of ["ui/package.json", "ui/package-lock.json"]) {
    withRoot({ alpha: "无。" }, (root) => {
      const result = checkComplexityTracking(root, [
        dep,
        "docs/specs/alpha/TECH.md",
      ]);
      assert.equal(result.requiresSubstantive, true);
      assert.ok(result.findings.length > 0);
    });
  }
});

test("dependency change + substantive complexity tracking passes", () => {
  withRoot({ alpha: "无。", beta: SUBSTANTIVE }, (root) => {
    const result = checkComplexityTracking(root, [
      "apps/desktop/src-tauri/Cargo.lock",
      "docs/specs/alpha/TECH.md",
      "docs/specs/beta/TECH.md",
    ]);
    assert.equal(result.requiresSubstantive, true);
    assert.deepEqual(result.findings, []);
    assert.deepEqual(result.substantive, ["beta"]);
  });
});

test("dependency change with no changed spec fails with actionable guidance", () => {
  withRoot({ alpha: "无。" }, (root) => {
    const result = checkComplexityTracking(root, [
      "apps/desktop/src-tauri/Cargo.toml",
    ]);
    assert.equal(result.requiresSubstantive, true);
    assert.ok(result.findings.some((f) => f.includes("no docs/specs/<id>/TECH.md was changed")));
  });
});

test("a newly added spec with placeholder complexity is forced to document it", () => {
  withRoot({ fresh: "无。" }, (root) => {
    const result = checkComplexityTracking(
      root,
      ["docs/specs/fresh/PRODUCT.md", "docs/specs/fresh/TECH.md"],
      { newSpecs: ["fresh"] },
    );
    assert.equal(result.requiresSubstantive, true);
    assert.ok(result.findings.some((f) => f.includes("fresh/TECH.md")));
  });
  withRoot({ fresh: SUBSTANTIVE }, (root) => {
    const result = checkComplexityTracking(
      root,
      ["docs/specs/fresh/PRODUCT.md", "docs/specs/fresh/TECH.md"],
      { newSpecs: ["fresh"] },
    );
    assert.equal(result.requiresSubstantive, true);
    assert.deepEqual(result.findings, []);
  });
});
