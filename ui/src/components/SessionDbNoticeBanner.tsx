import { useEffect, useState } from "react";
import { isTauri, invoke } from "@tauri-apps/api/core";
import { AlertTriangle } from "lucide-react";
import { useT } from "../i18n";

export interface SessionDbNotice {
  kind: "repaired" | "quarantined";
  backup: string;
}

/**
 * Reports a sessions.db repair or quarantine performed at startup, which used
 * to be written only to the log while the user silently lost history.
 */
export function SessionDbNoticeBanner() {
  const t = useT();
  const [notice, setNotice] = useState<SessionDbNotice | null>(null);
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    invoke<SessionDbNotice | null>("session_db_notice")
      .then((value) => {
        if (!cancelled && value) setNotice(value);
      })
      .catch(() => {
        // Older hosts without the command simply show no notice.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  if (!notice || dismissed) return null;
  const message =
    notice.kind === "quarantined"
      ? t("会话数据库已损坏并被隔离，备份在 {backup}", {
          backup: notice.backup,
        })
      : t("会话数据库已修复，原文件备份在 {backup}", {
          backup: notice.backup,
        });

  return (
    <div
      role="alert"
      className="flex items-center gap-3 border-b border-warning/40 bg-warning/10 px-4 py-2 text-sm text-warning"
    >
      <AlertTriangle className="h-4 w-4 shrink-0" />
      <span className="flex-1">{message}</span>
      <button
        type="button"
        onClick={() => setDismissed(true)}
        className="shrink-0 rounded-md border border-warning/40 px-2 py-1"
      >
        {t("关闭")}
      </button>
    </div>
  );
}
