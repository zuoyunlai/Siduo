import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  WORKSPACE_GUARDS,
  checkWorkspaceGuards,
  stripComments,
} from "./check-workspace-guards.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const srcRoot = join(root, "apps", "desktop", "src-tauri", "src");

function collectRust(dir, base = dir) {
  const out = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...collectRust(full, base));
    else if (entry.name.endsWith("_unix.rs")) continue;
    else if (entry.name.endsWith(".rs")) {
      out.push({ path: relative(base, full).replace(/\\/g, "/"), text: readFileSync(full, "utf8") });
    }
  }
  return out;
}

function mainRs(commands) {
  return [
    "fn main() {",
    "    tauri::Builder::default()",
    "        .invoke_handler(tauri::generate_handler![",
    ...commands.map((command) => `            ${command},`),
    "        ]);",
    "}",
  ].join("\n");
}

const readSource = `
#[tauri::command]
pub fn read_workspace(workspace: String, state: tauri::State<'_, BackendState>) -> Result<(), String> {
    crate::workspace_scope::require_local_scope(&state)?;
    crate::workspace::require_active_workspace(&state, &workspace)?;
    Ok(())
}

#[tauri::command]
pub fn host_only(profile_id: String) -> Result<(), String> {
    Ok(())
}
`;

function manifest(workspaceCommands = {}) {
  return {
    schemaVersion: 1,
    guardTokens: [...WORKSPACE_GUARDS],
    workspaceCommands,
  };
}

function fixture({ source = readSource, commands = ["workspace::read_workspace", "workspace::host_only"], workspaceCommands = {} } = {}) {
  const defaults = commands.includes("workspace::read_workspace")
    ? {
        read_workspace: {
          file: "workspace.rs",
          requires: ["require_local_scope", "require_active_workspace"],
        },
      }
    : {};
  return {
    mainRs: mainRs(commands),
    files: [{ path: "workspace.rs", text: source }],
    manifest: manifest({ ...defaults, ...workspaceCommands }),
  };
}

test("current repository sources satisfy the workspace guard gate", () => {
  const files = collectRust(srcRoot);
  const main = readFileSync(join(srcRoot, "main.rs"), "utf8");
  const manifestJson = JSON.parse(
    readFileSync(join(root, "scripts", "workspace-guard-manifest.json"), "utf8"),
  );
  const result = checkWorkspaceGuards({ mainRs: main, files, manifest: manifestJson });
  assert.deepEqual(result.errors, []);
  assert.equal(result.flaggedCount + result.hostOnlyCount, result.registeredCount);
  assert.equal(result.classifiedCount, result.flaggedCount);
  assert.ok(result.registeredCount >= 211);
});

test("minimal fixture is accepted: guarded workspace command plus host-only command", () => {
  const result = checkWorkspaceGuards(fixture());
  assert.deepEqual(result.errors, []);
  assert.equal(result.flaggedCount, 1);
  assert.equal(result.hostOnlyCount, 1);
});

test("a new command with a workspace path parameter must be classified", () => {
  const source = `${readSource}
#[tauri::command]
pub fn read_unclassified(workspace: String) -> Result<(), String> { Ok(()) }
`;
  const result = checkWorkspaceGuards(
    fixture({ source, commands: ["workspace::read_workspace", "workspace::host_only", "workspace::read_unclassified"] }),
  );
  assert.ok(
    result.errors.some((error) => error.includes("unclassified workspace command 'read_unclassified'")),
    result.errors.join("\n"),
  );
});

test("dropping a declared guard from the command fails", () => {
  const source = readSource.replace(
    "    crate::workspace::require_active_workspace(&state, &workspace)?;\n",
    "",
  );
  const result = checkWorkspaceGuards(fixture({ source }));
  assert.ok(
    result.errors.some((error) => error.includes("read_workspace") && error.includes("require_active_workspace")),
    result.errors.join("\n"),
  );
});

test("a guard reached through a same-file helper counts; removing it from the helper fails", () => {
  const source = `
fn guard_workspace(state: &tauri::State<'_, BackendState>, workspace: &str) -> Result<(), String> {
    crate::workspace_scope::require_local_scope(state)?;
    crate::workspace::require_active_workspace(state, workspace)
}

#[tauri::command]
pub fn delegated_read(workspace: String, state: tauri::State<'_, BackendState>) -> Result<(), String> {
    guard_workspace(&state, &workspace)
}
`;
  const commands = ["workspace::delegated_read"];
  const entry = {
    delegated_read: {
      file: "workspace.rs",
      requires: ["require_local_scope", "require_active_workspace"],
    },
  };
  const passing = checkWorkspaceGuards(fixture({ source, commands, workspaceCommands: entry }));
  assert.deepEqual(passing.errors, []);
  const brokenSource = source.replace(
    "    crate::workspace::require_active_workspace(state, workspace)\n",
    "    Ok(())\n",
  );
  const failing = checkWorkspaceGuards(fixture({ source: brokenSource, commands, workspaceCommands: entry }));
  assert.ok(
    failing.errors.some((error) => error.includes("delegated_read") && error.includes("require_active_workspace")),
    failing.errors.join("\n"),
  );
});

test("a guard token mentioned only in a comment does not satisfy the gate", () => {
  const source = `${readSource}
#[tauri::command]
pub fn commented_guard(workspace: String) -> Result<(), String> {
    // require_local_scope is mentioned here only in a comment
    /* require_active_workspace is not called either */
    Ok(())
}
`;
  const result = checkWorkspaceGuards(
    fixture({
      source,
      commands: ["workspace::read_workspace", "workspace::host_only", "workspace::commented_guard"],
      workspaceCommands: {
        commented_guard: { file: "workspace.rs", requires: ["require_local_scope"] },
      },
    }),
  );
  assert.ok(
    result.errors.some((error) => error.includes("commented_guard") && error.includes("no longer reaches 'require_local_scope'")),
    result.errors.join("\n"),
  );
  assert.equal(stripComments("a // require_local_scope\nb /* require_active_workspace */ c").includes("require_"), false);
});

test("a newly reached guard must be recorded in the manifest", () => {
  const source = readSource.replace(
    "    crate::workspace::require_active_workspace(&state, &workspace)?;\n",
    "    crate::workspace::require_active_workspace(&state, &workspace)?;\n    crate::workspace_scope::require_local_scope(&state)?;\n",
  );
  const result = checkWorkspaceGuards(
    fixture({
      source,
      workspaceCommands: {
        read_workspace: { file: "workspace.rs", requires: ["require_local_scope"] },
      },
    }),
  );
  assert.ok(
    result.errors.some((error) => error.includes("does not declare reached guard(s) [require_active_workspace]")),
    result.errors.join("\n"),
  );
});

test("an empty requires list needs a note, and a note does not hide a missing declared guard", () => {
  const source = `${readSource}
#[tauri::command]
pub fn remote_path(path: String) -> Result<(), String> { Ok(()) }
`;
  const commands = ["workspace::read_workspace", "workspace::host_only", "workspace::remote_path"];
  const withoutNote = checkWorkspaceGuards(
    fixture({ source, commands, workspaceCommands: { remote_path: { file: "workspace.rs", requires: [] } } }),
  );
  assert.ok(withoutNote.errors.some((error) => error.includes("needs a note")));
  const withNote = checkWorkspaceGuards(
    fixture({
      source,
      commands,
      workspaceCommands: {
        remote_path: { file: "workspace.rs", requires: [], note: "path lives on a remote host" },
      },
    }),
  );
  assert.deepEqual(withNote.errors, []);
  const emptyManifestWithGuard = checkWorkspaceGuards(
    fixture({
      workspaceCommands: {
        read_workspace: { file: "workspace.rs", requires: [], note: "trying to exempt a guarded command" },
      },
    }),
  );
  assert.ok(emptyManifestWithGuard.errors.some((error) => error.includes("does not declare reached guard(s)")));
});

test("stale manifest entries, wrong files, unknown tokens, and guard-free listings fail", () => {
  const stale = checkWorkspaceGuards(
    fixture({
      workspaceCommands: { ghost: { file: "workspace.rs", requires: [] , note: "not registered" } },
    }),
  );
  assert.ok(stale.errors.some((error) => error.includes("'ghost' is not in the tauri command registry")));

  const wrongFile = checkWorkspaceGuards(
    fixture({
      workspaceCommands: {
        read_workspace: { file: "other.rs", requires: ["require_local_scope", "require_active_workspace"] },
      },
    }),
  );
  assert.ok(wrongFile.errors.some((error) => error.includes("file 'other.rs' != actual 'workspace.rs'")));

  const unknownToken = checkWorkspaceGuards(
    fixture({
      workspaceCommands: {
        read_workspace: { file: "workspace.rs", requires: ["require_local_scope", "require_active_workspace", "require_magic"] },
      },
    }),
  );
  assert.ok(unknownToken.errors.some((error) => error.includes("unknown guard token 'require_magic'")));

  const hostListed = checkWorkspaceGuards(
    fixture({ workspaceCommands: { host_only: { file: "workspace.rs", requires: [], note: "host only" } } }),
  );
  assert.ok(hostListed.errors.some((error) => error.includes("'host_only' is listed as a workspace command")));
});

test("a parameter named file inside a non-file path context still has to be classified", () => {
  const source = `${readSource}
#[tauri::command]
pub fn provider_file(file: Option<String>) -> Result<(), String> { Ok(()) }
`;
  const result = checkWorkspaceGuards(
    fixture({
      source,
      commands: ["workspace::read_workspace", "workspace::host_only", "workspace::provider_file"],
    }),
  );
  assert.ok(result.errors.some((error) => error.includes("unclassified workspace command 'provider_file'")));
});
