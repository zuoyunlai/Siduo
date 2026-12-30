import { useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { useT } from "../i18n";
import type { TranscriptItem } from "../acp/transcript";
import { collectAcceptanceEvidence } from "../acceptance";
import {
  ledgerTotals,
  type LedgerReview,
  type LedgerTask,
  type LedgerTaskStatus,
} from "../ledger";
import { useAppStore } from "../state/store";
import { useLedger } from "../useLedger";

const STATUS_LABEL: Record<LedgerTaskStatus, string> = {
  pending: "等待中",
  in_progress: "执行中",
  done: "已完成",
  blocked: "阻塞",
};

const STATUS_DOT: Record<LedgerTaskStatus, string> = {
  pending: "bg-muted-foreground/40",
  in_progress: "bg-info animate-pulse",
  done: "bg-success",
  blocked: "bg-destructive",
};

const REVIEW_LABEL: Record<LedgerReview, string> = {
  pending: "待审查",
  clean: "通过",
  issues: "有问题",
};

function TaskReview({
  workspace,
  task,
  items,
  hasRange,
}: {
  workspace: string;
  task: LedgerTask;
  items?: TranscriptItem[];
  hasRange: boolean;
}) {
  const t = useT();
  const [result, setResult] = useState<{
    path: string;
    truncated: boolean;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [sheetResult, setSheetResult] = useState<{
    path: string;
    truncated: boolean;
    unverified: number;
  } | null>(null);
  const [sheetError, setSheetError] = useState<string | null>(null);
  const [sheetBusy, setSheetBusy] = useState(false);

  const generate = () => {
    setBusy(true);
    setError(null);
    invoke<{ path: string; bytes: number; truncated: boolean }>(
      "write_review_package",
      {
        workspace,
        taskId: task.id,
        base: task.base,
        head: task.head,
      },
    )
      .then((value) =>
        setResult({ path: value.path, truncated: value.truncated }),
      )
      .catch((failure) => {
        const message =
          failure instanceof Error ? failure.message : String(failure);
        setError(t("生成审查包失败：{error}", { error: message }));
      })
      .finally(() => setBusy(false));
  };

  const generateSheet = () => {
    setSheetBusy(true);
    setSheetError(null);
    const state = useAppStore.getState();
    const evidence = collectAcceptanceEvidence({
      items: items ?? state.items,
      configOptions: state.configOptions,
      currentId: state.currentId,
      backendStatus: state.backendStatus,
      usageBySession: state.usageBySession,
    });
    invoke<{
      path: string;
      bytes: number;
      truncated: boolean;
      unverified: number;
      fingerprint: string;
    }>("write_acceptance_sheet", {
      workspace,
      taskId: task.id,
      evidence,
    })
      .then((value) =>
        setSheetResult({
          path: value.path,
          truncated: value.truncated,
          unverified: value.unverified,
        }),
      )
      .catch((failure) => {
        const message =
          failure instanceof Error ? failure.message : String(failure);
        setSheetError(t("生成验收单失败：{error}", { error: message }));
      })
      .finally(() => setSheetBusy(false));
  };

  return (
    <span className="mt-1 block">
      {!hasRange ? (
        <span className="block text-[11px] text-muted-foreground">
          {t("缺少 base/head，无法生成审查包或验收单")}
        </span>
      ) : null}
      <span className="flex flex-wrap items-center gap-x-3">
        <button
          type="button"
          onClick={generate}
          disabled={busy || !hasRange}
          className="text-[11px] text-muted-foreground hover:underline disabled:opacity-50"
        >
          {t("生成审查包")}
        </button>
        <button
          type="button"
          onClick={generateSheet}
          disabled={sheetBusy || !hasRange}
          className="text-[11px] text-muted-foreground hover:underline disabled:opacity-50"
        >
          {t("生成验收单")}
        </button>
      </span>
      {error ? (
        <span role="alert" className="block text-[11px] text-destructive">
          {error}
        </span>
      ) : null}
      {result ? (
        <span className="block text-[11px] text-muted-foreground">
          {t("审查包已生成")} ·{" "}
          <span className="font-mono">{result.path}</span>
          {result.truncated ? (
            <> · {t("审查包已截断（超过 256 KiB）")}</>
          ) : null}
        </span>
      ) : null}
      {sheetError ? (
        <span role="alert" className="block text-[11px] text-destructive">
          {sheetError}
        </span>
      ) : null}
      {sheetResult ? (
        <span className="block text-[11px] text-muted-foreground">
          {t("验收单已生成")} ·{" "}
          <span className="font-mono">{sheetResult.path}</span> ·{" "}
          {t("含 {count} 项未验证", { count: sheetResult.unverified })}
          {sheetResult.truncated ? (
            <> · {t("证据有截断")}</>
          ) : null}
        </span>
      ) : null}
    </span>
  );
}

export interface TaskLedgerProps {
  workspace: string | null;
  revision?: number;
  items?: TranscriptItem[];
  /** Chat content width; the panel matches it instead of spanning full width. */
  contentWidth?: number | null;
}

function TaskBrief({ workspace, path }: { workspace: string; path: string }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const toggle = () => {
    if (open) {
      setOpen(false);
      return;
    }
    setOpen(true);
    if (text !== null) return;
    setError(null);
    invoke<string>("read_workspace_file", { workspace, relative: path })
      .then(setText)
      .catch(() => setError(t("读取简报失败")));
  };

  return (
    <span className="mt-1 block">
      <button
        type="button"
        onClick={toggle}
        className="text-[11px] text-muted-foreground hover:underline"
      >
        {open ? t("收起简报") : t("查看简报")}
      </button>
      {open && error ? (
        <span role="alert" className="block text-[11px] text-destructive">
          {error}
        </span>
      ) : null}
      {open && text !== null ? (
        <pre className="mt-1 max-h-40 overflow-auto rounded bg-muted/50 p-1.5 font-mono text-[11px] whitespace-pre-wrap">
          {text}
        </pre>
      ) : null}
    </span>
  );
}

export function TaskLedger({
  workspace,
  revision = 0,
  items,
  contentWidth = null,
}: TaskLedgerProps) {
  const t = useT();
  const { ledger, error, loaded } = useLedger(workspace, revision);
  const autoOpen = ledger
    ? (() => {
        const totals = ledgerTotals(ledger.tasks);
        return totals.inProgress > 0 || totals.blocked > 0;
      })()
    : false;
  const [open, setOpen] = useState(autoOpen);
  const previousAutoOpen = useRef(autoOpen);
  useEffect(() => {
    if (autoOpen && !previousAutoOpen.current) setOpen(true);
    previousAutoOpen.current = autoOpen;
  }, [autoOpen]);

  if (error && !ledger) {
    return (
      <p role="alert" className="mx-auto w-full text-xs text-destructive">
        {error}
      </p>
    );
  }
  if (!ledger || ledger.tasks.length === 0) {
    if (!isTauri() || !workspace || !loaded || error) return null;
    return (
      <div
        style={contentWidth ? { maxWidth: `${contentWidth}px` } : undefined}
        className="mx-auto mb-2 w-full rounded-xl border border-dashed border-border/70 bg-card px-3 py-2 text-xs text-muted-foreground"
      >
        <p className="font-medium text-foreground">
          {t("任务账本")} · {t("还没有任务账本")}
        </p>
        <p className="mt-1">
          {t(
            "加载 sdd 技能后，Agent 会在 .siduo/sdd/ledger.json 维护任务；审查包与验收单的入口在账本任务上。",
          )}
        </p>
      </div>
    );
  }

  const totals = ledgerTotals(ledger.tasks);

  return (
    <details
      style={contentWidth ? { maxWidth: `${contentWidth}px` } : undefined}
      className="mx-auto mb-2 w-full rounded-xl border border-border/70 bg-card text-xs"
      open={open}
      onToggle={(event) => {
        if (event.currentTarget.open !== open) {
          setOpen(event.currentTarget.open);
        }
      }}
    >
      <summary className="cursor-pointer px-3 py-2 font-medium">
        {t("任务账本")}
        {ledger.plan ? ` · ${ledger.plan}` : ""} ·{" "}
        {t("{done}/{total} 完成", {
          done: totals.done,
          total: totals.total,
        })}
        {totals.blocked > 0 ? (
          <span className="ml-2 text-destructive">
            {t("{count} 个阻塞", { count: totals.blocked })}
          </span>
        ) : null}
      </summary>
      <ul
        aria-label={t("任务账本")}
        className="space-y-2 border-t border-border px-3 py-2"
      >
        {ledger.tasks.map((task) => (
          <li key={task.id} className="flex items-start gap-2">
            <span
              className={`mt-1 h-1.5 w-1.5 shrink-0 rounded-full ${
                STATUS_DOT[task.status]
              }`}
            />
            <span className="min-w-0 flex-1">
              <span className="flex flex-wrap items-center gap-2">
                <span className="font-medium">{task.title}</span>
                <span className="text-muted-foreground">
                  {t(STATUS_LABEL[task.status])}
                </span>
              </span>
              {task.base || task.head ? (
                <span className="block text-muted-foreground">
                  {task.base ?? "?"}..{task.head ?? "?"}
                </span>
              ) : null}
              {task.review ? (
                <span className="block text-muted-foreground">
                  {t("审查")}：{t(REVIEW_LABEL[task.review])}
                </span>
              ) : null}
              {task.notes ? (
                <span className="block text-muted-foreground">{task.notes}</span>
              ) : null}
              {task.brief && workspace ? (
                <TaskBrief workspace={workspace} path={task.brief} />
              ) : null}
              {workspace ? (
                <TaskReview
                  workspace={workspace}
                  task={task}
                  items={items}
                  hasRange={Boolean(task.base && task.head)}
                />
              ) : null}
            </span>
          </li>
        ))}
      </ul>
    </details>
  );
}
