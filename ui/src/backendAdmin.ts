/**
 * Thin IPC layer for the external-backend management page (FR-013).
 *
 * Every call goes straight to the command: nothing is cached, because
 * `backends.json` is the single source of truth and the Rust side re-reads it on
 * each command (`apps/desktop/src-tauri/src/bootstrap.rs`).
 *
 * The credential calls carry a value in one direction only: there is no read of
 * a stored environment value or WebSocket token, only the `*_present` probes
 * (FR-011, NFR-004). Never mirror a value into component state.
 */
import { invoke, isTauri } from "@tauri-apps/api/core";
import { serverRequest } from "./serverClient";
import type {
  BackendListView,
  BackendProfile,
  BackendTestView,
  DependencyProbeView,
  DiscoveredBackend,
  ResolvedPresetCommandView,
} from "./backendProfiles";
import type {
  McpGrantsFile,
  McpImportCandidate,
  McpImportScanReport,
  McpImportSummary,
  McpOAuthDevicePoll,
  McpOAuthDeviceStart,
  McpOAuthStart,
  McpOAuthStatus,
  McpRegistryEntry,
  McpRegistryFile,
  McpRegistryHealth,
  McpRegistryOverview,
} from "./mcp";

export function listBackends(): Promise<BackendListView> {
  return isTauri()
    ? invoke<BackendListView>("backend_list")
    : serverRequest<BackendListView>("/api/backends");
}

/** Replaces the profile with the same id, or appends it. Never touches secrets. */
export function saveBackend(profile: BackendProfile): Promise<BackendListView> {
  return isTauri()
    ? invoke<BackendListView>("backend_save", { profile })
    : serverRequest<BackendListView>("/api/backends/save", { body: { profile } });
}

/** Deleting the active profile falls back to the bundled backend in Rust. */
export function deleteBackend(id: string): Promise<BackendListView> {
  return isTauri()
    ? invoke<BackendListView>("backend_delete", { id })
    : serverRequest<BackendListView>("/api/backends/delete", { body: { id } });
}

export function selectBackend(id: string): Promise<BackendListView> {
  return isTauri()
    ? invoke<BackendListView>("backend_select", { id })
    : serverRequest<BackendListView>("/api/backends/select", { body: { id } });
}

/** Sets which backend new threads use without switching or clearing the view (P1 T012). */
export function setDefaultBackend(id: string): Promise<BackendListView> {
  return isTauri()
    ? invoke<BackendListView>("backend_set_default", { id })
    : serverRequest<BackendListView>("/api/backends/set-default", { body: { id } });
}

/** Static check for an unconfirmed profile; a live probe only for a confirmed one. */
export function testBackend(profile: BackendProfile): Promise<BackendTestView> {
  return isTauri()
    ? invoke<BackendTestView>("backend_test", { profile })
    : serverRequest<BackendTestView>("/api/backends/test", { body: { profile } });
}

export async function cancelBackendTest(): Promise<void> {
  if (!isTauri()) return;
  await invoke("backend_test_cancel", { scope: "backend" });
}

export async function setBackendEnv(
  profileId: string,
  name: string,
  value: string,
): Promise<void> {
  if (!isTauri()) {
    await serverRequest("/api/backends/env/set", {
      body: { profileId, name, value },
    });
    return;
  }
  await invoke("backend_env_set", { profileId, name, value });
}

export async function clearBackendEnv(
  profileId: string,
  name: string,
): Promise<void> {
  if (!isTauri()) {
    await serverRequest("/api/backends/env/clear", {
      body: { profileId, name },
    });
    return;
  }
  await invoke("backend_env_clear", { profileId, name });
}

export function backendEnvPresent(
  profileId: string,
  name: string,
): Promise<boolean> {
  if (!isTauri()) {
    return serverRequest<boolean>("/api/backends/env/present", {
      body: { profileId, name },
    });
  }
  return invoke<boolean>("backend_env_present", { profileId, name });
}

export async function setBackendToken(
  profileId: string,
  token: string,
): Promise<void> {
  if (!isTauri()) {
    await serverRequest("/api/backends/token/set", {
      body: { profileId, token },
    });
    return;
  }
  await invoke("backend_token_set", { profileId, token });
}

export async function clearBackendToken(profileId: string): Promise<void> {
  if (!isTauri()) {
    await serverRequest("/api/backends/token/clear", { body: { profileId } });
    return;
  }
  await invoke("backend_token_clear", { profileId });
}

export function backendTokenPresent(profileId: string): Promise<boolean> {
  if (!isTauri()) {
    return serverRequest<boolean>("/api/backends/token/present", {
      body: { profileId },
    });
  }
  return invoke<boolean>("backend_token_present", { profileId });
}

/** Local discovery candidates (P1 T016): flat list, UI groups it. No processes spawned. */
export function discoverBackends(): Promise<DiscoveredBackend[]> {
  return isTauri()
    ? invoke<DiscoveredBackend[]>("backend_discover")
    : serverRequest<DiscoveredBackend[]>("/api/backends/discover", { body: {} });
}

/**
 * Which built-in adapter dependencies are installed (FR-016). Takes no
 * arguments on purpose: the probed tokens live only in the Rust preset table.
 */
export function probeBackendPresets(): Promise<DependencyProbeView[]> {
  return isTauri()
    ? invoke<DependencyProbeView[]>("backend_probe_presets")
    : serverRequest<DependencyProbeView[]>("/api/backends/presets/probe", {
        body: {},
      });
}

/**
 * A preset turned into a command the stdio supervisor can spawn. Rejects when
 * the preset cannot be prefilled (its command is missing, or `npx` resolved
 * only to the unspawnable `cmd.exe` shim); the form then shows guidance instead
 * of a command.
 */
export function resolveBackendPreset(
  id: string,
): Promise<ResolvedPresetCommandView> {
  return isTauri()
    ? invoke<ResolvedPresetCommandView>("backend_resolve_preset", { id })
    : serverRequest<ResolvedPresetCommandView>("/api/backends/presets/resolve", {
        body: { id },
      });
}


// ---- P2 T027: MCP host registry and grants IPC ---------------------------

export function listMcpRegistry(): Promise<McpRegistryFile> {
  return invoke<McpRegistryFile>("mcp_registry_list");
}

export function listMcpGrants(): Promise<McpGrantsFile> {
  return invoke<McpGrantsFile>("mcp_grants_list");
}

export function mcpRegistryOverview(): Promise<McpRegistryOverview> {
  return invoke<McpRegistryOverview>("mcp_registry_overview");
}

export interface SiduoMcpStatus {
  serverId: string;
  guideVersion: string;
  tools: string[];
  defaultInjected: boolean;
}

export function siduoMcpStatus(): Promise<SiduoMcpStatus> {
  return invoke<SiduoMcpStatus>("siduo_mcp_status");
}

export function mcpRegistryRepair(): Promise<McpRegistryHealth> {
  return invoke<McpRegistryHealth>("mcp_registry_repair");
}

export function saveMcpRegistryEntry(
  entry: McpRegistryEntry,
): Promise<McpRegistryFile> {
  return invoke<McpRegistryFile>("mcp_registry_save", { entry });
}

export function deleteMcpRegistryEntry(
  hostId: string,
  serverId: string,
): Promise<McpRegistryFile> {
  return invoke<McpRegistryFile>("mcp_registry_delete", { hostId, serverId });
}

export function diagnoseMcpRegistryEntry(
  hostId: string,
  serverId: string,
): Promise<McpRegistryEntry> {
  return invoke<McpRegistryEntry>("mcp_registry_diagnose", {
    hostId,
    serverId,
  });
}

export function setMcpGrant(args: {
  hostId: string;
  backendId: string;
  workspaceId?: string | null;
  serverId: string;
  credentialDelivery?: { hostId: string; scopes: string[] } | null;
}): Promise<McpGrantsFile> {
  return invoke<McpGrantsFile>("mcp_grant_set", args);
}

export function clearMcpGrant(args: {
  hostId: string;
  backendId: string;
  workspaceId?: string | null;
  serverId: string;
}): Promise<McpGrantsFile> {
  return invoke<McpGrantsFile>("mcp_grant_clear", args);
}

export interface McpPendingCleanupReport {
  cleaned: Array<{ hostId: string; serverId: string }>;
  failed: Array<{ hostId: string; serverId: string; error: string }>;
}

export function mcpPendingCleanupRetry(): Promise<McpPendingCleanupReport> {
  return invoke<McpPendingCleanupReport>("mcp_pending_cleanup_retry");
}

export function mcpSecretSet(args: {
  hostId: string;
  serverId: string;
  field: string;
  value: string;
}): Promise<void> {
  return invoke<void>("mcp_secret_set", args);
}

export function mcpSecretClear(args: {
  hostId: string;
  serverId: string;
  field: string;
}): Promise<void> {
  return invoke<void>("mcp_secret_clear", args);
}

export function mcpSecretPresent(args: {
  hostId: string;
  serverId: string;
  field: string;
}): Promise<boolean> {
  return invoke<boolean>("mcp_secret_present", args);
}

export function scanMcpImports(workspace?: string): Promise<McpImportScanReport> {
  return invoke<McpImportScanReport>("mcp_import_scan", {
    workspace: workspace ?? null,
  });
}

export function applyMcpImports(args: {
  candidates: McpImportCandidate[];
  mode: "copy" | "move";
  confirm: boolean;
}): Promise<McpImportSummary> {
  return invoke<McpImportSummary>("mcp_import_apply", args);
}

export function mcpOauthBegin(
  hostId: string,
  serverId: string,
  clientId?: string,
  clientSecret?: string,
): Promise<McpOAuthStart> {
  return invoke<McpOAuthStart>("mcp_oauth_begin", {
    hostId,
    serverId,
    clientId: clientId ?? null,
    clientSecret: clientSecret ?? null,
  });
}

export function mcpOauthDeviceBegin(
  hostId: string,
  serverId: string,
  clientId?: string,
  clientSecret?: string,
): Promise<McpOAuthDeviceStart> {
  return invoke<McpOAuthDeviceStart>("mcp_oauth_device_begin", {
    hostId,
    serverId,
    clientId: clientId ?? null,
    clientSecret: clientSecret ?? null,
  });
}

export function mcpOauthDevicePoll(state: string): Promise<McpOAuthDevicePoll> {
  return invoke<McpOAuthDevicePoll>("mcp_oauth_device_poll", { state });
}

export function mcpOauthCompleteLoopback(state: string): Promise<McpOAuthStatus> {
  return invoke<McpOAuthStatus>("mcp_oauth_complete_loopback", { state });
}

export function mcpOauthCompletePaste(
  state: string,
  callback: string,
): Promise<McpOAuthStatus> {
  return invoke<McpOAuthStatus>("mcp_oauth_complete_paste", { state, callback });
}

export function mcpOauthStatus(hostId: string, serverId: string): Promise<McpOAuthStatus> {
  return invoke<McpOAuthStatus>("mcp_oauth_status", { hostId, serverId });
}

export function mcpOauthSignOut(hostId: string, serverId: string): Promise<void> {
  return invoke<void>("mcp_oauth_sign_out", { hostId, serverId });
}

export interface AuditMethodCount {
  method: string;
  count: number;
  lastAt: number;
}

export interface AuditBackendStats {
  backendId: string;
  total: number;
  methods: AuditMethodCount[];
}

export function getAuditStats(): Promise<AuditBackendStats[]> {
  return invoke<AuditBackendStats[]>("audit_stats");
}
