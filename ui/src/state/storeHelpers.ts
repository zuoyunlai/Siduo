import { redactText } from "../redaction";

export function uniqueId(prefix: string): string {
  const cryptoApi = globalThis.crypto;
  if (cryptoApi && typeof cryptoApi.randomUUID === "function") {
    return `${prefix}-${cryptoApi.randomUUID()}`;
  }
  return `${prefix}-${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

export function formatDetails(value: unknown): string | undefined {
  if (value === undefined || value === null) return undefined;
  try {
    const text = JSON.stringify(value, null, 2);
    return text.length > 2000
      ? `${redactText(text.slice(0, 2000))}…`
      : redactText(text);
  } catch {
    return redactText(String(value).slice(0, 2000));
  }
}

export function textFromToolCallContent(content: unknown): string | undefined {
  if (!Array.isArray(content)) return undefined;
  const text = content
    .map((block) => {
      if (!block || typeof block !== "object") return "";
      const entry = block as { type?: unknown; content?: unknown };
      if (entry.type !== "content") return "";
      if (!entry.content || typeof entry.content !== "object") return "";
      const inner = entry.content as { type?: unknown; text?: unknown };
      return inner.type === "text" && typeof inner.text === "string"
        ? inner.text
        : "";
    })
    .join("\n")
    .trim();
  return text || undefined;
}

export function configOptionsFrom(response: unknown): unknown | null {
  if (
    response &&
    typeof response === "object" &&
    Array.isArray((response as { configOptions?: unknown }).configOptions)
  ) {
    return (response as { configOptions: unknown }).configOptions;
  }
  return null;
}

export function withConfigValue(
  configOptions: unknown,
  configId: string,
  value: string,
): unknown {
  if (!Array.isArray(configOptions)) return configOptions;
  return configOptions.map((option) =>
    typeof option === "object" &&
    option !== null &&
    (option as { id?: string }).id === configId
      ? { ...option, currentValue: value }
      : option,
  );
}

interface ConfigOptionView {
  currentValue?: string;
  options?: Array<{ value: string; name?: string }>;
}

function findConfigOption(
  configOptions: unknown,
  configId: string,
): ConfigOptionView | undefined {
  if (!Array.isArray(configOptions)) return undefined;
  return configOptions.find(
    (option) =>
      typeof option === "object" &&
      option !== null &&
      (option as { id?: string }).id === configId,
  ) as ConfigOptionView | undefined;
}

export function configValue(
  configOptions: unknown,
  configId: string,
): string | undefined {
  return findConfigOption(configOptions, configId)?.currentValue;
}

/**
 * A trailing bracket group is a display hint a backend appends to its model
 * list (`deepseek-flash[1M]`), not part of the model id the provider API
 * accepts. Siduo must never hand the suffixed form to a backend it did not
 * generate itself.
 */
const MODEL_DISPLAY_SUFFIX = /\s*\[[^\]]*\]$/;

export function normalizeModelId(modelId: string): string {
  let name = modelId.trim();
  while (MODEL_DISPLAY_SUFFIX.test(name)) {
    const stripped = name.replace(MODEL_DISPLAY_SUFFIX, "").trim();
    if (!stripped) break;
    name = stripped;
  }
  return name;
}

/**
 * True when the backend's own `provider` option lists `providerId`. A saved
 * provider from another backend (`siduo-deepseek`) must not be pushed onto a
 * backend that never registered it: the backend answers "Unknown provider".
 */
export function providerAdvertised(
  configOptions: unknown,
  providerId: string,
): boolean {
  const wanted = providerId.trim();
  if (!wanted) return false;
  return (
    findConfigOption(configOptions, "provider")?.options?.some(
      (option) => option.value === wanted,
    ) ?? false
  );
}

/**
 * Maps a saved or remembered model id onto the value the current backend
 * actually lists, dropping display suffixes on the way. Returns the id to send,
 * or `""` when there is nothing to send.
 */
export function resolveModelId(
  configOptions: unknown,
  modelId: string,
): string {
  const wanted = normalizeModelId(modelId);
  if (!wanted) return "";
  const listed = findConfigOption(configOptions, "model")?.options;
  if (!listed || listed.length === 0) return wanted;
  const match =
    listed.find((option) => normalizeModelId(option.value) === wanted) ??
    listed.find((option) => normalizeModelId(option.name ?? "") === wanted);
  return match ? normalizeModelId(match.value) : wanted;
}
