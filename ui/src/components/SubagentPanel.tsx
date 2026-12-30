import { memo, useEffect, useRef, useState } from "react";
import type { TranscriptItem } from "../acp/transcript";
import { useFeature } from "../features";
import { useT } from "../i18n";
import type { LedgerReview, LedgerTaskStatus } from "../ledger";
import { subagentRuns, subagentTotals } from "../subagents";
import { useLedger } from "../useLedger";
import { SubagentTaskRow } from "./SubagentTaskRow";

const LEDGER_STATUS_LABEL: Record<LedgerTaskStatus, string> = {
  pending: "等待中",
  in_progress: "执行中",
  done: "已完成",
  blocked: "阻塞",
};

const LEDGER_STATUS_DOT: Record<LedgerTaskStatus, string> = {
  pending: "bg-muted-foreground/40",
  in_progress: "bg-info animate-pulse",
  done: "bg-success",
  blocked: "bg-destructive",
};

const LEDGER_REVIEW_LABEL: Record<LedgerReview, string> = {
  pending: "待审查",
  clean: "通过",
  issues: "有问题",
};

export interface SubagentPanelProps {
  items: TranscriptItem[];
  onReveal?: (itemId: string) => void;
  workspace?: string | null;
  revision?: number;
  /** Chat content width; the panel matches it instead of spanning full width. */
  contentWidth?: number | null;
}

function sameSubagentInputs(
  previous: TranscriptItem[],
  next: TranscriptItem[],
): boolean {
  if (previous === next) return true;
  if (previous.length !== next.length) return false;
  for (let index = 0; index < next.length; index += 1) {
    const before = previous[index];
    const after = next[index];
    if (before === after) continue;
    // Streaming text updates replace items even though only tool items with
    // subagent progress can change anything this panel displays.
    const hadSubagent = before.kind === "tool" && Boolean(before.subagent);
    const hasSubagent = after.kind === "tool" && Boolean(after.subagent);
    if (hadSubagent !== hasSubagent) return false;
    if (hasSubagent && before !== after) return false;
  }
  return true;
}

export const SubagentPanel = memo(
  function SubagentPanel({
  items,
  onReveal,
  workspace = null,
  revision = 0,
  contentWidth = null,
}: SubagentPanelProps) {
  const t = useT();
  const enabled = useFeature("SubagentTasks");
  const runs = subagentRuns(items);
  const totals = subagentTotals(runs);
  const { ledger } = useLedger(workspace, revision, enabled);
  const ledgerTasks = ledger?.tasks ?? [];
  const autoOpen = totals.running > 0;
  const [open, setOpen] = useState(autoOpen);
  const previousAutoOpen = useRef(autoOpen);
  useEffect(() => {
    if (autoOpen && !previousAutoOpen.current) setOpen(true);
    previousAutoOpen.current = autoOpen;
  }, [autoOpen]);
  if (!enabled || (runs.length === 0 && ledgerTasks.length === 0)) return null;

  const done = totals.completed + totals.failed;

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
        {runs.length > 0 ? t("子代理运行") : t("SDD 任务")}
        {runs.length > 0
          ? ` · ${t("{done}/{total} 完成", {
              done,
              total: totals.total,
            })}`
          : ""}
        {totals.failed > 0 ? (
          <span className="ml-2 text-destructive">
            {t("{count} 个失败", { count: totals.failed })}
          </span>
        ) : null}
      </summary>
      {runs.length > 0 ? (
      <ul className="space-y-2 border-t border-border px-3 py-2">
        {runs.map((run) => (
          <li key={run.itemId}>
            <button
              type="button"
              onClick={() => onReveal?.(run.itemId)}
              className="max-w-full truncate text-left font-medium hover:underline"
            >
              {run.title}
            </button>
            <ul
              aria-label={t("子代理任务")}
              className="mt-1 space-y-1 border-l border-border pl-2"
            >
              {run.progress.tasks.map((task) => (
                <SubagentTaskRow key={task.id || task.name} task={task} />
              ))}
            </ul>
          </li>
        ))}
      </ul>
      ) : null}
      {ledgerTasks.length > 0 ? (
        <div className="border-t border-border px-3 py-2">
          {runs.length > 0 ? (
            <p className="font-medium">{t("SDD 任务")}</p>
          ) : null}
          <ul aria-label={t("SDD 任务")} className="mt-1 space-y-1">
            {ledgerTasks.map((task) => (
              <li key={task.id} className="flex items-start gap-2">
                <span
                  className={`mt-1 h-1.5 w-1.5 shrink-0 rounded-full ${
                    LEDGER_STATUS_DOT[task.status]
                  }`}
                />
                <span className="min-w-0 flex-1">
                  <span className="truncate">{task.title}</span>
                  <span className="block text-[11px] text-muted-foreground">
                    {t(LEDGER_STATUS_LABEL[task.status])}
                    {task.review
                      ? ` · ${t("审查")}：${t(LEDGER_REVIEW_LABEL[task.review])}`
                      : ""}
                  </span>
                </span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </details>
  );
  },
  (previous, next) =>
    previous.onReveal === next.onReveal &&
    previous.workspace === next.workspace &&
    previous.revision === next.revision &&
    previous.contentWidth === next.contentWidth &&
    sameSubagentInputs(previous.items, next.items),
);
