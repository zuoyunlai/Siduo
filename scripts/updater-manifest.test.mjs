import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import {
  KEY_ENV_HINT,
  TARGET,
  checkUpdaterManifest,
  signatureShapeError,
  base64Decodes,
} from "./check-updater-manifest.mjs";

const VERSION = "0.6.1";
const SIGNATURE_BODY = Buffer.alloc(74, 7).toString("base64");
const OTHER_SIGNATURE_BODY = Buffer.alloc(74, 9).toString("base64");
const SIGNATURE = `untrusted comment: signature from tauri secret key\n${SIGNATURE_BODY}\n`;
const OTHER_SIGNATURE = `untrusted comment: signature from tauri secret key\n${OTHER_SIGNATURE_BODY}\n`;

const installerName = (version) => `Siduo_${version}_x64-setup.exe`;

function makeFixture(options = {}) {
  const {
    version = VERSION,
    manifestVersion = version,
    signature = SIGNATURE,
    sigContent = SIGNATURE,
    urlName = installerName(version),
    extraInstaller = false,
    omitSig = false,
    platforms,
  } = options;

  const root = mkdtempSync(join(tmpdir(), "siduo-updater-"));
  const appDir = join(root, "apps", "desktop", "src-tauri");
  const dir = join(appDir, "target", "release", "bundle", "nsis");
  mkdirSync(dir, { recursive: true });

  writeFileSync(
    join(appDir, "tauri.conf.json"),
    JSON.stringify({
      version,
      plugins: {
        updater: {
          pubkey: Buffer.from("untrusted comment: minisign public key: test\nRWQtest").toString("base64"),
          endpoints: ["https://github.com/zuoyunlai/Siduo/releases/latest/download/latest.json"],
        },
      },
    }),
  );

  writeFileSync(join(dir, installerName(version)), "installer-bytes");
  if (extraInstaller) writeFileSync(join(dir, "Siduo_0.0.0_x64-setup.exe"), "old-installer");
  if (!omitSig) writeFileSync(join(dir, `${installerName(version)}.sig`), `${sigContent}\n`);

  const manifest = {
    version: manifestVersion,
    notes: `Siduo v${manifestVersion}`,
    pub_date: "2027-01-01T00:00:00Z",
    platforms: platforms ?? {
      [TARGET]: {
        signature,
        url: `https://github.com/zuoyunlai/Siduo/releases/download/v${manifestVersion}/${urlName}`,
      },
    },
  };
  writeFileSync(join(dir, "latest.json"), JSON.stringify(manifest, null, 2));

  return { root, dir };
}

function withFixture(options, body) {
  return (t) => {
    const fixture = makeFixture(options);
    t.after(() => rmSync(fixture.root, { recursive: true, force: true }));
    body(fixture, t);
  };
}

test(
  "accepts a manifest that matches the built artifacts",
  withFixture({}, ({ root, dir }) => {
    assert.deepEqual(checkUpdaterManifest({ root, dir }), []);
  }),
);

test(
  "reports a manifest version that drifted from tauri.conf.json",
  withFixture({ manifestVersion: "0.6.2" }, ({ root, dir }) => {
    const findings = checkUpdaterManifest({ root, dir });
    assert.ok(
      findings.some((finding) => finding.includes("does not match tauri.conf.json version")),
      findings.join("\n"),
    );
    assert.ok(
      findings.some((finding) => finding.includes("installer name")),
      findings.join("\n"),
    );
  }),
);

test(
  "reports a url that points at a different asset",
  withFixture({ urlName: "Siduo_0.6.0_x64-setup.exe" }, ({ root, dir }) => {
    const findings = checkUpdaterManifest({ root, dir });
    assert.ok(
      findings.some((finding) => finding.includes("url points at Siduo_0.6.0_x64-setup.exe")),
      findings.join("\n"),
    );
  }),
);

test(
  "reports a signature that does not match the .sig file",
  withFixture({ sigContent: OTHER_SIGNATURE }, ({ root, dir }) => {
    const findings = checkUpdaterManifest({ root, dir });
    assert.ok(
      findings.some((finding) => finding.includes("does not match the contents of")),
      findings.join("\n"),
    );
  }),
);

test(
  "explains that an empty signature comes from a missing updater key",
  withFixture({ signature: "", omitSig: true }, ({ root, dir }) => {
    const findings = checkUpdaterManifest({ root, dir });
    assert.ok(
      findings.some(
        (finding) =>
          finding.includes("signature is empty") && finding.includes(KEY_ENV_HINT),
      ),
      findings.join("\n"),
    );
    assert.ok(
      findings.some((finding) => finding.includes(".sig is missing") && finding.includes(KEY_ENV_HINT)),
      findings.join("\n"),
    );
  }),
);

test(
  "reports a missing .sig even when the manifest carries a signature",
  withFixture({ omitSig: true }, ({ root, dir }) => {
    const findings = checkUpdaterManifest({ root, dir });
    assert.ok(
      findings.some((finding) => finding.includes(".sig is missing")),
      findings.join("\n"),
    );
  }),
);

test(
  "rejects a non-ASCII installer name",
  withFixture({ urlName: "司舵_0.6.1_x64-setup.exe" }, ({ root, dir }, t) => {
    rmSync(join(dir, installerName(VERSION)));
    writeFileSync(join(dir, "司舵_0.6.1_x64-setup.exe"), "installer-bytes");
    const findings = checkUpdaterManifest({ root, dir });
    assert.ok(
      findings.some((finding) => finding.includes("does not match the manifest version")),
      findings.join("\n"),
    );
  }),
);

test(
  "rejects a bundle with more than one installer",
  withFixture({ extraInstaller: true }, ({ root, dir }) => {
    const findings = checkUpdaterManifest({ root, dir });
    assert.ok(
      findings.some((finding) => finding.includes("expected exactly one installer")),
      findings.join("\n"),
    );
  }),
);

test(
  "reports a manifest without the windows-x86_64 platform",
  withFixture(
    { platforms: { "darwin-aarch64": { signature: SIGNATURE, url: "https://example.test/a" } } },
    ({ root, dir }) => {
      const findings = checkUpdaterManifest({ root, dir });
      assert.ok(
        findings.some((finding) => finding.includes(`platforms.${TARGET} is missing`)),
        findings.join("\n"),
      );
    },
  ),
);

test(
  "fails when latest.json was never generated",
  (t) => {
    const fixture = makeFixture();
    t.after(() => rmSync(fixture.root, { recursive: true, force: true }));
    rmSync(join(fixture.dir, "latest.json"));
    const findings = checkUpdaterManifest({ root: fixture.root, dir: fixture.dir });
    assert.ok(
      findings.some((finding) => finding.includes("latest.json not found")),
      findings.join("\n"),
    );
  },
);

test("signature shape check accepts minisign output and rejects look-alikes", () => {
  assert.equal(signatureShapeError(SIGNATURE, "field"), null);
  assert.match(signatureShapeError("hello", "field"), /not a minisign block/);
  assert.match(
    signatureShapeError(`some comment\n${SIGNATURE_BODY}`, "field"),
    /untrusted comment:/,
  );
  assert.match(
    signatureShapeError(`untrusted comment: x\n${Buffer.alloc(8, 1).toString("base64")}`, "field"),
    /expected at least 64/,
  );
  assert.match(signatureShapeError("untrusted comment: x\nnot base64 %%%", "field"), /not valid base64/);
});

test("base64Decodes rejects empty and non-base64 input", () => {
  assert.equal(base64Decodes(""), false);
  assert.equal(base64Decodes("%%%"), false);
  assert.equal(base64Decodes(Buffer.from("hello").toString("base64")), true);
});

test("the manifest generator keeps the ASCII and version guards", () => {
  const generator = readFileSync(new URL("./build-updater-manifest.ps1", import.meta.url), "utf8");
  assert.match(generator, /installer filename is not ASCII/);
  assert.match(generator, /Siduo_\$\{version\}_x64-setup\.exe/);
  assert.match(generator, /does not match the tauri\.conf\.json version/);
  assert.match(generator, /TAURI_SIGNING_PRIVATE_KEY/);
  assert.match(generator, /Write-Warning/);
  assert.match(generator, /'windows-x86_64'/);
  assert.match(generator, /pub_date/);
  assert.match(generator, /UTF8Encoding\(\$false\)/);
});

test("the installer build refuses to default to an unsigned package", () => {
  const installer = readFileSync(new URL("./build-installer.ps1", import.meta.url), "utf8");
  assert.match(installer, /\[switch\]\$Unsigned/);
  assert.match(installer, /Refusing to build an unsigned installer/);
  assert.match(installer, /SIDUO_WINDOWS_CERT_THUMBPRINT/);
  assert.match(installer, /SIDUO_WINDOWS_SIGN_COMMAND/);
  assert.match(installer, /Get-AuthenticodeSignature/);
  assert.match(installer, /signing: unsigned/);
  assert.match(installer, /-ne 'Valid'/);
});
