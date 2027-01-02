#!/usr/bin/env node
// Asserts that the Tauri updater manifest (latest.json) matches the artifacts
// it points at. Structural only: real signature verification belongs to the
// updater plugin, which checks the payload against plugins.updater.pubkey.
// Botched manifests are invisible until an update fails, so the release job
// runs this after scripts/build-updater-manifest.ps1.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export const TARGET = "windows-x86_64";
export const MANIFEST_NAME = "latest.json";
export const KEY_ENV_HINT = "TAURI_SIGNING_PRIVATE_KEY";

// Minimum decoded length of a minisign Ed25519 signature (64-byte signature
// plus the 2-byte algorithm marker).
const MIN_SIGNATURE_BYTES = 64;

const VERSION_RE = /^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$/;

function readJson(path) {
  return JSON.parse(readFileSync(path, "utf8"));
}

export function base64Decodes(value) {
  if (typeof value !== "string" || value.length === 0) return false;
  if (!/^[A-Za-z0-9+/=\r\n]+$/.test(value)) return false;
  const buffer = Buffer.from(value.replace(/\s+/g, ""), "base64");
  return buffer.length > 0;
}

/**
 * Tauri writes a minisign signature file: a comment line, then the base64
 * signature. Returns an error message, or null when the shape looks right.
 */
export function signatureShapeError(signature, source) {
  const lines = String(signature)
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
  if (lines.length < 2) {
    return `${source}: signature is not a minisign block (expected a comment line and a base64 signature)`;
  }
  if (!lines[0].startsWith("untrusted comment:")) {
    return `${source}: signature is missing the minisign "untrusted comment:" header`;
  }
  if (!base64Decodes(lines[1])) {
    return `${source}: signature body is not valid base64`;
  }
  const decoded = Buffer.from(lines[1], "base64");
  if (decoded.length < MIN_SIGNATURE_BYTES) {
    return `${source}: signature body decodes to ${decoded.length} bytes, expected at least ${MIN_SIGNATURE_BYTES}`;
  }
  return null;
}

function listInstallers(dir) {
  return readdirSync(dir)
    .filter((name) => name.toLowerCase().endsWith(".exe"))
    .sort();
}

/**
 * @param {{ root?: string, dir?: string }} [options]
 *   root is the repository root (for tauri.conf.json), dir the bundle directory.
 * @returns {string[]} human-readable findings; empty means the manifest matches
 *   the artifacts.
 */
export function checkUpdaterManifest(options = {}) {
  const root = options.root ?? join(dirname(fileURLToPath(import.meta.url)), "..");
  const dir =
    options.dir ??
    join(root, "apps/desktop/src-tauri/target/release/bundle/nsis");
  const findings = [];

  if (!existsSync(dir)) {
    return [`bundle directory not found: ${dir}`];
  }

  const confPath = join(root, "apps/desktop/src-tauri/tauri.conf.json");
  let conf = null;
  if (!existsSync(confPath)) {
    findings.push(`tauri.conf.json not found: ${confPath}`);
  } else {
    try {
      conf = readJson(confPath);
    } catch (error) {
      findings.push(`tauri.conf.json is not valid JSON: ${error.message}`);
    }
  }

  const manifestPath = join(dir, MANIFEST_NAME);
  if (!existsSync(manifestPath)) {
    findings.push(`${MANIFEST_NAME} not found in ${dir}; run scripts/build-updater-manifest.ps1`);
    return findings;
  }

  let manifest = null;
  try {
    manifest = readJson(manifestPath);
  } catch (error) {
    return [...findings, `${MANIFEST_NAME} is not valid JSON: ${error.message}`];
  }

  const confVersion = typeof conf?.version === "string" ? conf.version : "";
  const version = manifest.version;
  if (typeof version !== "string" || !VERSION_RE.test(version)) {
    findings.push(`${MANIFEST_NAME}: version is missing or not a semantic version (got ${JSON.stringify(version)})`);
  } else if (confVersion && version !== confVersion) {
    findings.push(
      `${MANIFEST_NAME}: version ${version} does not match tauri.conf.json version ${confVersion}`,
    );
  } else if (!confVersion) {
    findings.push(`${MANIFEST_NAME}: cannot compare version, tauri.conf.json has no version`);
  }

  if (typeof manifest.notes !== "string") {
    findings.push(`${MANIFEST_NAME}: notes must be a string`);
  }
  if (typeof manifest.pub_date !== "string" || Number.isNaN(Date.parse(manifest.pub_date))) {
    findings.push(
      `${MANIFEST_NAME}: pub_date must be an ISO timestamp (got ${JSON.stringify(manifest.pub_date)})`,
    );
  }

  const platforms = manifest.platforms;
  if (platforms === null || typeof platforms !== "object" || Array.isArray(platforms)) {
    findings.push(`${MANIFEST_NAME}: platforms must be an object`);
    return findings;
  }
  const platform = platforms[TARGET];
  if (platform === null || typeof platform !== "object" || Array.isArray(platform)) {
    findings.push(
      `${MANIFEST_NAME}: platforms.${TARGET} is missing (found ${Object.keys(platforms).join(", ") || "none"})`,
    );
    return findings;
  }

  const installers = listInstallers(dir);
  if (installers.length !== 1) {
    findings.push(
      `expected exactly one installer (*.exe) in ${dir}, found ${installers.length}: ${installers.join(", ") || "none"}`,
    );
  }
  const installerName =
    version && VERSION_RE.test(version) ? `Siduo_${version}_x64-setup.exe` : "";
  if (installerName && installers.length === 1 && installers[0] !== installerName) {
    findings.push(
      `installer name ${installers[0]} does not match the manifest version (expected ${installerName})`,
    );
  }

  const url = platform.url;
  if (typeof url !== "string" || !url.startsWith("https://")) {
    findings.push(`${MANIFEST_NAME}: platforms.${TARGET}.url must be an https URL`);
  } else {
    const urlName = decodeURIComponent(url.slice(url.lastIndexOf("/") + 1));
    if (installers.length === 1 && urlName !== installers[0]) {
      findings.push(
        `${MANIFEST_NAME}: url points at ${urlName} but the bundle contains ${installers[0]}`,
      );
    }
  }

  const signature = platform.signature;
  if (typeof signature !== "string" || signature.trim().length === 0) {
    findings.push(
      `${MANIFEST_NAME}: platforms.${TARGET}.signature is empty. The build had no ${KEY_ENV_HINT}, so Tauri produced no .sig file; the updater cannot verify this release and must not be published`,
    );
  } else {
    const shapeError = signatureShapeError(signature, `${MANIFEST_NAME}: platforms.${TARGET}.signature`);
    if (shapeError) findings.push(shapeError);
  }

  if (installers.length === 1) {
    const installerPath = join(dir, installers[0]);
    const stats = statSync(installerPath);
    if (stats.size === 0) {
      findings.push(`installer ${installers[0]} is empty`);
    }
    const sigPath = `${installerPath}.sig`;
    if (!existsSync(sigPath)) {
      findings.push(
        `${installers[0]}.sig is missing: ${KEY_ENV_HINT} was not available, so the release is unsigned for the updater`,
      );
    } else {
      const sigContent = readFileSync(sigPath, "utf8").trim();
      if (typeof signature === "string" && signature.trim() !== sigContent) {
        findings.push(
          `${MANIFEST_NAME}: signature does not match the contents of ${installers[0]}.sig (stale manifest?)`,
        );
      }
    }
  }

  const pubkey = conf?.plugins?.updater?.pubkey;
  if (typeof pubkey !== "string" || !base64Decodes(pubkey)) {
    findings.push("tauri.conf.json: plugins.updater.pubkey is missing or not base64");
  }

  return findings;
}

const invokedDirectly =
  process.argv[1] &&
  pathToFileURL(resolve(process.argv[1])).href.toLowerCase() ===
    pathToFileURL(fileURLToPath(import.meta.url)).href.toLowerCase();

if (invokedDirectly) {
  const dirIndex = process.argv.indexOf("--dir");
  const rootIndex = process.argv.indexOf("--root");
  const options = {};
  if (dirIndex !== -1) options.dir = resolve(process.argv[dirIndex + 1]);
  if (rootIndex !== -1) options.root = resolve(process.argv[rootIndex + 1]);
  const findings = checkUpdaterManifest(options);
  if (findings.length > 0) {
    for (const finding of findings) {
      console.error(`error: ${finding}`);
    }
    process.exit(1);
  }
  console.log("updater manifest ok");
}
