import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import {
  MIN_COMPLEXITY_CHARS,
  checkComplexityTracking,
  detectNewSourceDirs,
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

test("a new source directory triggers substantive complexity tracking", () => {
  withRoot({ alpha: "无。", beta: SUBSTANTIVE }, (root) => {
    const failed = checkComplexityTracking(
      root,
      ["ui/src/newdir/Example.ts", "docs/specs/alpha/TECH.md"],
      { newSourceDirs: ["ui/src/newdir"] },
    );
    assert.equal(failed.requiresSubstantive, true);
    assert.ok(
      failed.findings.some((f) => f.includes("new source directory")),
    );
    assert.ok(failed.findings.some((f) => f.includes("ui/src/newdir")));

    const passed = checkComplexityTracking(
      root,
      ["ui/src/newdir/Example.ts", "docs/specs/beta/TECH.md"],
      { newSourceDirs: ["ui/src/newdir"] },
    );
    assert.equal(passed.requiresSubstantive, true);
    assert.deepEqual(passed.findings, []);
  });
});

test("dependabot branch with only lock files changed is exempt from the gate", () => {
  withRoot({ alpha: "无。" }, (root) => {
    const result = checkComplexityTracking(
      root,
      ["apps/desktop/src-tauri/Cargo.lock", "ui/package-lock.json"],
      { branch: "dependabot/cargo/apps/desktop/src-tauri/libc-0.2.192" },
    );
    assert.equal(result.dependabotExempt, true);
    assert.equal(result.requiresSubstantive, false);
    assert.deepEqual(result.findings, []);
  });
});

test("dependabot branch touching source files is NOT exempt", () => {
  withRoot({ alpha: "无。" }, (root) => {
    const result = checkComplexityTracking(
      root,
      [
        "apps/desktop/src-tauri/Cargo.lock",
        "ui/src/components/Example.tsx",
      ],
      { branch: "dependabot/npm_and_yarn/ui/some-dep-1.0.0" },
    );
    assert.equal(result.dependabotExempt, false);
    assert.equal(result.requiresSubstantive, true);
    assert.ok(result.findings.length > 0);
  });
});

test("dependabot branch with no dependency files changed is NOT exempt", () => {
  withRoot({ alpha: "无。" }, (root) => {
    const result = checkComplexityTracking(
      root,
      ["ui/src/components/Example.tsx"],
      { branch: "dependabot/npm_and_yarn/ui/some-dep-1.0.0" },
    );
    assert.equal(result.dependabotExempt, false);
    assert.equal(result.requiresSubstantive, false);
  });
});

test("non-dependabot branch still requires substantive complexity for lock bumps", () => {
  withRoot({ alpha: "无。" }, (root) => {
    const result = checkComplexityTracking(
      root,
      ["apps/desktop/src-tauri/Cargo.lock"],
      { branch: "feat/some-feature" },
    );
    assert.equal(result.dependabotExempt, false);
    assert.equal(result.requiresSubstantive, true);
    assert.ok(result.findings.length > 0);
  });
});

test("detectNewSourceDirs compares implied directories with the base ref", () => {
  const root = mkdtempSync(join(tmpdir(), "complexity-dirs-"));
  try {
    const git = (...args) =>
      execFileSync("git", args, { cwd: root, encoding: "utf8" });
    git("init", "-q", "-b", "main");
    git("config", "user.email", "test@example.com");
    git("config", "user.name", "test");
    mkdirSync(join(root, "ui", "src", "existing"), { recursive: true });
    writeFileSync(join(root, "ui", "src", "existing", "a.ts"), "x\n");
    mkdirSync(join(root, "apps", "desktop", "src-tauri", "src"), {
      recursive: true,
    });
    writeFileSync(
      join(root, "apps", "desktop", "src-tauri", "src", "lib.rs"),
      "fn main() {}\n",
    );
    git("add", ".");
    git("commit", "-q", "-m", "base");
    assert.deepEqual(
      detectNewSourceDirs(
        root,
        [
          "ui/src/existing/a.ts",
          "ui/src/newdir/b.ts",
          "apps/desktop/src-tauri/src/fresh/c.rs",
          "docs/specs/x/TECH.md",
        ],
        "HEAD",
      ),
      ["apps/desktop/src-tauri/src/fresh", "ui/src/newdir"],
    );
    assert.equal(detectNewSourceDirs(root, ["ui/src/existing/a.ts"], "HEAD").length, 0);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
