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
  return withCloseReason(error instanceof Error ? error.message : String(error));
}

export function errorMessage(error: unknown): string {
  const message = withCloseReason(
    error instanceof Error ? error.message : String(error),
  );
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
    return message.trim() || translate("本轮处理失败，请稍后重试。");
  }
  if (data === undefined || data === null || data === "") {
    return message;
  }
  const detail = typeof data === "string" ? data : JSON.stringify(data);
  return `${message}: ${detail}`;
}
