#!/usr/bin/env node
// C7: Client tiers gate (ADR 0012 C1-C6).
// Verifies the client tier system is correctly wired:
//   (a) ACP handshake includes clientTier in _meta;
//   (b) server bridge.rs has ClientTier enum with allows() method;
//   (c) server bridge.rs returns structured rejection (-32001) for ungranted methods;
//   (d) per-client read-only flag exists in clients.json v2 format;
//   (e) VAPID public key endpoint exists for PWA push;
//   (f) PWA manifest and Service Worker exist.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = process.cwd();
const errors = [];

function check(condition, message) {
  if (!condition) errors.push(message);
}

// (a) ACP handshake includes clientTier
const connection = join(ROOT, "ui/src/acp/connection.ts");
if (existsSync(connection)) {
  const content = readFileSync(connection, "utf8");
  check(
    content.includes("clientTier"),
    "connection.ts must declare clientTier in handshake _meta"
  );
  check(
    content.includes("getClientTier"),
    "connection.ts must have getClientTier() helper"
  );
}

// (b) ClientTier enum with allows()
const bridge = join(ROOT, "apps/server/src/bridge.rs");
if (existsSync(bridge)) {
  const content = readFileSync(bridge, "utf8");
  check(
    content.includes("enum ClientTier"),
    "bridge.rs must define ClientTier enum"
  );
  check(
    content.includes("fn allows("),
    "ClientTier must have allows() method"
  );
}

// (c) Structured rejection with -32001
if (existsSync(bridge)) {
  const content = readFileSync(bridge, "utf8");
  check(
    content.includes("-32001"),
    "bridge.rs must return -32001 for ungranted capability"
  );
  check(
    content.includes("capabilityId"),
    "rejection response must include capabilityId field"
  );
}

// (d) per-client read-only (auth.rs)
const auth = join(ROOT, "apps/server/src/auth.rs");
if (existsSync(auth)) {
  const content = readFileSync(auth, "utf8");
  check(
    content.includes("ClientEntry"),
    "auth.rs must define ClientEntry struct"
  );
  check(
    content.includes("fn is_read_only("),
    "auth.rs must have is_read_only() method"
  );
}

// (e) VAPID public key endpoint
const vapid = join(ROOT, "apps/server/src/vapid.rs");
check(existsSync(vapid), "vapid.rs missing (C5)");
const http = join(ROOT, "apps/server/src/http.rs");
if (existsSync(http)) {
  const content = readFileSync(http, "utf8");
  check(
    content.includes("/api/vapid-public-key"),
    "http.rs must expose /api/vapid-public-key"
  );
}

// (f) PWA files
check(
  existsSync(join(ROOT, "ui/public/manifest.json")),
  "PWA manifest.json missing"
);
check(
  existsSync(join(ROOT, "ui/public/sw.js")),
  "PWA sw.js missing"
);

// Report
if (errors.length > 0) {
  console.error("✗ Client tiers gate failed:");
  for (const e of errors) console.error("  - " + e);
  process.exit(1);
} else {
  console.log("✓ Client tiers gate passed");
}
