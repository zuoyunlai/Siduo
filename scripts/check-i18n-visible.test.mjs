import test from "node:test";
import assert from "node:assert/strict";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  BASELINE_FILE,
  buildBaselineEntries,
  fingerprintOf,
  normalizeText,
  readBaseline,
  runCheck,
  scanRepository,
  scanTs,
  scanTsLiterals,
  scanTsx,
} from "./check-i18n-visible.mjs";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");

function makeFixture(t, files = {}, baseline = null) {
  const root = mkdtempSync(join(tmpdir(), "i18n-visible-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const [rel, content] of Object.entries(files)) {
    const full = join(root, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content, "utf8");
  }
  if (baseline !== null) {
    const full = join(root, BASELINE_FILE);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, JSON.stringify(baseline, null, 2), "utf8");
  }
  return root;
}

function baselineOf(entries) {
  return { version: 1, entries };
}

test("flags untranslated JSX text in .tsx", (t) => {
  const root = makeFixture(t, {
    "ui/src/components/Sample.tsx":
      "export function Sample() {\n  return <p>未翻译文本</p>;\n}\n",
  });
  const { tsxHits, tsHits } = scanRepository(root);
  assert.equal(tsHits.length, 0);
  assert.equal(tsxHits.length, 1);
  assert.equal(tsxHits[0].type, "jsx-text");
  assert.equal(tsxHits[0].file, "ui/src/components/Sample.tsx");
  assert.equal(tsxHits[0].line, 2);
  assert.match(tsxHits[0].text, /未翻译文本/);

  const result = runCheck({ repoRoot: root, baselinePath: join(root, BASELINE_FILE) });
  assert.equal(result.exitCode, 1);
  assert.equal(result.findings.length, 1);
  assert.equal(result.findings[0].reason, "tsx");
});

test("flags raw Chinese visible attributes in .tsx", () => {
  const hits = scanTsx(
    "ui/src/components/Sample.tsx",
    [
      "export function Sample() {",
      '  return <input title="提示" aria-label={t("已翻译")} placeholder={`请输入`} />;',
      "}",
    ].join("\n"),
  );
  assert.equal(hits.length, 2);
  assert.deepEqual(
    hits.map((hit) => [hit.type, hit.text]),
    [
      ["jsx-attr", "提示"],
      ["jsx-attr", "请输入"],
    ],
  );
  assert.equal(hits[0].line, 2);
});

test("exempts t()/translate() wrapped JSX text and attributes", () => {
  const hits = scanTsx(
    "ui/src/components/Sample.tsx",
    [
      "export function Sample() {",
      '  return <p title={translate("标题")} aria-label={t("标签")}>{t("正文")}{translate("更多")}</p>;',
      "}",
    ].join("\n"),
  );
  assert.deepEqual(hits, []);
});

test("flags TS visible sink literals and ignores translated sinks", () => {
  const hits = scanTs(
    "ui/src/sample.ts",
    [
      "export const sample = {",
      '  message: "读取失败",',
      '  error: t("已翻译"),',
      '  notice: translate("已翻译"),',
      "};",
    ].join("\n"),
  );
  assert.equal(hits.length, 1);
  assert.equal(hits[0].type, "ts-sink");
  assert.equal(hits[0].line, 2);
  assert.equal(hits[0].text, "读取失败");
});

test("flags new Error with Chinese literal and exempts new Error(t())", () => {
  const hits = scanTs(
    "ui/src/sample.ts",
    [
      'throw new Error("出错了");',
      'const ok = new Error(t("已翻译"));',
      "const templated = new Error(`操作 ${name} 失败`);",
    ].join("\n"),
  );
  assert.equal(hits.length, 2);
  assert.equal(hits[0].text, "出错了");
  assert.equal(hits[0].line, 1);
  assert.equal(hits[1].text, "操作 ${name} 失败");
  assert.equal(hits[1].line, 3);
});

test("flags any unwrapped Chinese literal in .ts including non-sink key tables", () => {
  const hits = scanTsLiterals(
    "ui/src/sample.ts",
    [
      'const label = "未翻译标签";',
      'const ok = t("已翻译");',
      'const ok2 = translate(`已翻译 ${value}`);',
      'const table = { labelKey: "键表" };',
      "const pattern = /^[\\u4e00-\\u9fff]+$/;",
    ].join("\n"),
  );
  assert.deepEqual(
    hits.map((hit) => [hit.type, hit.text]),
    [
      ["ts-literal", "未翻译标签"],
      ["ts-literal", "键表"],
    ],
  );
});

test("non-sink .ts literals use the shrink-only baseline too", (t) => {
  const root = makeFixture(
    t,
    { "ui/src/a.ts": 'export const label = "旧键表";\n' },
    baselineOf([
      {
        fingerprint: fingerprintOf("ui/src/a.ts", "ts-literal", "旧键表"),
        count: 1,
      },
    ]),
  );
  const old = runCheck({ repoRoot: root });
  assert.equal(old.exitCode, 0);
  assert.equal(old.baselinedOccurrences, 1);
  writeFileSync(
    join(root, "ui/src/a.ts"),
    'export const label = "旧键表";\nexport const extra = "新增中文";\n',
    "utf8",
  );
  const added = runCheck({ repoRoot: root });
  assert.equal(added.exitCode, 1);
  assert.equal(added.findings[0].type, "ts-literal");
  assert.equal(added.findings[0].text, "新增中文");
});

test("skips comments and translated template expressions", () => {
  const tsHits = scanTs(
    "ui/src/sample.ts",
    [
      '// error: "注释里的中文"',
      '/* notice: "块注释里的中文" */',
      'const a = { title: `${t("已翻译")} suffix` };',
      'const b = { message: "only english" };',
    ].join("\n"),
  );
  assert.deepEqual(tsHits, []);

  const tsxHits = scanTsx(
    "ui/src/Sample.tsx",
    [
      "export function Sample() {",
      '  // <p>注释里的中文</p>',
      "  return (",
      "    <p>",
      '      {/* 注释 */}',
      '      {t("已翻译")}',
      "    </p>",
      "  );",
      "}",
    ].join("\n"),
  );
  assert.deepEqual(tsxHits, []);
});

test("allows old entries from baseline", (t) => {
  const root = makeFixture(
    t,
    { "ui/src/a.ts": 'export const a = { message: "旧文案" };\n' },
    baselineOf([{ fingerprint: "ui/src/a.ts|ts-sink|旧文案", count: 1 }]),
  );
  const result = runCheck({ repoRoot: root });
  assert.equal(result.exitCode, 0);
  assert.equal(result.findings.length, 0);
  assert.equal(result.baselinedOccurrences, 1);
});

test("fails on a new unbaselined .ts entry with file:line and text", (t) => {
  const root = makeFixture(
    t,
    { "ui/src/a.ts": 'export const a = { message: "新文案" };\n' },
    baselineOf([]),
  );
  const result = runCheck({ repoRoot: root });
  assert.equal(result.exitCode, 1);
  assert.equal(result.findings.length, 1);
  assert.equal(result.findings[0].file, "ui/src/a.ts");
  assert.equal(result.findings[0].line, 1);
  assert.equal(result.findings[0].text, "新文案");
  assert.equal(result.findings[0].reason, "unbaselined");
});

test("fails when occurrences exceed baseline count", (t) => {
  const root = makeFixture(
    t,
    {
      "ui/src/a.ts": [
        'export const a = { message: "重复文案" };',
        'export const b = { message: "重复文案" };',
      ].join("\n"),
    },
    baselineOf([{ fingerprint: "ui/src/a.ts|ts-sink|重复文案", count: 1 }]),
  );
  const result = runCheck({ repoRoot: root });
  assert.equal(result.exitCode, 1);
  assert.equal(result.findings.length, 1);
  assert.equal(result.findings[0].reason, "baseline-count-exceeded");
  assert.equal(result.findings[0].line, 2);
});

test("allows baseline counts to shrink (only-decrease)", (t) => {
  const root = makeFixture(
    t,
    { "ui/src/a.ts": 'export const a = { message: "旧文案" };\n' },
    baselineOf([{ fingerprint: "ui/src/a.ts|ts-sink|旧文案", count: 2 }]),
  );
  const result = runCheck({ repoRoot: root });
  assert.equal(result.exitCode, 0);
  assert.equal(result.findings.length, 0);
});

test("normalizes template variables in fingerprints", (t) => {
  assert.equal(
    normalizeText("已删除 ${name} 条记录"),
    normalizeText("已删除 ${other.id} 条记录"),
  );
  const root = makeFixture(
    t,
    {
      "ui/src/a.ts": [
        "export const a = { message: `已删除 ${name} 条记录` };",
        "export const b = { message: `已删除 ${other.id} 条记录` };",
      ].join("\n"),
    },
    baselineOf([
      {
        fingerprint: fingerprintOf("ui/src/a.ts", "ts-sink", "已删除 ${name} 条记录"),
        count: 2,
      },
    ]),
  );
  const old = runCheck({ repoRoot: root });
  assert.equal(old.exitCode, 0);

  // One more occurrence with yet another variable name is still the same
  // fingerprint, and now exceeds the allowed count.
  writeFileSync(
    join(root, "ui/src/a.ts"),
    [
      "export const a = { message: `已删除 ${name} 条记录` };",
      "export const b = { message: `已删除 ${other.id} 条记录` };",
      "export const c = { message: `已删除 ${third.value} 条记录` };",
    ].join("\n"),
    "utf8",
  );
  const exceeded = runCheck({ repoRoot: root });
  assert.equal(exceeded.exitCode, 1);
  assert.equal(exceeded.findings.length, 1);
});

test("--write-baseline refuses .tsx hits and writes only clean .ts hits", (t) => {
  const dirty = makeFixture(t, {
    "ui/src/Sample.tsx": "export const X = () => <p>中文</p>;\n",
  });
  const refused = runCheck({ repoRoot: dirty, writeBaseline: true });
  assert.equal(refused.exitCode, 1);
  assert.equal(refused.wroteBaseline, false);
  assert.equal(existsSync(join(dirty, BASELINE_FILE)), false);

  const clean = makeFixture(t, {
    "ui/src/a.ts": 'export const a = { message: "旧文案" };\n',
  });
  const written = runCheck({ repoRoot: clean, writeBaseline: true });
  assert.equal(written.exitCode, 0);
  assert.equal(written.wroteBaseline, true);
  const baseline = readBaseline(join(clean, BASELINE_FILE));
  assert.equal(baseline.version, 1);
  assert.equal(baseline.entries.length, 1);
  assert.equal(baseline.entries[0].count, 1);
  assert.equal(runCheck({ repoRoot: clean }).exitCode, 0);
});

test("rejects .tsx fingerprints in a baseline", (t) => {
  const root = makeFixture(
    t,
    { "ui/src/Sample.tsx": "export const X = () => <p>中文</p>;\n" },
    baselineOf([{ fingerprint: "ui/src/Sample.tsx|jsx-text|中文", count: 1 }]),
  );
  assert.throws(
    () => readBaseline(join(root, BASELINE_FILE)),
    /must not contain \.tsx entries/,
  );
});

test("the real repository passes the visible Chinese check", () => {
  const scan = scanRepository(REPO_ROOT);
  assert.ok(scan.filesScanned > 0);
  assert.deepEqual(scan.tsxHits, []);

  const baseline = readBaseline(join(REPO_ROOT, BASELINE_FILE));
  const allowedOccurrences = baseline.entries.reduce(
    (sum, entry) => sum + entry.count,
    0,
  );
  const totalTs = scan.tsHits.length + scan.tsLiteralHits.length;
  assert.ok(totalTs <= allowedOccurrences);
  assert.equal(scan.tsHits.length, 0);
  assert.ok(scan.tsLiteralHits.length > 0);

  const result = runCheck({ repoRoot: REPO_ROOT });
  assert.equal(result.exitCode, 0);
  assert.equal(result.tsxHits.length, 0);
  assert.equal(result.findings.length, 0);
  assert.equal(result.baselinedOccurrences, totalTs);
  assert.equal(result.baselineEntries, baseline.entries.length);
});

test("buildBaselineEntries is sorted and preserves counts", () => {
  const entries = buildBaselineEntries([
    {
      file: "ui/src/b.ts",
      type: "ts-sink",
      fingerprint: "ui/src/b.ts|ts-sink|二",
      text: "二",
    },
    {
      file: "ui/src/a.ts",
      type: "ts-sink",
      fingerprint: "ui/src/a.ts|ts-sink|一",
      text: "一",
    },
    {
      file: "ui/src/a.ts",
      type: "ts-sink",
      fingerprint: "ui/src/a.ts|ts-sink|一",
      text: "一",
    },
  ]);
  assert.deepEqual(entries, [
    { fingerprint: "ui/src/a.ts|ts-sink|一", count: 2 },
    { fingerprint: "ui/src/b.ts|ts-sink|二", count: 1 },
  ]);
});
