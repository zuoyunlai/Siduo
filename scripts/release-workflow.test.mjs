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
const manifestScript = readFileSync(
  new URL("../scripts/build-updater-manifest.ps1", import.meta.url),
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
  // The guard moved out of the workflow YAML into the manifest script so it can
  // run locally too; keep asserting it exists and runs before the manifest.
  assert.match(manifestScript, /installer filename is not ASCII/);
  const manifestAt = source.indexOf("Compose updater manifest");
  const checkerAt = source.indexOf("node scripts/check-updater-manifest.mjs");
  assert.ok(manifestAt > 0, "manifest step is missing");
  assert.ok(checkerAt > manifestAt, "manifest must be verified right after it is generated");
  assert.match(
    source.slice(manifestAt, checkerAt),
    /\.\/scripts\/build-updater-manifest\.ps1/,
  );
});

test("an unsigned installer is an explicit, non-stable choice", () => {
  const modeAt = source.indexOf("Resolve signing mode");
  const buildAt = source.indexOf("Build installer");
  assert.ok(modeAt > 0, "signing mode step is missing");
  assert.ok(buildAt > modeAt, "signing mode must be resolved before the installer is built");
  const step = source.slice(modeAt, buildAt);
  assert.match(step, /ALLOW_UNSIGNED: \$\{\{ inputs\.allow_unsigned \}\}/);
  assert.match(step, /Release requires Authenticode signing/);
  assert.match(step, /allow_unsigned=true is rejected on the stable channel/);
  assert.match(step, /SIGNING: UNSIGNED/);
  assert.match(source, /allow_unsigned:[\s\S]*?default: false/);
  // The workflow must pass -Unsigned explicitly instead of letting the build
  // script silently skip signing.
  assert.match(source, /\.\/scripts\/build-installer\.ps1 -Unsigned/);
});

test("the build script refuses to skip signing on its own", () => {
  assert.match(installerScript, /\[switch\]\$Unsigned/);
  assert.match(installerScript, /Refusing to build an unsigned installer/);
  assert.doesNotMatch(
    installerScript,
    /if \(\$signing\.Count -gt 0\) \{[\s\S]*?\}\s*else\s*\{[\s\S]*?Write-Warning 'signing: skipped/,
  );
});

test("the updater manifest is required to be signed for the updater", () => {
  assert.match(source, /TAURI_SIGNING_PRIVATE_KEY is required to sign the updater artifact/);
  assert.match(source, /updater signature is missing/);
});
