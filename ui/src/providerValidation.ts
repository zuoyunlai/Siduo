import validation from "./settings/providerValidationCases.json";
import { translate } from "./i18n";

/**
 * Rules shared with the Rust side through
 * `ui/src/settings/providerValidationCases.json`; Rust parses the same file so
 * the numeric bounds and accepted URL/env shapes cannot drift.
 */
export const PROVIDER_LIMITS = {
  timeoutSeconds: validation.numbers.timeout,
  retries: validation.numbers.retries,
  retryIntervalMs: validation.numbers.retryInterval,
  contextLimitMin: validation.numbers.contextLimitMin,
  maxModels: validation.limits.maxModels,
  maxFileBytes: validation.limits.maxFileBytes,
};

export function isValidApiKeyEnv(name: string): boolean {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(name.trim());
}

/** True for `http://` URLs whose host is the local machine. */
export function isLoopbackHttpUrl(raw: string): boolean {
  try {
    const url = new URL(raw.trim());
    if (url.protocol !== "http:") return false;
    const host = url.hostname.toLowerCase();
    return (
      host === "localhost" ||
      host === "[::1]" ||
      host === "::1" ||
      /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host)
    );
  } catch {
    return false;
  }
}

export interface ProviderDraftLike {
  id: string;
  displayName: string;
  baseUrl: string;
  apiKeyEnv: string;
  models: Array<{ name: string; contextLimit: string }>;
  timeout: string;
  retries: string;
  initialInterval: string;
  maxInterval: string;
}

function inRange(raw: string, min: number, max: number): boolean {
  if (!/^\d+$/.test(raw)) return false;
  const value = Number(raw);
  return value >= min && value <= max;
}

export function validateProviderDraft(
  draft: ProviderDraftLike,
  t: (
    source: string,
    params?: Record<string, string | number>,
  ) => string = translate,
): string | null {
  if (!/^[A-Za-z0-9_-]+$/.test(draft.id.trim())) {
    return t("供应商 ID 只能包含字母、数字、- 和 _");
  }
  if (!draft.displayName.trim()) return t("显示名称不能为空");
  if (!draft.baseUrl.trim()) return t("API 地址不能为空");
  if (!draft.apiKeyEnv.trim()) return t("环境变量名不能为空");
  if (!isValidApiKeyEnv(draft.apiKeyEnv)) {
    return t("环境变量名只能包含字母、数字和下划线，且不能以数字开头");
  }
  if (draft.models.length === 0) return t("至少保留一个模型");
  if (draft.models.length > PROVIDER_LIMITS.maxModels) {
    return t("模型数量超过上限");
  }
  const timeout = draft.timeout.trim();
  if (
    timeout &&
    !inRange(
      timeout,
      PROVIDER_LIMITS.timeoutSeconds.min,
      PROVIDER_LIMITS.timeoutSeconds.max,
    )
  ) {
    return t("超时（秒）必须是 1 到 86400 之间的整数");
  }
  const retries = draft.retries.trim();
  if (
    retries &&
    !inRange(retries, PROVIDER_LIMITS.retries.min, PROVIDER_LIMITS.retries.max)
  ) {
    return t("重试次数必须是 0 到 20 之间的整数");
  }
  for (const interval of [
    draft.initialInterval.trim(),
    draft.maxInterval.trim(),
  ]) {
    if (
      interval &&
      !inRange(
        interval,
        PROVIDER_LIMITS.retryIntervalMs.min,
        PROVIDER_LIMITS.retryIntervalMs.max,
      )
    ) {
      return t("重试退避必须是 1 到 3600000 之间的整数");
    }
  }
  if (
    draft.initialInterval.trim() &&
    draft.maxInterval.trim() &&
    Number(draft.initialInterval) > Number(draft.maxInterval)
  ) {
    return t("重试退避初始值不能大于上限");
  }
  const seen = new Set<string>();
  for (const model of draft.models) {
    const name = model.name.trim();
    if (!name) return t("模型名称不能为空");
    if (seen.has(name)) return t("模型名称重复：{detail}", { detail: name });
    seen.add(name);
    const limit = model.contextLimit.trim();
    if (
      limit &&
      (!/^\d+$/.test(limit) || Number(limit) < PROVIDER_LIMITS.contextLimitMin)
    ) {
      return t("上下文上限必须是正整数");
    }
  }
  return null;
}
