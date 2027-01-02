import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { checkDocFacts } from "./check-doc-facts.mjs";

const BASELINE = {
  schemaVersion: 1,
  date: "2026-12-26",
  patches: 2,
  added: 1234,
  removed: 56,
  oiKitPatches: 1,
  stateMachinePatches: 1,
  bothPatches: 0,
  internalUnion: 1,
  privateInProcessPatches: 1,
  privateInProcessAdded: 1000,
  privateInProcessRemoved: 40,
  privateInProcessProductionAdded: 600,
  privateInProcessTestAdded: 400,
};

const ADR = [
  "# ADR 0009",
  "当前以 2 个补丁承载（+1,234 / −56 行，1/2 触达内部层；私有进程内 1 个 / +1,000 / −40，其中生产 600 / 测试 400），覆盖 2/2 补丁归属。",
].join("\n");

const PATCH_TABLE = [
  "## 补丁一览",
  "",
  "| 编号 | 内容 |",
  "|------|------|",
  "| 0001 | 第一个补丁 |",
  "| 0002 | 第二个补丁 |",
  "",
  "## 使用",
  "| 0001 | 这个表不在补丁一览里 |",
].join("\n");

const SPECS_INDEX = [
  "# 规格文档约定",
  "",
  "| 目录 | 状态 | 内容 |",
  "|---|---|---|",
  "| `foo/` | 已实现 | Foo 规格 |",
  "| `bar/` | 草稿 | Bar 规格 |",
].join("\n");

function writeFixture(files) {
  const root = mkdtempSync(join(tmpdir(), "doc-facts-"));
  const all = {
    "scripts/patch-weight-baseline.json": JSON.stringify(BASELINE, null, 2),
    "docs/adr/0009-backend-contract-layers.md": ADR,
    "patches/goose/0001-alpha.patch": "diff",
    "patches/goose/0002-beta.patch": "diff",
    "patches/goose/README.md": PATCH_TABLE,
    "docs/specs/foo/PRODUCT.md": "# Foo\n\n- 状态：已实现\n",
    "docs/specs/bar/PRODUCT.md": "# Bar\n\n- 状态：草稿\n",
    "docs/specs/_template/PRODUCT.md": "# Template\n\n- 状态：草稿\n",
    "docs/specs/README.md": SPECS_INDEX,
    ...files,
  };
  for (const [rel, content] of Object.entries(all)) {
    if (content === null) continue;
    const full = join(root, rel);
    mkdirSync(join(full, ".."), { recursive: true });
    writeFileSync(full, content);
  }
  return root;
}

function withFixture(files, run) {
  const root = writeFixture(files);
  try {
    return run(root);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test("reports no findings on a consistent fixture", () => {
  withFixture({}, (root) => {
    assert.deepEqual(checkDocFacts(root), []);
  });
});

test("accepts thousands separators or plain digits in ADR 0009", () => {
  withFixture(
    {
      "docs/adr/0009-backend-contract-layers.md": ADR.replace(
        "1,234",
        "1234",
      ).replace("1,000", "1000"),
    },
    (root) => {
      assert.deepEqual(checkDocFacts(root), []);
    },
  );
});

test("fails when ADR 0009 patch statistics drift from the baseline", () => {
  withFixture(
    {
      "docs/adr/0009-backend-contract-layers.md": ADR.replace(
        "1,234",
        "9,999",
      ).replace("覆盖 2/2", "覆盖 9/9"),
    },
    (root) => {
      const findings = checkDocFacts(root);
      assert.ok(findings.some((f) => f.includes("added=1234")));
      assert.ok(findings.some((f) => f.includes("coverage ratio 2/2")));
    },
  );
});

test("fails when the baseline file is missing or invalid", () => {
  withFixture({ "scripts/patch-weight-baseline.json": "{bad" }, (root) => {
    const findings = checkDocFacts(root);
    assert.ok(findings.some((f) => f.includes("invalid JSON")));
  });
});

test("fails when the README patch table misses a patch", () => {
  withFixture(
    {
      "patches/goose/README.md": PATCH_TABLE.replace(
        "| 0002 | 第二个补丁 |\n",
        "",
      ),
    },
    (root) => {
      const findings = checkDocFacts(root);
      assert.ok(findings.some((f) => f.includes("missing 0002")));
    },
  );
});

test("fails when the README patch table lists extra or duplicate patches", () => {
  withFixture(
    {
      "patches/goose/README.md": PATCH_TABLE.replace(
        "| 0002 | 第二个补丁 |",
        "| 0002 | 第二个补丁 |\n| 0002 | 重复 |\n| 0099 | 不存在 |",
      ),
    },
    (root) => {
      const findings = checkDocFacts(root);
      assert.ok(findings.some((f) => f.includes("lists 0002 2 times")));
      assert.ok(findings.some((f) => f.includes("unknown patch 0099")));
    },
  );
});

test("fails when the specs index misses or invents a directory", () => {
  withFixture(
    {
      "docs/specs/README.md": SPECS_INDEX.replace("| `bar/` | 草稿 | Bar 规格 |", "| `baz/` | 草稿 | Baz 规格 |"),
    },
    (root) => {
      const findings = checkDocFacts(root);
      assert.ok(findings.some((f) => f.includes("missing bar/")));
      assert.ok(findings.some((f) => f.includes("non-existent directory baz/")));
    },
  );
});

test("fails when the specs index status disagrees with PRODUCT.md", () => {
  withFixture(
    {
      "docs/specs/README.md": SPECS_INDEX.replace("| `bar/` | 草稿 |", "| `bar/` | 已实现 |"),
    },
    (root) => {
      const findings = checkDocFacts(root);
      assert.ok(findings.some((f) => f.includes("status for bar/")));
    },
  );
});
