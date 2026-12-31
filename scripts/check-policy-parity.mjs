#!/usr/bin/env node
// Policy parity gate (tool-governance-gateway FR-001/FR-004, plan §5.4):
//   (a) every upstream vectors-11399 fixture has a host vector with the same
//       command, and the host decision is never weaker than the upstream one;
//   (b) the host vector set covers every built-in rule (except the documented
//       -d/-D collapse), and each vector's rule/decision pair is consistent;
//   (c) rules have a single source: bridge_policy.rs is gone and the DIRECT
//       program table lives only in builtin_rules.json;
//   (d) the sidecar no longer evaluates command policy: the retired patches are
//       absent, no patch adds a policy module, and the reporting seam patch is
//       the only remaining approval surface.
// The per-vector, real-evaluator run is the Rust test
// `governance::policy::tests::host_vectors_match_the_evaluator`; this gate and
// that test must both pass.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export const VECTORS_FILE = "docs/goose/backport-candidates/vectors-host.json";
export const UPSTREAM_DIR = "docs/goose/backport-candidates/vectors-11399";
export const BUILTIN_RULES_FILE = "apps/desktop/src-tauri/src/governance/builtin_rules.json";
const POLICY_FILE = "apps/desktop/src-tauri/src/governance/policy.rs";
const BRIDGE_POLICY_FILE = "apps/desktop/src-tauri/src/bridge_policy.rs";
const SRC_DIR = "apps/desktop/src-tauri/src";
const PATCH_DIR = "patches/goose";
const CAPABILITY_MAP = "patches/goose/capability-map.json";
const GOOSE_TEST_SCRIPT = "scripts/test-goose-patches.ps1";
const SEAM_PATCH = "0081-always-report-tool-approval.patch";
const RETIRED_PATCHES = [
  "0006-command-policy.patch",
  "0076-command-policy-hardening.patch",
  "0035-command-rule-save-fallback.patch",
];
// Distinctive program names of the legacy DIRECT table. They may only appear in
// builtin_rules.json (rule data) and in the parity vectors.
const DIRECT_MARKERS = [
  "diskpart",
  "restart-computer",
  "stop-computer",
  "installutil",
  "takeown",
  "cscript",
  "wscript",
];

export const STRICTNESS = { allow: 1, prompt: 2, forbidden: 3 };
const UPSTREAM_VERDICT = { allow: "allow", ask: "prompt", deny: "forbidden" };

function read(root, rel) {
  const full = join(root, rel);
  if (!existsSync(full)) return null;
  return readFileSync(full, "utf8");
}

/** Upstream fixtures are one-case YAML files; only two scalar fields matter. */
export function parseUpstreamVector(text) {
  const command = text.match(/^command:\s*'(.+)'\s*$/m);
  const verdict = text.match(/^expected_verdict:\s*([a-z]+)\s*$/m);
  return { command: command ? command[1] : null, verdict: verdict ? verdict[1] : null };
}

export function isWeaker(host, upstream) {
  return STRICTNESS[host] < STRICTNESS[upstream];
}

export function checkPolicyParity(root = process.cwd()) {
  const findings = [];
  const vectorsText = read(root, VECTORS_FILE);
  if (vectorsText === null) {
    return [`${VECTORS_FILE}: file not found`];
  }
  let document;
  try {
    document = JSON.parse(vectorsText);
  } catch (error) {
    return [`${VECTORS_FILE}: invalid JSON (${error.message})`];
  }
  const vectors = Array.isArray(document.vectors) ? document.vectors : [];
  if (vectors.length === 0) {
    findings.push(`${VECTORS_FILE}: no vectors`);
  }
  const builtinText = read(root, BUILTIN_RULES_FILE);
  if (builtinText === null) {
    return [...findings, `${BUILTIN_RULES_FILE}: file not found`];
  }
  const builtin = JSON.parse(builtinText);
  const builtinRules = new Map();
  for (const rule of builtin.rules ?? []) {
    if (typeof rule.id !== "string" || typeof rule.decision !== "string") {
      findings.push(`${BUILTIN_RULES_FILE}: rule without id/decision`);
      continue;
    }
    builtinRules.set(rule.id, rule);
  }
  const collapsed = new Set(Array.isArray(document.collapsed_builtin_rules) ? document.collapsed_builtin_rules : []);

  const ids = new Set();
  const covered = new Set();
  for (const vector of vectors) {
    const id = vector?.id;
    if (typeof id !== "string" || !id) {
      findings.push(`${VECTORS_FILE}: vector without id`);
      continue;
    }
    if (ids.has(id)) findings.push(`${VECTORS_FILE}: duplicate vector id ${id}`);
    ids.add(id);
    if (typeof vector.command !== "string" || !vector.command.trim()) {
      findings.push(`${VECTORS_FILE}: ${id} has no command`);
    }
    const expected = vector.expected_host;
    if (!(expected in STRICTNESS)) {
      findings.push(`${VECTORS_FILE}: ${id} has invalid expected_host '${expected}'`);
      continue;
    }
    if (vector.upstream_expected !== undefined) {
      const mapped = UPSTREAM_VERDICT[vector.upstream_expected];
      if (!mapped) {
        findings.push(`${VECTORS_FILE}: ${id} has invalid upstream_expected '${vector.upstream_expected}'`);
      } else if (isWeaker(expected, mapped)) {
        findings.push(
          `${VECTORS_FILE}: ${id} is weaker than upstream (${expected} < ${mapped})`,
        );
      }
    }
    if (vector.expected_rule !== undefined) {
      if (typeof vector.expected_rule !== "string") {
        findings.push(`${VECTORS_FILE}: ${id} has a non-string expected_rule`);
      } else if (builtinRules.has(vector.expected_rule)) {
        covered.add(vector.expected_rule);
        const ruleDecision = builtinRules.get(vector.expected_rule).decision;
        if (ruleDecision !== expected) {
          // The only documented divergence: an `allow` rule matched on a
          // compound command is downgraded to prompt (never auto-approved).
          const downgraded =
            ruleDecision === "allow" &&
            expected === "prompt" &&
            /(?:&&|\|\||[;|&])/.test(vector.command ?? "");
          if (!downgraded) {
            findings.push(
              `${VECTORS_FILE}: ${id} expects ${expected} but rule ${vector.expected_rule} is ${ruleDecision}`,
            );
          }
        }
      } else if (!vector.expected_rule.startsWith("upstream-")) {
        findings.push(`${VECTORS_FILE}: ${id} expects unknown rule ${vector.expected_rule}`);
      }
    }
  }

  for (const builtinId of builtinRules.keys()) {
    if (collapsed.has(builtinId)) continue;
    if (!covered.has(builtinId)) {
      findings.push(
        `${VECTORS_FILE}: built-in rule ${builtinId} has no vector (add one or list it in collapsed_builtin_rules)`,
      );
    }
  }

  // (a) every upstream fixture must be mirrored, byte for byte on the command.
  const upstreamDir = join(root, UPSTREAM_DIR);
  const upstreamFiles = existsSync(upstreamDir)
    ? readdirSync(upstreamDir).filter((name) => name.endsWith(".yaml")).sort()
    : [];
  if (upstreamFiles.length !== 5) {
    findings.push(`${UPSTREAM_DIR}: expected 5 fixture files, found ${upstreamFiles.length}`);
  }
  for (const file of upstreamFiles) {
    const parsed = parseUpstreamVector(readFileSync(join(upstreamDir, file), "utf8"));
    if (!parsed.command || !parsed.verdict) {
      findings.push(`${UPSTREAM_DIR}/${file}: missing command or expected_verdict`);
      continue;
    }
    const mirror = vectors.find((vector) => vector.upstream_vector === file);
    if (!mirror) {
      findings.push(`${VECTORS_FILE}: no host vector mirrors ${file}`);
      continue;
    }
    if (mirror.command !== parsed.command) {
      findings.push(
        `${VECTORS_FILE}: ${mirror.id} command differs from ${file} ('${mirror.command}' != '${parsed.command}')`,
      );
    }
    if (mirror.upstream_expected !== parsed.verdict) {
      findings.push(
        `${VECTORS_FILE}: ${mirror.id} upstream_expected '${mirror.upstream_expected}' != ${file} '${parsed.verdict}'`,
      );
    }
  }

  // (c) one rule table.
  if (existsSync(join(root, BRIDGE_POLICY_FILE))) {
    findings.push(`${BRIDGE_POLICY_FILE}: must not exist; builtin_rules.json is the single rule table`);
  }
  const srcDir = join(root, SRC_DIR);
  if (existsSync(srcDir)) {
    const stack = [srcDir];
    while (stack.length > 0) {
      const current = stack.pop();
      for (const entry of readdirSync(current, { withFileTypes: true })) {
        const full = join(current, entry.name);
        if (entry.isDirectory()) {
          stack.push(full);
          continue;
        }
        if (!entry.name.endsWith(".rs")) continue;
        const text = readFileSync(full, "utf8");
        for (const marker of DIRECT_MARKERS) {
          if (text.includes(`"${marker}"`)) {
            findings.push(
              `${full.slice(root.length + 1)}: hard-codes DIRECT command '${marker}' outside ${BUILTIN_RULES_FILE}`,
            );
          }
        }
      }
    }
  }

  // (d) the sidecar has no evaluation entry any more.
  for (const retired of RETIRED_PATCHES) {
    if (existsSync(join(root, PATCH_DIR, retired))) {
      findings.push(`${PATCH_DIR}/${retired}: retired patch still exists`);
    }
  }
  if (!existsSync(join(root, PATCH_DIR, SEAM_PATCH))) {
    findings.push(`${PATCH_DIR}/${SEAM_PATCH}: reporting seam patch is missing`);
  } else {
    // Guard against a name drift in the seam: it must key on the registered
    // shell tool identity (structural parser), not a hand-written name list.
    // `.build/goose` is the pinned upstream tree used by build/compat; when it
    // exists, the registered name is read from the tool registration itself.
    const seam = readFileSync(join(root, PATCH_DIR, SEAM_PATCH), "utf8");
    if (!/tool_name_parts\(\)/.test(seam) || !/tool_name == "shell"/.test(seam)) {
      findings.push(
        `${PATCH_DIR}/${SEAM_PATCH}: must match the shell tool structurally (tool_name_parts() + tool_name == "shell")`,
      );
    }
    // The seam is host-enabled: the sidecar only reports when the host says so,
    // which keeps in-process tests on the upstream path.
    if (!/SIDUO_GOVERNANCE_SEAM/.test(seam)) {
      findings.push(`${PATCH_DIR}/${SEAM_PATCH}: must gate on SIDUO_GOVERNANCE_SEAM`);
    }
    const gooseRs = read(root, "apps/desktop/src-tauri/src/goose.rs");
    if (gooseRs === null || !/SIDUO_GOVERNANCE_SEAM", "1"/.test(gooseRs)) {
      findings.push(
        "apps/desktop/src-tauri/src/goose.rs: must export SIDUO_GOVERNANCE_SEAM=1 to the sidecar",
      );
    }
    const developer = join(
      root,
      ".build/goose/crates/goose/src/agents/platform_extensions/developer/mod.rs",
    );
    if (existsSync(developer)) {
      const registered = [
        ...new Set(
          [...readFileSync(developer, "utf8").matchAll(/Tool::new\(\s*"([a-z0-9_]+)"/g)].map(
            (match) => match[1],
          ),
        ),
      ];
      if (registered.length > 0 && !registered.includes("shell")) {
        findings.push(
          `.build/goose developer extension no longer registers 'shell' (found: ${registered.join(", ")}); update ${SEAM_PATCH}`,
        );
      }
    } else {
      console.warn(
        `warning: .build/goose is absent, skipped the registered shell-name cross-check for ${SEAM_PATCH}`,
      );
    }
  }
  const patchDir = join(root, PATCH_DIR);
  if (existsSync(patchDir)) {
    for (const name of readdirSync(patchDir).filter((entry) => entry.endsWith(".patch"))) {
      const text = readFileSync(join(patchDir, name), "utf8");
      for (const banned of ["permission/command_policy", "CommandDecision", "CommandPolicyManager", "Command policy requires approval"]) {
        if (text.includes(banned)) {
          findings.push(`${PATCH_DIR}/${name}: still carries sidecar policy evaluation ('${banned}')`);
        }
      }
    }
  }
  const mapText = read(root, CAPABILITY_MAP);
  if (mapText) {
    const map = JSON.parse(mapText);
    for (const retired of RETIRED_PATCHES) {
      if (map.patches && map.patches[retired]) {
        findings.push(`${CAPABILITY_MAP}: still maps retired patch ${retired}`);
      }
    }
  }
  const gooseTest = read(root, GOOSE_TEST_SCRIPT);
  if (gooseTest === null) {
    findings.push(`${GOOSE_TEST_SCRIPT}: file not found`);
  } else {
    for (const filter of ["permission::command_policy", "command policy manager tests"]) {
      if (gooseTest.includes(filter)) {
        findings.push(`${GOOSE_TEST_SCRIPT}: still filters removed sidecar policy tests ('${filter}')`);
      }
    }
  }

  // The dynamic half of the gate must exist and stay wired to the vectors.
  const policyText = read(root, POLICY_FILE);
  if (policyText === null) {
    findings.push(`${POLICY_FILE}: file not found`);
  } else {
    for (const marker of ["HOST_VECTORS", "vectors-host.json", "host_vectors_match_the_evaluator"]) {
      if (!policyText.includes(marker)) {
        findings.push(`${POLICY_FILE}: missing '${marker}' (host vector test not wired)`);
      }
    }
  }

  return findings;
}

const invokedDirectly =
  process.argv[1] &&
  pathToFileURL(resolve(process.argv[1])).href.toLowerCase() ===
    pathToFileURL(fileURLToPath(import.meta.url)).href.toLowerCase();

if (invokedDirectly) {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const findings = checkPolicyParity(root);
  if (findings.length > 0) {
    for (const finding of findings) {
      console.error(`error: ${finding}`);
    }
    process.exit(1);
  }
  console.log("policy parity ok");
}
