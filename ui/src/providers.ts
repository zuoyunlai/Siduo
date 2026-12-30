import { createVersionedStorage } from "./settings/schema";

const PROVIDER_STORAGE_KEY = "siduo.provider";
const MODEL_STORAGE_KEY = "siduo.lastModels";
const LEGACY_MODEL_STORAGE_PREFIX = "siduo.model.";

function parseModelMap(
  value: unknown,
): Record<string, string> | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    return undefined;
  }
  const map: Record<string, string> = {};
  for (const [provider, model] of Object.entries(value)) {
    if (typeof model === "string") map[provider] = model;
  }
  return map;
}

const modelStorage = createVersionedStorage<Record<string, string>>({
  key: MODEL_STORAGE_KEY,
  version: 1,
  empty: () => ({}),
  parse: parseModelMap,
});

export function loadLastModel(providerId: string): string | null {
  if (!providerId) return null;
  const models = modelStorage.load();
  if (models[providerId]) return models[providerId];
  try {
    const legacy = localStorage.getItem(
      LEGACY_MODEL_STORAGE_PREFIX + providerId,
    );
    if (!legacy) return null;
    models[providerId] = legacy;
    modelStorage.save(models);
    return legacy;
  } catch {
    return null;
  }
}

export function saveLastModel(providerId: string, modelId: string): void {
  if (!providerId) return;
  const models = modelStorage.load();
  models[providerId] = modelId;
  modelStorage.save(models);
  try {
    localStorage.removeItem(LEGACY_MODEL_STORAGE_PREFIX + providerId);
  } catch {
    // Storage may be unavailable; the session still switches.
  }
}

const providerStorage = createVersionedStorage({
  key: PROVIDER_STORAGE_KEY,
  version: 1,
  empty: () => "",
  parse: (value) => (typeof value === "string" ? value : undefined),
});

export function loadLastProvider(fallback = ""): string {
  return providerStorage.load() || fallback;
}

export function saveLastProvider(providerId: string): void {
  providerStorage.save(providerId);
}

export interface PersistedDefaultModel {
  providerId: string;
  modelId?: string | null;
}

/**
 * Keeps the current default provider when it has a key; otherwise falls back
 * to the first provider with a saved key so a new chat never lands on a
 * provider that would immediately fail authentication.
 */
export function pickDefaultProvider(
  providers: Array<{ id: string; hasKey?: boolean }>,
  current: string,
): string {
  if (providers.some((provider) => provider.id === current && provider.hasKey === true)) {
    return current;
  }
  return providers.find((provider) => provider.hasKey === true)?.id ?? current;
}

/** Pulls the Rust-stored default provider/model into the localStorage cache. */
export async function hydrateDefaultModelFromBackend(): Promise<void> {
  try {
    const core = await import("@tauri-apps/api/core");
    if (!core.isTauri()) return;
    const saved = await core.invoke<PersistedDefaultModel | null>(
      "get_default_model",
    );
    if (!saved?.providerId) return;
    saveLastProvider(saved.providerId);
    if (saved.modelId) saveLastModel(saved.providerId, saved.modelId);
  } catch {
    // localStorage stays the cache when the backend is unavailable.
  }
}

/** Mirrors the selected default provider/model into the Rust-side store. */
export async function persistDefaultModel(
  providerId: string,
  modelId?: string | null,
): Promise<void> {
  if (!providerId) return;
  try {
    const core = await import("@tauri-apps/api/core");
    if (!core.isTauri()) return;
    await core.invoke("set_default_model", {
      providerId,
      modelId: modelId ?? null,
    });
  } catch {
    // localStorage stays the cache when the backend is unavailable.
  }
}

/**
 * Provider ids that have a saved API key. `list_model_providers` returns every
 * provider file (built-in presets included) whether or not a key is stored, so
 * the composer picker must filter by `hasKey` rather than by presence.
 */
export function configuredProviderIds(
  providers: Array<{ id: string; hasKey?: boolean }>,
): Set<string> {
  return new Set(
    providers
      .filter((provider) => provider.hasKey === true)
      .map((provider) => provider.id),
  );
}

/** Only offer providers with a saved key, plus the current one. */
export function visibleProviderOptions<T extends { value: string }>(
  options: T[],
  configured: Set<string> | null,
  current?: string,
): T[] {
  if (configured === null) return options;
  return options.filter(
    (option) => configured.has(option.value) || option.value === current,
  );
}
