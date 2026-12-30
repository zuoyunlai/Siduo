import { Check, Copy } from "lucide-react";
import { useT } from "../../i18n";
import { localizeBackendMessage } from "../../backendMessages";
import { redactErrorDetails } from "../../redaction";

export interface ConnectionTestView {
  ok: boolean;
  problems: string[];
  /** Absent on older views (remote SSH result); treated as confirmed. */
  confirmed?: boolean;
  reason?: string | null;
  elapsedMs?: number | null;
  live?: {
    agentName?: string | null;
    agentVersion?: string | null;
    protocolVersion?: number | null;
    capabilities?: unknown;
  } | null;
}

interface ConnectionTestResultProps {
  view: ConnectionTestView;
  copied: boolean;
  onCopy: () => void;
  showLive?: boolean;
}

export function ConnectionTestResult({
  view,
  copied,
  onCopy,
  showLive = false,
}: ConnectionTestResultProps) {
  const t = useT();
  const confirmed = view.confirmed !== false;
  // `ok` alone only means "no static problem" for an unconfirmed profile; it
  // must never be presented as a successful connection test.
  const passed = view.ok && confirmed;
  const staticOnly = view.ok && !confirmed;
  const capabilityNames = (() => {
    const caps = view.live?.capabilities;
    if (!caps || typeof caps !== "object" || Array.isArray(caps)) return "";
    return Object.entries(caps as Record<string, unknown>)
      .filter(([, value]) => value !== false && value !== null && value !== undefined)
      .map(([key]) => key)
      .join(", ");
  })();
  const detailLines = [...view.problems];
  if (view.reason) detailLines.push(view.reason);
  return (
    <div className="space-y-1 text-xs">
      <p
        className={
          passed
            ? "text-success"
            : staticOnly
              ? "text-muted-foreground"
              : "text-destructive"
        }
      >
        {passed
          ? t("连接正常")
          : staticOnly
            ? t("配置有效，但尚未确认信任，未执行连接测试")
            : t("连接失败")}
        {view.elapsedMs !== null && view.elapsedMs !== undefined
          ? ` · ${t("耗时 {ms} 毫秒", { ms: view.elapsedMs })}`
          : ""}
      </p>
      {showLive && view.live?.agentName ? (
        <p className="text-muted-foreground">
          {t("智能体：{value}", {
            value: [view.live.agentName, view.live.agentVersion]
              .filter((part) => part !== null && part !== undefined && part !== "")
              .join(" "),
          })}
        </p>
      ) : null}
      {showLive &&
      view.live?.protocolVersion !== null &&
      view.live?.protocolVersion !== undefined ? (
        <p className="text-muted-foreground">
          {t("协议版本 {version}", {
            version: view.live.protocolVersion,
          })}
        </p>
      ) : null}
      {showLive && capabilityNames ? (
        <p className="text-muted-foreground">
          {t("可用能力：{value}", { value: capabilityNames })}
        </p>
      ) : null}
      {view.reason ? (
        <p className="text-muted-foreground">
          {t("原因：{reason}", {
            reason: localizeBackendMessage(
              redactErrorDetails(view.reason) || t("详细信息已隐去"),
              t,
            ),
          })}
        </p>
      ) : null}
      {detailLines.length > 0 ? (
        <details className="rounded-md border border-border p-2">
          <summary className="cursor-pointer text-muted-foreground">
            {t("错误详情")}
          </summary>
          {view.problems.length > 0 ? (
            <ul className="mt-1 list-disc space-y-1 pl-4 text-destructive">
              {view.problems.map((problem, index) => (
                <li key={`${index}-${problem}`}>
                  {localizeBackendMessage(
                    redactErrorDetails(problem) || t("详细信息已隐去"),
                    t,
                  )}
                </li>
              ))}
            </ul>
          ) : null}
          <button
            type="button"
            aria-label={t("复制错误详情")}
            onClick={onCopy}
            className="mt-1 flex items-center gap-1 rounded-md border border-border px-2 py-0.5 text-xs text-muted-foreground hover:text-foreground"
          >
            {copied ? (
              <Check className="h-3 w-3" />
            ) : (
              <Copy className="h-3 w-3" />
            )}
            {copied ? t("已复制") : t("复制")}
          </button>
        </details>
      ) : null}
    </div>
  );
}
