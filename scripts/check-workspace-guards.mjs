#!/usr/bin/env node
// Structural gate for workspace-touching Tauri commands.
//
// `main.rs` registers every app command. A command is in scope when
//   - any of its parameters is filesystem-like (workspace/path/root/dir/file/
//     target/destination/source/cwd/folder), or
//   - it reaches one of the workspace guard tokens directly or through a
//     same-file helper function.
// Every in-scope command must be listed in `scripts/workspace-guard-manifest.json`
// together with the guard tokens it reaches. Adding an unclassified workspace
// command, or dropping a declared guard (including from a helper), fails the gate.
//
// This is a structural presence/reachability check, not a proof that guards run
// before every side effect. Existing Rust tests pin guard order for the highest
// risk entry points; see docs/security/workspace-trust-entrypoints.md.
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { parseRegistry } from "./check-capabilities.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const srcRoot = join(root, "apps", "desktop", "src-tauri", "src");
const manifestPath = join(root, "scripts", "workspace-guard-manifest.json");

// Guard tokens counted as workspace guards. `features::require` and other
// feature switches are deliberately absent: they gate features, not workspace
// path access.
export const WORKSPACE_GUARDS = [
  "require_local_scope",
  "require_active_workspace",
  "require_trusted",
  "require_trusted_workspace",
  "require_remote_scope",
  "require_connected_profile",
  "require_workspace_access",
  "workspace_trusted",
  "is_trusted",
];

// Filesystem-like parameter names. Word boundaries avoid matching `profile`
// (contains "file") or `targets` (policy targets), while still catching
// `file_path`, `workspace_root`, `skill_dir`, etc.
const FS_PARAM = /(^|_)(workspace|path|paths|root|dir|directory|file|filename|target|destination|dest|source|src|cwd|folder)(_|$)/i;

function normalizePath(path) {
  return path.replace(/\\/g, "/");
}

// Removes Rust comments while preserving string literals so `//` inside a URL
// or message cannot hide code. Good enough for the repository's source shapes.
export function stripComments(text) {
  let out = "";
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    const n = text[i + 1];
    if (c === "\"") {
      out += c;
      i += 1;
      while (i < text.length) {
        const ch = text[i];
        out += ch;
        if (ch === "\\") {
          i += 1;
          if (i < text.length) out += text[i];
        } else if (ch === "\"") {
          break;
        }
        i += 1;
      }
      i += 1;
      continue;
    }
    if (c === "'") {
      // Char literal ('\\n', '}' ...) is copied whole; a lifetime ('a) is
      // copied byte by byte.
      if (text[i + 1] === "\\") {
        const end = text.indexOf("'", i + 2);
        if (end > 0 && end - i <= 10) {
          out += text.slice(i, end + 1);
          i = end + 1;
          continue;
        }
      } else if (i + 2 < text.length && text[i + 2] === "'") {
        out += text.slice(i, i + 3);
        i += 3;
        continue;
      }
      out += c;
      i += 1;
      continue;
    }
    if (c === "/" && n === "/") {
      const nl = text.indexOf("\n", i + 2);
      i = nl < 0 ? text.length : nl;
      continue;
    }
    if (c === "/" && n === "*") {
      const end = text.indexOf("*/", i + 2);
      i = end < 0 ? text.length : end + 2;
      continue;
    }
    out += c;
    i += 1;
  }
  return out;
}

function closingIndex(text, open, openCh = "{", closeCh = "}") {
  let depth = 0;
  for (let i = open; i < text.length; i += 1) {
    const c = text[i];
    if (c === "\"") {
      i += 1;
      while (i < text.length) {
        if (text[i] === "\\") i += 2;
        else if (text[i] === "\"") break;
        else i += 1;
      }
      continue;
    }
    if (c === "'") {
      if (text[i + 1] === "\\") {
        const end = text.indexOf("'", i + 2);
        if (end > 0 && end - i <= 10) i = end;
      } else if (text[i + 2] === "'") {
        i += 2;
      }
      continue;
    }
    if (c === openCh) depth += 1;
    else if (c === closeCh) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function splitParams(params) {
  const parts = [];
  let cur = "";
  let angle = 0;
  let paren = 0;
  let bracket = 0;
  let brace = 0;
  for (const ch of params) {
    if (ch === "<") angle += 1;
    else if (ch === ">") angle = Math.max(0, angle - 1);
    else if (ch === "(") paren += 1;
    else if (ch === ")") paren = Math.max(0, paren - 1);
    else if (ch === "[") bracket += 1;
    else if (ch === "]") bracket = Math.max(0, bracket - 1);
    else if (ch === "{") brace += 1;
    else if (ch === "}") brace = Math.max(0, brace - 1);
    if (ch === "," && angle === 0 && paren === 0 && bracket === 0 && brace === 0) {
      parts.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  if (cur.trim()) parts.push(cur.trim());
  return parts;
}

function hasToken(text, token) {
  const escaped = token.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`(?<![A-Za-z0-9_])${escaped}(?![A-Za-z0-9_])`).test(text);
}

// Indexes function bodies by name and extracts `#[tauri::command]` definitions.
function indexSource(fileKey, rawText) {
  const text = stripComments(rawText);
  const defs = new Map();
  for (const match of text.matchAll(/\bfn\s+([A-Za-z0-9_]+)\s*(?:<[^>{}]*>)?\s*\(/g)) {
    const name = match[1];
    const openParen = match.index + match[0].lastIndexOf("(");
    const closeParen = closingIndex(text, openParen, "(", ")");
    if (closeParen < 0) continue;
    // Find the body's opening brace, skipping return types and where clauses.
    let i = closeParen + 1;
    let angle = 0;
    let paren = 0;
    let bracket = 0;
    while (i < text.length) {
      const ch = text[i];
      if (ch === "<") angle += 1;
      else if (ch === ">") angle = Math.max(0, angle - 1);
      else if (ch === "(") paren += 1;
      else if (ch === ")") paren = Math.max(0, paren - 1);
      else if (ch === "[") bracket += 1;
      else if (ch === "]") bracket = Math.max(0, bracket - 1);
      if (angle === 0 && paren === 0 && bracket === 0) {
        if (ch === "{") break;
        if (ch === ";") {
          i = -1;
          break;
        }
      }
      i += 1;
    }
    if (i < 0) continue;
    const closeBrace = closingIndex(text, i);
    if (closeBrace < 0) continue;
    if (!defs.has(name)) defs.set(name, []);
    defs.get(name).push({ name, body: text.slice(i + 1, closeBrace) });
  }

  const commands = new Map();
  const attrRe =
    /#\[tauri::command[^\]]*\](?:\s*#\[[^\]]*\])*\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)\s*\(/g;
  for (const match of text.matchAll(attrRe)) {
    const name = match[1];
    const openParen = match.index + match[0].lastIndexOf("(");
    const closeParen = closingIndex(text, openParen, "(", ")");
    if (closeParen < 0) continue;
    const params = splitParams(text.slice(openParen + 1, closeParen)).map((param) => {
      const nameMatch = param.match(/^(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:/);
      return { raw: param, name: nameMatch ? nameMatch[1] : null };
    });
    commands.set(name, { name, file: fileKey, params });
  }
  return { defs, commands };
}

function guardReach(defs, startName) {
  const guards = new Set();
  const seen = new Set();
  const queue = [startName];
  while (queue.length > 0) {
    const name = queue.pop();
    if (seen.has(name)) continue;
    seen.add(name);
    for (const def of defs.get(name) ?? []) {
      for (const token of WORKSPACE_GUARDS) {
        if (hasToken(def.body, token)) guards.add(token);
      }
      for (const candidate of defs.keys()) {
        if (seen.has(candidate)) continue;
        const escaped = candidate.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        if (new RegExp(`(?<![A-Za-z0-9_])${escaped}\\s*\\(`).test(def.body)) {
          queue.push(candidate);
        }
      }
    }
  }
  return guards;
}

// Pure core used by unit tests: `files` is [{ path, text }] with paths relative
// to `src-tauri/src`; `mainRs` is the registry source.
export function checkWorkspaceGuards({ mainRs, files, manifest }) {
  const errors = [];
  const registry = parseRegistry(stripComments(mainRs));

  if (!manifest || typeof manifest !== "object") {
    return { errors: ["manifest: not an object"] };
  }
  if (manifest.schemaVersion !== 1) {
    errors.push(`manifest: unsupported schemaVersion ${manifest.schemaVersion}`);
  }
  const manifestGuards = Array.isArray(manifest.guardTokens) ? manifest.guardTokens : [];
  if (
    manifestGuards.length !== WORKSPACE_GUARDS.length ||
    [...manifestGuards].sort().join(",") !== [...WORKSPACE_GUARDS].sort().join(",")
  ) {
    errors.push(
      `manifest: guardTokens [${manifestGuards.join(", ")}] != gate tokens [${WORKSPACE_GUARDS.join(", ")}]`,
    );
  }
  const commands = manifest.workspaceCommands;
  if (!commands || typeof commands !== "object" || Array.isArray(commands)) {
    return { errors: [...errors, "manifest: workspaceCommands must be an object"] };
  }

  const indexes = new Map();
  for (const file of files) {
    const key = normalizePath(file.path);
    indexes.set(key, { key, ...indexSource(key, file.text) });
  }
  const commandDefs = new Map();
  for (const index of indexes.values()) {
    for (const [name, def] of index.commands) {
      if (commandDefs.has(name)) {
        errors.push(`command '${name}' defined in both ${commandDefs.get(name).file} and ${def.file}`);
      } else {
        commandDefs.set(name, def);
      }
    }
  }

  const registered = new Set(registry);
  let flaggedCount = 0;
  for (const name of registry) {
    const def = commandDefs.get(name);
    if (!def) {
      errors.push(`registered command '${name}' has no #[tauri::command] definition`);
      continue;
    }
    const index = indexes.get(normalizePath(def.file));
    const fsParams = def.params.filter((param) => param.name && FS_PARAM.test(param.name));
    const reach = guardReach(index.defs, name);
    const inScope = fsParams.length > 0 || reach.size > 0;
    const entry = commands[name];
    if (!inScope) {
      if (entry) {
        errors.push(
          `manifest: '${name}' is listed as a workspace command but has no filesystem-like parameter and reaches no workspace guard`,
        );
      }
      continue;
    }
    flaggedCount += 1;
    if (!entry) {
      const paramNames = def.params.map((param) => param.name ?? param.raw).join(", ");
      const reached = [...reach].sort().join(", ") || "none";
      errors.push(
        `unclassified workspace command '${name}' in ${def.file} (params: ${paramNames}; reaches: ${reached}); add it to scripts/workspace-guard-manifest.json with its required guards or a note`,
      );
      continue;
    }
    if (typeof entry.file !== "string" || normalizePath(entry.file) !== normalizePath(def.file)) {
      errors.push(
        `manifest: '${name}' file '${entry.file}' != actual '${def.file}'`,
      );
    }
    if (!Array.isArray(entry.requires) || entry.requires.some((token) => typeof token !== "string")) {
      errors.push(`manifest: '${name}' requires must be an array of guard tokens`);
      continue;
    }
    const requires = [...new Set(entry.requires)].sort();
    if (requires.length !== entry.requires.length) {
      errors.push(`manifest: '${name}' lists a duplicate guard token`);
    }
    for (const token of requires) {
      if (!WORKSPACE_GUARDS.includes(token)) {
        errors.push(`manifest: '${name}' requires unknown guard token '${token}'`);
      } else if (!reach.has(token)) {
        errors.push(`workspace guard lost: '${name}' in ${def.file} no longer reaches '${token}'`);
      }
    }
    const reached = WORKSPACE_GUARDS.filter((token) => reach.has(token)).sort();
    const missing = reached.filter((token) => !requires.includes(token));
    const extra = requires.filter((token) => !reached.includes(token) && WORKSPACE_GUARDS.includes(token));
    if (missing.length > 0) {
      errors.push(
        `manifest: '${name}' does not declare reached guard(s) [${missing.join(", ")}]; update the manifest after reviewing the new guard`,
      );
    }
    if (extra.length > 0) {
      errors.push(
        `manifest: '${name}' declares guard(s) [${extra.join(", ")}] that the code no longer reaches`,
      );
    }
    if (requires.length === 0 && (typeof entry.note !== "string" || entry.note.trim() === "")) {
      errors.push(`manifest: '${name}' has no required guard, so it needs a note explaining why`);
    }
  }

  const registeredNames = registered;
  for (const [name, entry] of Object.entries(commands)) {
    if (!registeredNames.has(name)) {
      errors.push(`manifest: '${name}' is not in the tauri command registry`);
      continue;
    }
    if (!entry || typeof entry !== "object") {
      errors.push(`manifest: '${name}' entry must be an object`);
    }
  }
  return {
    errors,
    registeredCount: registry.length,
    flaggedCount,
    classifiedCount: Object.keys(commands).length,
    hostOnlyCount: registry.length - flaggedCount,
    requiredLinks: Object.values(commands).reduce(
      (sum, entry) => sum + (Array.isArray(entry?.requires) ? entry.requires.length : 0),
      0,
    ),
  };
}

function collectRustFiles(dir, base = dir) {
  const out = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...collectRustFiles(full, base));
    // `*_unix.rs` stubs exist only for non-Windows builds and intentionally
    // declare the same command names as their Windows counterparts; this
    // Windows-only app scans the active (Windows) definitions.
    else if (entry.name.endsWith("_unix.rs")) continue;
    else if (entry.name.endsWith(".rs")) {
      out.push({ path: normalizePath(relative(base, full)), text: readFileSync(full, "utf8") });
    }
  }
  return out;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const rootArg = process.argv[2];
  const loadedSrcRoot = rootArg
    ? join(resolve(rootArg), "apps", "desktop", "src-tauri", "src")
    : srcRoot;
  const loadedManifestPath = rootArg
    ? join(resolve(rootArg), "scripts", "workspace-guard-manifest.json")
    : manifestPath;
  let result;
  try {
    const files = collectRustFiles(loadedSrcRoot);
    const mainRs = readFileSync(join(loadedSrcRoot, "main.rs"), "utf8");
    const manifest = JSON.parse(readFileSync(loadedManifestPath, "utf8"));
    result = checkWorkspaceGuards({ mainRs, files, manifest });
  } catch (error) {
    console.error(`workspace-guards: ${error instanceof Error ? error.message : error}`);
    process.exit(1);
  }
  if (result.errors.length > 0) {
    for (const error of result.errors) console.error(`workspace-guards: ${error}`);
    process.exit(1);
  }
  console.log(
    `workspace-guards ok: ${result.classifiedCount} workspace commands classified ` +
      `(${result.requiredLinks} required guard links), ${result.hostOnlyCount} host-only commands skipped, ` +
      `${result.registeredCount} registered`,
  );
}
