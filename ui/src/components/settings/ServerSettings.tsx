import { useEffect, useState } from "react";
import { Check, Server, X } from "lucide-react";
import { storedBootstrap } from "../../bootstrap";
import { errorText } from "../../errors";
import { useT } from "../../i18n";
import type { PlatformCapabilities } from "../../platform/policy";
import { parseRuntimeConfig, type RuntimeConfig } from "../../runtimeConfig";

const CAPABILITY_LABELS: Array<[keyof PlatformCapabilities, string]> = [
  ["settings", "服务器设置"],
  ["backends", "多后端"],
  ["git", "Git 面板"],
  ["workspaceCreate", "新建工作区"],
  ["workspaceWrite", "编辑与写入"],
  ["workspaceFiles", "工作区文件"],
  ["fileSearch", "文件搜索"],
  ["notifications", "系统通知"],
  ["openPath", "打开本机路径"],
  ["pairing", "远程配对"],
  ["localControl", "本地控制"],
  ["preview", "预览"],
  ["voice", "语音"],
];

function serverBase(acpUrl: string): string {
  try {
    return new URL(acpUrl.replace(/^ws/, "http")).origin;
  } catch {
    return "";
  }
}

function payloadError(payload: unknown, status: number): string {
  if (
    payload &&
    typeof payload === "object" &&
    typeof (payload as { error?: unknown }).error === "string"
  ) {
    return (payload as { error: string }).error;
  }
  return `HTTP ${status}`;
}

export function ServerSettings() {
  const t = useT();
  const [config, setConfig] = useState<RuntimeConfig | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const bootstrap = storedBootstrap();
  const base = bootstrap ? serverBase(bootstrap.acpUrl) : "";
  const token = bootstrap?.token ?? "";

  async function load() {
    if (!base || !token) {
      setLoading(false);
      setError(t("未找到服务器连接信息，请重新打开访问链接"));
      return;
    }
    setLoading(true);
    try {
      const response = await fetch(`${base}/config.json`, {
        headers: { Authorization: `Bearer ${token}` },
        cache: "no-store",
      });
      if (!response.ok) {
        throw new Error(`HTTP ${response.status}`);
      }
      const parsed = parseRuntimeConfig(await response.json());
      if (!parsed) {
        throw new Error(t("服务器返回了无法识别的配置"));
      }
      setConfig(parsed);
      setError(null);
    } catch (loadError) {
      setError(
        t("读取服务器配置失败：{message}", { message: errorText(loadError) }),
      );
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function changeReadOnly(next: boolean) {
    if (!config || saving) return;
    setSaving(true);
    setNotice(null);
    setError(null);
    try {
      const response = await fetch(`${base}/api/settings`, {
        method: "POST",
        headers: {
          Authorization: `Bearer ${token}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({ readOnly: next }),
      });
      const payload: unknown = await response.json().catch(() => null);
      if (!response.ok) {
        throw new Error(payloadError(payload, response.status));
      }
      const parsed = parseRuntimeConfig(payload);
      setConfig(parsed ?? { ...config, readOnly: next });
      setNotice(t("已保存；刷新页面后生效"));
    } catch (saveError) {
      setError(
        t("保存服务器设置失败：{message}", { message: errorText(saveError) }),
      );
    } finally {
      setSaving(false);
    }
  }

  if (loading) {
    return (
      <p className="text-sm text-muted-foreground">{t("读取中…")}</p>
    );
  }

  return (
    <div className="space-y-4">
      <div>
        <h3 className="flex items-center gap-2 text-sm font-medium">
          <Server className="h-4 w-4 text-muted-foreground" />
          {t("服务器模式")}
        </h3>
        <p className="mt-1 text-xs text-muted-foreground">
          {t("网页端与桌面端共用同一份界面；服务器模式的能力由服务端声明。")}
        </p>
      </div>

      {error ? (
        <p
          role="alert"
          className="rounded-md border border-destructive/40 p-2 text-xs text-destructive"
        >
          {error}
        </p>
      ) : null}

      {config ? (
        <>
          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 rounded-md border border-border p-3 text-sm">
            <dt className="text-muted-foreground">{t("版本")}</dt>
            <dd>{config.version}</dd>
            <dt className="text-muted-foreground">{t("工作区")}</dt>
            <dd className="break-all">{config.workspace ?? "—"}</dd>
            <dt className="text-muted-foreground">{t("后端")}</dt>
            <dd>{config.server?.backend ?? "—"}</dd>
            <dt className="text-muted-foreground">{t("模型服务")}</dt>
            <dd>{config.server?.provider ?? "—"}</dd>
            <dt className="text-muted-foreground">{t("模型")}</dt>
            <dd>{config.server?.model ?? "—"}</dd>
          </dl>

          <div className="rounded-md border border-border p-3">
            <label className="flex items-start gap-2 text-sm">
              <input
                type="checkbox"
                checked={config.readOnly}
                disabled={saving}
                onChange={(event) => void changeReadOnly(event.target.checked)}
                className="mt-0.5"
              />
              <span>
                <span className="font-medium">{t("只读模式")}</span>
                <span className="mt-1 block text-xs text-muted-foreground">
                  {t(
                    "开启后网页端只能查看，不能发送消息或审批。刷新页面后生效。",
                  )}
                </span>
              </span>
            </label>
            {saving ? (
              <p className="mt-2 text-xs text-muted-foreground">
                {t("保存中…")}
              </p>
            ) : null}
            {notice ? (
              <p role="status" className="mt-2 text-xs text-muted-foreground">
                {notice}
              </p>
            ) : null}
          </div>

          {config.capabilities ? (
            <div>
              <h4 className="text-sm font-medium">{t("服务端能力")}</h4>
              <ul className="mt-2 grid grid-cols-2 gap-1 text-xs sm:grid-cols-3">
                {CAPABILITY_LABELS.map(([key, label]) => {
                  const enabled = config.capabilities?.[key] === true;
                  return (
                    <li key={key} className="flex items-center gap-1.5">
                      {enabled ? (
                        <Check
                          aria-hidden="true"
                          className="h-3.5 w-3.5 shrink-0"
                        />
                      ) : (
                        <X
                          aria-hidden="true"
                          className="h-3.5 w-3.5 shrink-0 text-muted-foreground"
                        />
                      )}
                      <span
                        className={
                          enabled ? "" : "text-muted-foreground"
                        }
                      >
                        {t(label)}
                      </span>
                    </li>
                  );
                })}
              </ul>
              <p className="mt-2 text-xs text-muted-foreground">
                {t("标记为未提供的能力将在后续里程碑中补齐。")}
              </p>
            </div>
          ) : null}
        </>
      ) : null}
    </div>
  );
}
