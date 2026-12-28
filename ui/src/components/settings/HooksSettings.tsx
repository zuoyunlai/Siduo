import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getPlatformCapabilities } from "../../platform/policy";
import { logError } from "../../log";
import { useAppStore } from "../../state/store";
import { useT } from "../../i18n";
import {
  HOOK_EVENTS,
  hookEventApplicable,
  hookEventCounts,
  hookEventFired,
  hookEventKnown,
} from "../../hookEvents";

interface HookInfo {
  source: string;
  event: string;
  matcher?: string;
  kind: string;
  detail: string;
  command?: string | null;
}

export function HooksSettings() {
  const t = useT();
  const workspace = useAppStore((state) => state.workspace);
  const [hooks, setHooks] = useState<HookInfo[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [event, setEvent] = useState("PreToolUse");
  const [matcher, setMatcher] = useState("");
  const [command, setCommand] = useState("");
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  const reloadHooks = () => {
    if (!getPlatformCapabilities().desktop || !workspace) {
      setLoaded(true);
      setError(null);
      return;
    }
    setError(null);
    void invoke<HookInfo[]>("list_hooks", { workspace })
      .then((entries) => {
        setHooks(Array.isArray(entries) ? entries : []);
      })
      .catch((loadError) => {
        logError("list-hooks", loadError);
        setHooks([]);
        setError(
          loadError instanceof Error ? loadError.message : String(loadError),
        );
      })
      .finally(() => {
        setLoaded(true);
      });
  };

  useEffect(() => {
    if (!getPlatformCapabilities().desktop || !workspace) {
      setLoaded(true);
      setError(null);
      return;
    }
    reloadHooks();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [workspace]);

  async function addHook() {
    if (!workspace) return;
    if (!command.trim()) {
      setError(t("Hook 命令不能为空"));
      return;
    }
    setSaving(true);
    setError(null);
    setMessage(null);
    try {
      await invoke("native_hook_add", {
        workspace,
        event,
        matcher: matcher.trim() ? matcher.trim() : null,
        command: command.trim(),
      });
      setMessage(t("已添加 Hook"));
      setCommand("");
      reloadHooks();
    } catch (addError) {
      setError(addError instanceof Error ? addError.message : String(addError));
    } finally {
      setSaving(false);
    }
  }

  async function removeHook(hook: HookInfo) {
    if (!workspace || !hook.command) return;
    setError(null);
    setMessage(null);
    try {
      await invoke("native_hook_delete", {
        workspace,
        event: hook.event,
        matcher: hook.matcher?.trim() ? hook.matcher.trim() : null,
        command: hook.command,
      });
      setMessage(t("已删除 Hook"));
      reloadHooks();
    } catch (deleteError) {
      setError(
        deleteError instanceof Error ? deleteError.message : String(deleteError),
      );
    }
  }

  if (!getPlatformCapabilities().desktop) {
    return (
      <p className="text-sm text-muted-foreground">
        {t("Hooks 列表仅桌面端可用；配置文件位于项目的 .claude 目录。")}
      </p>
    );
  }

  return (
    <div className="space-y-4 text-sm">
      <p className="text-xs text-muted-foreground">
        {t("Hooks 来自项目的")}
        <code className="mx-1 rounded bg-muted px-1">.claude/settings.json</code>
        {t("与用户目录的 Claude 设置，以及已启用 Claude 插件的")}
        <code className="mx-1 rounded bg-muted px-1">hooks/hooks.json</code>
        {t("。项目设置修改后重新打开会话生效；插件启用/停用或插件 hooks 内容变更会自动失效缓存（无需重启）；用户")}
        <code className="mx-1 rounded bg-muted px-1">settings.json</code>
        {t("中非插件 hooks 的修改仍需重启应用。")}
      </p>
      <p className="text-[11px] text-muted-foreground">
        {t("Claude Code 定义了 {total} 个事件，司舵当前触发 {fired} 个；标记“未触发”的事件写在配置里会被忽略，标记“不适用”的事件在当前架构没有对应生命周期。", {
          total: hookEventCounts().total,
          fired: hookEventCounts().fired,
        })}
      </p>

      {error ? (
        <p role="alert" className="text-xs text-destructive">
          {t("Hooks 加载失败：{error}", { error })}
        </p>
      ) : null}
      {message ? (
        <p className="text-xs text-muted-foreground">{message}</p>
      ) : null}

      {getPlatformCapabilities().desktop && workspace ? (
        <div className="space-y-2 rounded-md border border-border bg-background/60 p-3">
          <p className="text-xs font-medium">{t("添加项目 Hook")}</p>
          <div className="flex flex-wrap gap-2">
            <select
              aria-label={t("Hook 事件")}
              value={event}
              onChange={(changeEvent) => setEvent(changeEvent.target.value)}
              className="rounded-md border border-input bg-background px-2 py-1.5 text-xs"
            >
              {HOOK_EVENTS.map((info) => (
                <option key={info.name} value={info.name}>
                  {info.name}
                </option>
              ))}
            </select>
            <input
              value={matcher}
              onChange={(changeEvent) => setMatcher(changeEvent.target.value)}
              placeholder={t("Matcher（可选）")}
              aria-label={t("Matcher（可选）")}
              className="w-40 rounded-md border border-input bg-background px-2 py-1.5 text-xs"
            />
            <input
              value={command}
              onChange={(changeEvent) => setCommand(changeEvent.target.value)}
              placeholder={t("Hook 命令")}
              aria-label={t("Hook 命令")}
              className="min-w-0 flex-1 rounded-md border border-input bg-background px-2 py-1.5 text-xs"
            />
            <button
              type="button"
              disabled={saving}
              onClick={() => void addHook()}
              className="rounded-md bg-primary px-3 py-1.5 text-xs text-primary-foreground disabled:opacity-50"
            >
              {saving ? t("保存中…") : t("添加")}
            </button>
          </div>
        </div>
      ) : null}

      {!loaded ? (
        <p className="text-xs text-muted-foreground">{t("加载中…")}</p>
      ) : hooks.length === 0 ? (
        <p className="text-xs text-muted-foreground">
          {t("当前工作区没有检测到 Claude hooks。")}
        </p>
      ) : (
        <div className="space-y-2">
          {hooks.map((hook, index) => (
            <div
              key={`${hook.source}-${hook.event}-${index}`}
              className="rounded-md border border-border bg-background/60 p-3"
            >
              <div className="flex flex-wrap items-center gap-2">
                <span className="rounded bg-muted px-1.5 py-0.5 text-xs text-muted-foreground">
                  {hook.source}
                </span>
                <span className="font-medium">{hook.event}</span>
                {!hookEventKnown(hook.event) ? (
                  <span
                    className="rounded border border-warning/40 px-1.5 py-0.5 text-xs text-warning"
                    title={t("不是 Claude Code 已知事件名")}
                  >
                    {t("未知事件")}
                  </span>
                ) : !hookEventFired(hook.event) ? (
                  hookEventApplicable(hook.event) ? (
                    <span
                      className="rounded border border-warning/40 px-1.5 py-0.5 text-xs text-warning"
                      title={t("该事件由 Claude Code 定义，但司舵的后端不会触发")}
                    >
                      {t("未触发")}
                    </span>
                  ) : (
                    <span
                      className="rounded border border-border px-1.5 py-0.5 text-xs text-muted-foreground"
                      title={t("当前架构没有对应生命周期")}
                    >
                      {t("不适用")}
                    </span>
                  )
                ) : null}
                <span className="rounded border border-border px-1.5 py-0.5 text-xs">
                  {hook.kind}
                </span>
                {hook.matcher ? (
                  <span className="text-xs text-muted-foreground">
                    matcher: {hook.matcher}
                  </span>
                ) : null}
                {hook.source === "项目" && hook.kind === "command" && hook.command ? (
                  <button
                    type="button"
                    aria-label={t("删除 Hook {command}", { command: hook.detail })}
                    onClick={() => void removeHook(hook)}
                    className="rounded-md border border-border px-2 py-1 text-xs text-destructive"
                  >
                    {t("删除")}
                  </button>
                ) : null}
              </div>
              {hook.detail ? (
                <p className="mt-2 truncate font-mono text-xs text-muted-foreground">
                  {hook.detail}
                </p>
              ) : null}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
