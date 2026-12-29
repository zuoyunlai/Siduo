import {
  FEATURE_DEFINITIONS,
  setFeatureEnabled,
  type FeatureId,
} from "./features";
import {
  configurePlatformCapabilities,
  type PlatformCapabilities,
} from "./platform/policy";

const KNOWN_FEATURES = new Set<string>(
  FEATURE_DEFINITIONS.map((feature) => feature.id),
);
const MAX_BRANDING_CHARS = 64;
const CAPABILITY_KEYS: Array<keyof PlatformCapabilities> = [
  "desktop",
  "settings",
  "backends",
  "git",
  "workspaceCreate",
  "workspaceWrite",
  "workspaceFiles",
  "fileSearch",
  "notifications",
  "openPath",
  "pairing",
  "localControl",
  "preview",
  "voice",
];

export interface ServerInfo {
  backend?: string;
  provider?: string;
  model?: string;
}

export interface RuntimeConfig {
  version: string;
  readOnly: boolean;
  workspace?: string;
  branding: { name: string };
  features: Partial<Record<FeatureId, boolean>>;
  /** Host-declared capabilities; absent on hosts that do not send them. */
  capabilities?: Partial<PlatformCapabilities>;
  /** Host details, only sent to an authenticated client. */
  server?: ServerInfo;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseBranding(value: unknown): { name: string } | null {
  if (value === undefined) return { name: "Siduo" };
  if (!isRecord(value) || typeof value.name !== "string") return null;
  const name = value.name.trim();
  if (
    !name ||
    Array.from(name).length > MAX_BRANDING_CHARS ||
    /[\u0000-\u001f\u007f]/.test(name)
  ) {
    return null;
  }
  return { name };
}

function parseCapabilities(
  value: unknown,
): Partial<PlatformCapabilities> | null {
  if (!isRecord(value)) return null;
  const capabilities: Partial<PlatformCapabilities> = {};
  for (const key of CAPABILITY_KEYS) {
    const enabled = value[key];
    if (enabled === undefined) continue;
    if (typeof enabled !== "boolean") return null;
    capabilities[key] = enabled;
  }
  return capabilities;
}

function parseServerInfo(value: unknown): ServerInfo | null {
  if (!isRecord(value)) return null;
  const info: ServerInfo = {};
  for (const key of ["backend", "provider", "model"] as const) {
    const field = value[key];
    if (field === undefined) continue;
    if (typeof field !== "string") return null;
    info[key] = field;
  }
  return info;
}

export function parseRuntimeConfig(value: unknown): RuntimeConfig | null {
  if (!isRecord(value)) return null;
  if (typeof value.version !== "string" || !value.version.trim()) return null;

  const branding = parseBranding(value.branding);
  if (!branding) return null;
  if (value.readOnly !== undefined && typeof value.readOnly !== "boolean") {
    return null;
  }
  if (value.workspace !== undefined && typeof value.workspace !== "string") {
    return null;
  }

  const features: Partial<Record<FeatureId, boolean>> = {};
  if (value.features !== undefined) {
    if (!isRecord(value.features)) return null;
    for (const [id, enabled] of Object.entries(value.features)) {
      if (!KNOWN_FEATURES.has(id)) continue;
      if (typeof enabled !== "boolean") return null;
      features[id as FeatureId] = enabled;
    }
  }

  let capabilities: Partial<PlatformCapabilities> | undefined;
  if (value.capabilities !== undefined) {
    const parsed = parseCapabilities(value.capabilities);
    if (!parsed) return null;
    capabilities = parsed;
  }
  let server: ServerInfo | undefined;
  if (value.server !== undefined) {
    const parsed = parseServerInfo(value.server);
    if (!parsed) return null;
    server = parsed;
  }

  return {
    version: value.version.trim(),
    readOnly: value.readOnly === true,
    branding,
    features,
    ...(typeof value.workspace === "string"
      ? { workspace: value.workspace }
      : {}),
    ...(capabilities ? { capabilities } : {}),
    ...(server ? { server } : {}),
  };
}

export function applyRuntimeConfig(config: RuntimeConfig): void {
  for (const [id, enabled] of Object.entries(config.features)) {
    setFeatureEnabled(id as FeatureId, enabled);
  }
  if (typeof document !== "undefined") {
    document.title = config.branding.name;
  }
  if (config.capabilities) {
    configurePlatformCapabilities(config.capabilities);
  }
}

export interface FetchRuntimeConfigOptions {
  baseUrl: string;
  token?: string;
  fetchImpl?: typeof fetch;
  timeoutMs?: number;
}

export async function fetchRuntimeConfig({
  baseUrl,
  token,
  fetchImpl = fetch,
  timeoutMs = 1500,
}: FetchRuntimeConfigOptions): Promise<RuntimeConfig | null> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const response = await fetchImpl(new URL("/config.json", baseUrl).toString(), {
      headers: token ? { Authorization: `Bearer ${token}` } : undefined,
      cache: "no-store",
      signal: controller.signal,
    });
    if (!response.ok) return null;
    return parseRuntimeConfig(await response.json());
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

export async function loadAndApplyRuntimeConfig(
  baseUrl: string,
  token?: string,
  fetchImpl?: typeof fetch,
): Promise<RuntimeConfig | null> {
  const config = await fetchRuntimeConfig({ baseUrl, token, fetchImpl });
  if (config) applyRuntimeConfig(config);
  return config;
}
