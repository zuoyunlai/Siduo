import { translate } from "./i18n";
import { getAcpCloseReason } from "./acp/closeReason";

function withCloseReason(message: string): string {
  if (!message.includes("ACP connection closed")) return message;
  const reason = getAcpCloseReason();
  return reason ? translate("后端连接已断开：{reason}", { reason }) : message;
}

function errorData(error: unknown): unknown {
  return error instanceof Error ? (error as { data?: unknown }).data : undefined;
}

function isCreditsExhausted(data: unknown, message: string): boolean {
  if (data && typeof data === "object") {
    const reason = (data as { reason?: unknown }).reason;
    if (reason === "credits_exhausted") return true;
  }
  return /add more credits|insufficient balance/i.test(message);
}

function isAuthRequired(message: string): boolean {
  return /authentication required|invalid api key|incorrect api key/i.test(
    message,
  );
}

function isTurnFailed(data: unknown): boolean {
  return (
    !!data &&
    typeof data === "object" &&
    (data as { reason?: unknown }).reason === "turn_failed"
  );
}

export function errorText(error: unknown): string {
  return localizeMcpError(
    withCloseReason(error instanceof Error ? error.message : String(error)),
  );
}

const MCP_ERROR_TEMPLATES: Array<{
  pattern: RegExp;
  key: string;
  param: string;
}> = [
  {
    pattern: /^同一 host 下 MCP 服务器名称必须唯一：(.+)$/,
    key: "同一 host 下 MCP 服务器名称必须唯一：{name}",
    param: "name",
  },
  {
    pattern: /^同一 host 下 MCP 服务器名称已存在或重复：(.+)$/,
    key: "同一 host 下 MCP 服务器名称已存在或重复：{name}",
    param: "name",
  },
  {
    pattern: /^MCP 服务器不存在：(.+)$/,
    key: "MCP 服务器不存在：{target}",
    param: "target",
  },
  {
    pattern: /^MCP 服务器 id 已存在：(.+)$/,
    key: "MCP 服务器 id 已存在：{id}",
    param: "id",
  },
  {
    pattern: /^未授权的 MCP 条目：(.+)$/,
    key: "未授权的 MCP 条目：{name}",
    param: "name",
  },
  {
    pattern: /^MCP 条目未授权或授权目标已变化：(.+)$/,
    key: "MCP 条目未授权或授权目标已变化：{name}",
    param: "name",
  },
  {
    pattern: /^MCP 请求目标与已确认条目不一致：(.+)$/,
    key: "MCP 请求目标与已确认条目不一致：{name}",
    param: "name",
  },
  {
    pattern: /^缺少 MCP 凭据：(.+)$/,
    key: "缺少 MCP 凭据：{name}",
    param: "name",
  },
  {
    pattern: /^MCP OAuth 尚未授权：(.+)$/,
    key: "MCP OAuth 尚未授权：{name}",
    param: "name",
  },
  {
    pattern: /^远端 host 未确认凭据投递：(.+)$/,
    key: "远端 host 未确认凭据投递：{name}",
    param: "name",
  },
  {
    pattern: /^MCP 条目名称重复，拒绝注入：(.+)$/,
    key: "MCP 条目名称重复，拒绝注入：{name}",
    param: "name",
  },
];

const MCP_ERROR_KEYS = new Set([
  "MCP 服务器 id 不合法",
  "MCP host id 不合法",
  "siduo 为保留的 MCP 标识，仅内置条目可用",
  "MCP 服务器名称不能为空且不超过 200 个字符",
  "MCP 服务器名称包含控制字符",
  "MCP 服务器状态值不合法",
  "MCP 服务器来源值不合法",
  "MCP 工作目录不合法",
  "stdio MCP 必须填写命令",
  "MCP 命令包含控制字符",
  "MCP 参数数量或长度超限",
  "HTTP MCP 地址必须以 http:// 或 https:// 开头",
  "HTTP MCP 地址不是有效的 URL",
  "HTTP MCP 地址缺少主机",
  "HTTP MCP 地址不能包含用户名或密码",
  "非本机 HTTP MCP 地址必须使用 HTTPS",
  "MCP transport 只能是 stdio 或 http",
  "MCP 环境变量或 header 名称不合法",
  "MCP 环境变量名称重复",
  "MCP header 名称重复",
  "工作区覆盖缺少 workspaceId",
  "内置 MCP 条目不可修改",
  "内置 MCP 条目不可删除",
  "MCP 授权标识不合法",
  "MCP 服务器不存在",
  "mcpServers 必须是数组",
  "MCP 条目缺少 name",
  "只有 HTTP MCP 服务器支持 OAuth",
  "OAuth 客户端 ID 不合法",
  "MCP OAuth 目标标识不合法",
  "OAuth 授权目标已变化，需要重新授权",
  "授权服务器不支持动态客户端注册",
  "导入模式只能是 copy 或 move",
  "导入前需要逐条确认",
  "导入候选存在重复条目",
  "来源配置已变化，请重新扫描后再导入",
  "未受信任的工作区配置不能导入",
  "MCP 凭据目标标识不合法",
  "MCP 凭据字段不合法",
  "MCP 凭据目标不合法",
  "MCP OAuth 凭据目标不合法",
]);

/** Translates the Rust MCP command errors the UI surfaces via `t()`. */
function localizeMcpError(message: string): string {
  for (const template of MCP_ERROR_TEMPLATES) {
    const match = template.pattern.exec(message);
    if (match) {
      return translate(template.key, { [template.param]: match[1] });
    }
  }
  if (MCP_ERROR_KEYS.has(message)) {
    return translate(message);
  }
  return message;
}

export function errorMessage(error: unknown): string {
  const message = withCloseReason(
    error instanceof Error ? error.message : String(error),
  );
  const localized = localizeMcpError(message);
  const data = errorData(error);
  // The engine forwards provider errors verbatim in English; show Chinese
  // hints for the recognizable cases instead of stacking the raw JSON reason.
  if (isCreditsExhausted(data, message)) {
    return translate("模型服务额度不足，请确认服务商账户余额后重新发送。");
  }
  if (isAuthRequired(message)) {
    return translate("需要登录模型服务商，请检查设置中的 API Key 与账户状态后重试。");
  }
  if (/rate limit|too many requests/i.test(message)) {
    return translate("模型服务请求过于频繁（被限流），请稍后重试。");
  }
  if (/maximum context|context length|context window|too many tokens/i.test(message)) {
    return translate("输入超出模型上下文上限，请压缩上下文或减少附件后重试。");
  }
  if (/network error|connection (refused|reset)|ECONNREFUSED|timed out/i.test(message)) {
    return translate("网络连接异常，请检查网络后重试。");
  }
  if (isTurnFailed(data)) {
    return localized.trim() || translate("本轮处理失败，请稍后重试。");
  }
  if (data === undefined || data === null || data === "") {
    return localized;
  }
  const detail = typeof data === "string" ? data : JSON.stringify(data);
  return `${localized}: ${detail}`;
}
