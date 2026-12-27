import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const source = readFileSync(
  new URL("../.github/workflows/release.yml", import.meta.url),
  "utf8",
);
const installerScript = readFileSync(
  new URL("../scripts/build-installer.ps1", import.meta.url),
  "utf8",
);

test("preview release is deleted and recreated before publishing assets", () => {
  const deleteAt = source.indexOf("Delete previous preview release");
  const publishAt = source.indexOf("Publish release");
  assert.ok(deleteAt > 0, "preview cleanup step is missing");
  assert.ok(publishAt > deleteAt, "preview cleanup must run before publish");
  const step = source.slice(deleteAt, publishAt);
  assert.match(step, /if:\s*\$\{\{\s*inputs\.channel == 'preview'\s*\}\}/);
  assert.match(step, /gh release delete preview/);
  assert.match(step, /--cleanup-tag/);
});

test("stable release assets remain non-overwritable", () => {
  assert.match(source, /overwrite_files:\s*false/);
  assert.doesNotMatch(source, /overwrite_files:\s*true/);
});

test("installer artifacts are normalized to ASCII before publishing", () => {
  assert.match(installerScript, /Siduo_\$\{version\}_x64-setup\.exe/);
  assert.match(installerScript, /Rename-Item -LiteralPath \$installer\.FullName -NewName \$installerName/);
  const manifestAt = source.indexOf("Compose updater manifest");
  const guardAt = source.indexOf("installer filename is not ASCII");
  assert.ok(manifestAt > 0, "manifest step is missing");
  assert.ok(guardAt > manifestAt, "ASCII filename guard must live in the manifest step");
});
