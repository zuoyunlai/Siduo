import { translate } from "./i18n";

/**
 * Provider-model commands in Rust return `siduo.provider.<code>` or
 * `siduo.provider.<code>\u001f<detail>` instead of composing user-facing text
 * (CLAUDE.md: Rust must not build UI copy). This module owns the wording.
 */
const PREFIX = "siduo.provider.";
const DETAIL_SEPARATOR = "\u001f";

export const PROVIDER_ERROR_CODES = [
  "config_too_large",
  "config_missing",
  "config_unreadable",
  "reserved_account",
  "id_required",
  "id_invalid",
  "id_reserved_name",
  "display_name_required",
  "base_url_required",
  "env_required",
  "env_invalid",
  "env_reserved",
  "models_required",
  "models_too_many",
  "timeout_invalid",
  "retries_invalid",
  "retry_interval_invalid",
  "retry_interval_inverted",
  "model_name_required",
  "model_duplicate",
  "context_limit_invalid",
  "thinking_format_unknown",
  "file_name_invalid",
  "file_missing",
  "write_failed",
  "env_builtin_used",
  "env_in_use",
  "builtin_conflict",
  "provider_exists",
  "id_change_unsupported",
  "config_unparsable",
  "config_name_missing",
  "file_not_invalid",
  "provider_not_builtin",
  "import_invalid",
  "import_too_many",
  "models_unparsable",
  "config_too_large_write",
  "backup_failed",
  "builtin_undeletable",
  "delete_key_clear_failed",
  "delete_failed",
  "provider_unknown",
  "provider_required",
  "default_model_unknown",
  "key_save_failed",
  "key_clear_failed",
  "key_required",
  "url_invalid",
  "url_scheme",
  "url_no_host",
  "url_https_required",
  "url_credentials",
  "models_response_too_large",
  "models_response_read_failed",
  "fetch_failed",
  "models_response_invalid_json",
  "http_client_init_failed",
  "saved_endpoint_mismatch",
] as const;

function translateError(code: string, detail: string): string | null {
  const t = (template: string) => translate(template, { detail });
  switch (code) {
    case "config_too_large":
      return t("供应商配置文件超过 1 MiB");
    case "config_missing":
      return t("供应商配置文件不存在");
    case "config_unreadable":
      return t("读取供应商配置失败：{detail}");
    case "reserved_account":
      return t("供应商 ID 与保留账号冲突：{detail}");
    case "id_required":
      return t("供应商 ID 不能为空");
    case "id_invalid":
      return t("供应商 ID 只能包含字母、数字、- 和 _");
    case "id_reserved_name":
      return t("供应商 ID 是 Windows 保留设备名：{detail}");
    case "display_name_required":
      return t("显示名称不能为空");
    case "base_url_required":
      return t("API 地址不能为空");
    case "env_required":
      return t("环境变量名不能为空");
    case "env_invalid":
      return t("环境变量名只能包含字母、数字和下划线，且不能以数字开头：{detail}");
    case "env_reserved":
      return t("环境变量名不能使用保留变量：{detail}");
    case "models_required":
      return t("至少保留一个模型");
    case "models_too_many":
      return t("模型数量超过上限：{detail}");
    case "timeout_invalid":
      return t("超时（秒）必须是 1 到 86400 之间的整数");
    case "retries_invalid":
      return t("重试次数必须是 0 到 20 之间的整数");
    case "retry_interval_invalid":
      return t("重试退避必须是 1 到 3600000 之间的整数");
    case "retry_interval_inverted":
      return t("重试退避初始值不能大于上限");
    case "model_name_required":
      return t("模型名称不能为空");
    case "model_duplicate":
      return t("模型名称重复：{detail}");
    case "context_limit_invalid":
      return t("上下文上限必须大于 0：{detail}");
    case "thinking_format_unknown":
      return t("未知的思考回放格式：{detail}");
    case "file_name_invalid":
      return t("供应商文件名无效：{detail}");
    case "file_missing":
      return t("供应商文件不存在：{detail}");
    case "write_failed":
      return t("保存供应商配置失败：{detail}");
    case "env_builtin_used":
      return t("环境变量名已被内置供应商使用：{detail}");
    case "env_in_use":
      return t("环境变量名已被供应商 {detail} 使用");
    case "builtin_conflict":
      return t("供应商 ID 与内置供应商冲突：{detail}");
    case "provider_exists":
      return t("供应商 ID 已存在：{detail}");
    case "id_change_unsupported":
      return t("编辑供应商时不能修改供应商 ID：{detail}");
    case "config_unparsable":
      return t("供应商配置文件不是有效的 JSON：{detail}");
    case "config_name_missing":
      return t("供应商配置缺少名称（name）");
    case "file_not_invalid":
      return t("该供应商配置有效，请从供应商列表删除");
    case "provider_not_builtin":
      return t("只有内置供应商可以恢复预置默认：{detail}");
    case "import_invalid":
      return t("导入的供应商配置格式无效：{detail}");
    case "import_too_many":
      return t("一次最多导入 {detail} 个供应商");
    case "models_unparsable":
      return t("供应商文件包含无法解析的模型条目，请先修复或删除");
    case "config_too_large_write":
      return t("保存后的供应商配置超过 1 MiB");
    case "backup_failed":
      return t("备份损坏的供应商文件失败：{detail}");
    case "builtin_undeletable":
      return t("内置供应商不能删除");
    case "delete_key_clear_failed":
      return t("清除凭据失败，供应商未删除：{detail}");
    case "delete_failed":
      return t("删除供应商文件失败：{detail}");
    case "provider_unknown":
      return t("未知的供应商：{detail}");
    case "provider_required":
      return t("请选择默认供应商");
    case "default_model_unknown":
      return t("默认模型不在该供应商的模型目录中：{detail}");
    case "key_save_failed":
      return t("保存 API 密钥失败：{detail}");
    case "key_clear_failed":
      return t("清除 API 密钥失败：{detail}");
    case "key_required":
      return t("API 密钥不能为空");
    case "url_invalid":
      return t("API 地址无效");
    case "url_scheme":
      return t("API 地址必须使用 http 或 https");
    case "url_no_host":
      return t("API 地址缺少主机名");
    case "url_https_required":
      return t("API 地址必须使用 https（仅本机回环地址允许 http）");
    case "url_credentials":
      return t("API 地址不能包含用户名或密码");
    case "models_response_too_large":
      return t("模型列表响应过大");
    case "models_response_read_failed":
      return t("读取模型列表响应失败：{detail}");
    case "fetch_failed":
      return t("拉取模型失败：{detail}");
    case "models_response_invalid_json":
      return t("模型列表响应不是有效的 JSON");
    case "http_client_init_failed":
      return t("初始化网络客户端失败：{detail}");
    case "saved_endpoint_mismatch":
      return t("API 地址与已保存的供应商配置不一致，无法使用已保存的密钥拉取模型");
    default:
      return null;
  }
}

export function providerErrorText(error: unknown): string {
  const message = error instanceof Error ? error.message : String(error);
  if (!message.startsWith(PREFIX)) return message;
  const rest = message.slice(PREFIX.length);
  const separator = rest.indexOf(DETAIL_SEPARATOR);
  const code = separator === -1 ? rest : rest.slice(0, separator);
  const detail = separator === -1 ? "" : rest.slice(separator + 1);
  return translateError(code, detail) ?? message;
}

/** Human-readable reason for a failed `test_model_provider_connection` probe. */
export function providerConnectionErrorText(
  errorKind?: string | null,
  status?: number | null,
): string {
  switch (errorKind) {
    case "unauthorized":
      return translate("鉴权失败，请检查 API 密钥");
    case "timeout":
      return translate("请求超时");
    case "tls":
      return translate("证书校验失败");
    case "network":
      return translate("网络不可达");
    case "invalid_response":
      return translate("响应不是有效的 JSON");
    case "response":
      return translate("读取响应失败");
    case "http":
      return translate("服务返回错误状态：HTTP {status}", {
        status: status ?? 0,
      });
    default:
      return translate("连接失败（HTTP {status}）", { status: status ?? 0 });
  }
}
