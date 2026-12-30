#!/usr/bin/env node
// Gate for the backend contract layers (ADR 0009 / backend-contract):
// 1. ui/src/backendContract.json is the single manifest (version + unique ids).
// 2. The ACP bridge injects the deep-contract handshake for the bundled
//    sidecar's initialize response from that manifest (include_str! single
//    source); the retired 0078 goose patch must not exist, and external
//    backends must stay on the non-injecting transform.
// 3. patches/goose/capability-map.json maps every patch to a manifest
//    capability ID or a maintenance category with a valid upstream status.
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const manifestPath = path.join(root, "ui", "src", "backendContract.json");
const mapPath = path.join(root, "patches", "goose", "capability-map.json");
const patchDir = path.join(root, "patches", "goose");
const handshakePatch = path.join(patchDir, "0078-deep-contract-handshake.patch");
const bridgeDir = path.join(root, "apps", "desktop", "src-tauri", "src", "acp_bridge");
const payloadPolicyPath = path.join(bridgeDir, "payload_policy.rs");
const localTransportPath = path.join(bridgeDir, "local_transport.rs");
const MAINTENANCE = new Set(["test-format", "upstream-candidate", "bridge-candidate"]);
const UPSTREAM = new Set(["not-submitted", "submitted", "accepted", "merged"]);
// Upstream threads we can be cited by: `owner/repo#number`, e.g. `aaif-goose/goose#11399`.
const UPSTREAM_ISSUE = /^[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+#\d+$/;
// `upstreamIssue` records the upstream thread we engaged with (an issue/PR or
// a thread where we only left a comment or test evidence); `upstreamStatus`
// records what actually landed upstream, so comment-only engagement stays
// `not-submitted` even when `upstreamIssue` is set.

export function checkBackendContract() {
  const errors = [];
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  const contractVersion = String(manifest.contractVersion ?? "");
  if (!/^\d+\.\d+\.\d+$/.test(contractVersion)) {
    errors.push(`manifest: invalid contractVersion '${contractVersion}'`);
  }
  const bridge = Array.isArray(manifest.bridgeCapabilities) ? manifest.bridgeCapabilities : [];
  const deep = Array.isArray(manifest.deepCapabilities) ? manifest.deepCapabilities : [];
  const ids = new Set();
  for (const entry of [...bridge, ...deep]) {
    if (!entry || typeof entry.id !== "string" || !entry.id) {
      errors.push("manifest: capability entry without id");
      continue;
    }
    if (ids.has(entry.id)) errors.push(`manifest: duplicate capability id '${entry.id}'`);
    ids.add(entry.id);
    if (!entry.label) errors.push(`manifest: capability '${entry.id}' lacks label`);
    if (entry.layer !== "bridge" && entry.layer !== "deep") {
      errors.push(`manifest: capability '${entry.id}' has invalid layer '${entry.layer}'`);
    }
    if (!entry.guarantees || typeof entry.guarantees.full !== "string" || !entry.guarantees.full) {
      errors.push(`manifest: capability '${entry.id}' lacks guarantees.full`);
    }
    if (typeof entry.required !== "boolean") {
      errors.push(`manifest: capability '${entry.id}' must declare boolean required`);
    }
    const since = String(entry.sinceContract ?? "");
    if (!/^\d+\.\d+\.\d+$/.test(since)) {
      errors.push(`manifest: capability '${entry.id}' has invalid sinceContract '${since}'`);
    } else if (compareSemver(since, contractVersion) > 0) {
      errors.push(
        `manifest: capability '${entry.id}' sinceContract '${since}' is newer than contractVersion '${contractVersion}'`,
      );
    }
  }
  for (const entry of deep) {
    if (!entry.guarantees?.unavailable) {
      errors.push(`manifest: deep capability '${entry.id}' lacks guarantees.unavailable`);
    }
  }
  const deepIds = deep.map((entry) => entry.id);

  // The bridge must inject the handshake from the manifest for the bundled
  // sidecar only; the goose patch that used to declare it is retired.
  if (fs.existsSync(handshakePatch)) {
    errors.push(
      `bridge: retired handshake patch still exists: ${path.relative(root, handshakePatch)}`,
    );
  }
  let policyText = "";
  try {
    policyText = fs.readFileSync(payloadPolicyPath, "utf8");
  } catch {
    errors.push(`bridge: missing ${path.relative(root, payloadPolicyPath)}`);
  }
  if (policyText) {
    const include = 'include_str!("../../../../../ui/src/backendContract.json")';
    if (!policyText.includes(include)) {
      errors.push(`bridge: payload_policy.rs must embed the manifest via ${include}`);
    }
    for (const field of ["contractVersion", "deepCapabilities", '"deepContract"']) {
      if (!policyText.includes(field)) {
        errors.push(`bridge: payload_policy.rs must derive the handshake field ${field}`);
      }
    }
    if (!/Self::External\s*=>\s*transform_server_payload\(/.test(policyText)) {
      errors.push("bridge: external backends must keep using transform_server_payload (no injection)");
    }
    if (
      !/fn transform_bundled_sidecar_payload[\s\S]*?transform_server_payload\(/.test(policyText)
    ) {
      errors.push(
        "bridge: bundled sidecar transform must run transform_server_payload before injecting",
      );
    }
    if (!/Self::BundledSidecar\s*=>\s*transform_bundled_sidecar_payload\(/.test(policyText)) {
      errors.push("bridge: bundled sidecar mode must use transform_bundled_sidecar_payload");
    }
  }
  let transportText = "";
  try {
    transportText = fs.readFileSync(localTransportPath, "utf8");
  } catch {
    errors.push(`bridge: missing ${path.relative(root, localTransportPath)}`);
  }
  if (transportText) {
    if (!transportText.includes("ServerPayloadMode::BundledSidecar")) {
      errors.push(
        "bridge: local_transport.rs must enable ServerPayloadMode::BundledSidecar in relay_sidecar",
      );
    }
  }

  // Capability ledger: every patch is attributed, no phantom entries.
  const map = JSON.parse(fs.readFileSync(mapPath, "utf8"));
  if (map.contractVersion !== contractVersion) {
    errors.push(`capability map contractVersion '${map.contractVersion}' != manifest '${contractVersion}'`);
  }
  const patchFiles = fs
    .readdirSync(patchDir)
    .filter((name) => name.endsWith(".patch"))
    .sort();
  const mapped = map.patches ?? {};
  const known = new Set(deepIds);
  let privatePatches = 0;
  for (const file of patchFiles) {
    const entry = mapped[file];
    if (!entry) {
      errors.push(`capability map: unmapped patch '${file}'`);
      continue;
    }
    const capabilityId = entry.capabilityId ?? null;
    const maintenance = entry.maintenance ?? null;
    if (Boolean(capabilityId) === Boolean(maintenance)) {
      errors.push(`capability map: '${file}' must set exactly one of capabilityId/maintenance`);
    }
    if (capabilityId) {
      privatePatches += 1;
      if (!known.has(capabilityId)) {
        errors.push(`capability map: '${file}' references unknown capabilityId '${capabilityId}'`);
      }
    }
    if (maintenance && !MAINTENANCE.has(maintenance)) {
      errors.push(`capability map: '${file}' has unknown maintenance category '${maintenance}'`);
    }
    if (!UPSTREAM.has(entry.upstreamStatus)) {
      errors.push(`capability map: '${file}' has invalid upstreamStatus '${entry.upstreamStatus}'`);
    }
    if (entry.upstreamIssue !== undefined && !UPSTREAM_ISSUE.test(entry.upstreamIssue)) {
      errors.push(
        `capability map: '${file}' has invalid upstreamIssue '${entry.upstreamIssue}' (expected owner/repo#number)`,
      );
    }
    if (entry.upstreamStatus === "accepted" || entry.upstreamStatus === "merged") {
      if (!entry.upstreamIssue) {
        errors.push(
          `capability map: '${file}' is '${entry.upstreamStatus}' upstream but records no upstreamIssue`,
        );
      }
    }
  }
  for (const file of Object.keys(mapped)) {
    if (!patchFiles.includes(file)) {
      errors.push(`capability map: '${file}' has no matching patch file`);
    }
  }
  return { errors, patchCount: patchFiles.length, privatePatches, deepCapabilities: deepIds.length };
}

function compareSemver(left, right) {
  const leftParts = String(left).split(".").map(Number);
  const rightParts = String(right).split(".").map(Number);
  for (let index = 0; index < 3; index += 1) {
    const diff = (leftParts[index] || 0) - (rightParts[index] || 0);
    if (diff !== 0) return diff > 0 ? 1 : -1;
  }
  return 0;
}

const result = checkBackendContract();
if (result.errors.length > 0) {
  for (const error of result.errors) console.error(`backend-contract: ${error}`);
  process.exit(1);
}
console.log(
  `backend-contract ok: ${result.deepCapabilities} deep capabilities, ${result.patchCount} patches attributed (${result.privatePatches} private in-process)`,
);
