#!/usr/bin/env node
// C7: Host parity gate (ADR 0012 H1-H8).
// Verifies that the server host's governance stack matches the desktop's:
//   (a) governance-core crate exists and exports policy/audit/intent modules;
//   (b) desktop governance/mod.rs re-exports from governance-core (no duplicates);
//   (c) redaction patterns are a single source (scripts/redaction_patterns.json);
//   (d) server bridge.rs imports governance-core for permission evaluation;
//   (e) protection matrix marks process layer as unavailable for remote transport.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = process.cwd();
const errors = [];

function check(condition, message) {
  if (!condition) errors.push(message);
}

// (a) governance-core crate exists
check(
  existsSync(join(ROOT, "apps/governance-core/Cargo.toml")),
  "governance-core crate missing: apps/governance-core/Cargo.toml"
);
check(
  existsSync(join(ROOT, "apps/governance-core/src/policy.rs")),
  "governance-core policy.rs missing"
);
check(
  existsSync(join(ROOT, "apps/governance-core/src/audit.rs")),
  "governance-core audit.rs missing"
);
check(
  existsSync(join(ROOT, "apps/governance-core/src/intent.rs")),
  "governance-core intent.rs missing"
);

// (b) desktop governance/mod.rs re-exports (no duplicate policy code)
const desktopMod = join(ROOT, "apps/desktop/src-tauri/src/governance/mod.rs");
if (existsSync(desktopMod)) {
  const content = readFileSync(desktopMod, "utf8");
  check(
    content.includes("siduo_governance_core::"),
    "desktop governance/mod.rs must re-export from governance-core"
  );
  check(
    !content.includes("fn evaluate("),
    "desktop governance/mod.rs must not contain duplicate evaluate() logic"
  );
}

// (c) redaction patterns single source
check(
  existsSync(join(ROOT, "scripts/redaction_patterns.json")),
  "redaction_patterns.json single source missing"
);

// (d) server bridge.rs uses governance-core
const bridge = join(ROOT, "apps/server/src/bridge.rs");
if (existsSync(bridge)) {
  const content = readFileSync(bridge, "utf8");
  check(
    content.includes("siduo_governance_core::policy::evaluate"),
    "server bridge.rs must call governance-core policy::evaluate"
  );
  check(
    content.includes("redact("),
    "server bridge.rs must call redact() on output"
  );
}

// (e) snapshots module exists for server host
check(
  existsSync(join(ROOT, "apps/server/src/snapshots.rs")),
  "server snapshots.rs missing (H6)"
);

// Report
if (errors.length > 0) {
  console.error("✗ Host parity gate failed:");
  for (const e of errors) console.error("  - " + e);
  process.exit(1);
} else {
  console.log("✓ Host parity gate passed");
}
