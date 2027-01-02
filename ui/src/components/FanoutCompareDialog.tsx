import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useT, translate } from "../i18n";
import { errorText } from "../errors";
import { useAppStore } from "../state/store";
import {
  finalAssistantText,
  loadFanoutRuns,
  truncateLaneAnswer,
  type FanoutLaneRecord,
  type FanoutRun,
} from "../fanoutRuns";
import { useFocusTrap } from "../useFocusTrap";
import { useShortcutScope } from "../shortcuts/ShortcutProvider";

interface LaneDiffStat {
  changedFiles: number;
  added: number;
  removed: number;
}

/** Why a lane has no change size: missing baseline, or the reason git gave. */
interface LaneDiffUnavailable {
  unavailable: string;
}

type LaneDiffState = "loading" | { stat: LaneDiffStat } | LaneDiffUnavailable;

export interface FanoutCompareDialogProps {
  open: boolean;
  runId: string | null;
  onClose: () => void;
}

function formatElapsed(ms: number): string {
  const seconds = Math.max(0, Math.round(ms / 1000));
  return translate("{count} 秒", { count: seconds });
}

/**
 * Side-by-side view of one parallel fan-out: every lane's final answer, its
 * usage and the size of the change it made (FR-002), plus the action that
 * hands all lane answers to one backend to synthesize a summary (FR-004).
 */
export function FanoutCompareDialog({
  open,
  runId,
  onClose,
}: FanoutCompareDialogProps) {
  const t = useT();
  const openerRef = useRef<HTMLElement | null>(null);
  const dialogRef = useRef<HTMLElement | null>(null);
  const [run, setRun] = useState<FanoutRun | null>(null);
  // Which lanes show their whole transcript. The header toggle switches every
  // lane at once (AC-002); each lane can also be expanded on its own (AC-003).
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [diffStats, setDiffStats] = useState<
    Record<string, LaneDiffState>
  >({});
  const [summaryTarget, setSummaryTarget] = useState("");
  const [summaryBusy, setSummaryBusy] = useState(false);
  const [backends, setBackends] = useState<
    Array<{ id: string; label: string }>
  >([]);
  const runFanoutSummary = useAppStore((state) => state.runFanoutSummary);
  const openFanoutLaneThread = useAppStore((state) => state.openFanoutLaneThread);

  useShortcutScope("dialog", {
    onEscape: onClose,
    isEnabled: () => open,
  });
  useFocusTrap(dialogRef, open);

  useEffect(() => {
    if (!open) return;
    openerRef.current =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const runs = loadFanoutRuns();
    setRun(runs.find((item) => item.id === runId) ?? runs[0] ?? null);
    setExpanded({});
    setDiffStats({});
    setSummaryBusy(false);
    void (async () => {
      try {
        const list = await invoke<{
          profiles?: Array<{ id?: string; displayName?: string; name?: string }>;
        }>("backend_list");
        const options = (list?.profiles ?? [])
          .filter((profile) => Boolean(profile.id))
          .map((profile) => ({
            id: profile.id as string,
            label: profile.displayName ?? profile.name ?? (profile.id as string),
          }));
        setBackends(options);
        setSummaryTarget((current) => current || options[0]?.id || "");
      } catch {
        setBackends([]);
      }
    })();
    return () => {
      const opener = openerRef.current;
      openerRef.current = null;
      opener?.focus?.();
    };
  }, [open, runId]);

  const laneViews = useMemo(() => {
    if (!run) return [];
    const read = useAppStore.getState().readFanoutLaneView;
    return run.lanes.map((lane) => {
      const snapshot = read(lane.threadId, lane.sessionId);
      return {
        lane,
        items: snapshot.items,
        status: snapshot.status,
        tokens: snapshot.tokens,
        finalAnswer: finalAssistantText(snapshot.items),
      };
    });
  }, [run, run?.lanes.length]);

  const allExpanded =
    laneViews.length > 0 &&
    laneViews.every(({ lane }) => expanded[lane.threadId] === true);

  const loadDiffStat = useCallback(
    async (lane: FanoutLaneRecord) => {
      if (!run) return;
      // AC-005: the range is `base..worktree`, where `base` is the commit the
      // lane branched from. Never fall back to the current `HEAD`: that would
      // drop the lane's own commits and drift when the main workspace moves.
      const missing = !lane.workspace
        ? translate("该路记录缺少工作树路径")
        : !lane.base
          ? translate("该路记录缺少基线提交")
          : null;
      if (missing) {
        setDiffStats((current) => ({
          ...current,
          [lane.threadId]: { unavailable: missing },
        }));
        return;
      }
      setDiffStats((current) => ({
        ...current,
        [lane.threadId]: "loading",
      }));
      try {
        const stat = await invoke<LaneDiffStat>(
          "workspace_git_worktree_diff_stat",
          {
            workspace: run.workspace,
            path: lane.workspace,
            base: lane.base,
          },
        );
        setDiffStats((current) => ({
          ...current,
          [lane.threadId]: { stat },
        }));
      } catch (error) {
        setDiffStats((current) => ({
          ...current,
          [lane.threadId]: { unavailable: errorText(error) },
        }));
      }
    },
    [run],
  );

  if (!open) return null;

  return (
    <div className="app-overlay fixed inset-0 z-50 flex items-center justify-center p-6">
      <section
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="fanout-compare-title"
        className="app-dialog flex max-h-[85vh] w-full max-w-5xl flex-col rounded-2xl p-6"
      >
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <h2 id="fanout-compare-title" className="text-lg font-semibold">
              {t("并行扇出对比")}
            </h2>
            {run ? (
              <p className="mt-1 truncate text-sm text-muted-foreground">
                {t("原始问题：")} {run.prompt}
              </p>
            ) : null}
          </div>
          <div className="flex shrink-0 gap-1">
            <button
              type="button"
              onClick={() =>
                setExpanded(
                  allExpanded
                    ? {}
                    : Object.fromEntries(
                        laneViews.map(({ lane }) => [lane.threadId, true]),
                      ),
                )
              }
              className="rounded-md border border-border px-3 py-1.5 text-sm"
            >
              {allExpanded ? t("只看最终回答") : t("看完整转录")}
            </button>
            <button
              type="button"
              onClick={onClose}
              className="rounded-md border border-border px-3 py-1.5 text-sm"
            >
              {t("关闭")}
            </button>
          </div>
        </div>

        {!run ? (
          <p className="mt-4 text-sm text-muted-foreground">
            {t("找不到这次并行扇出记录")}
          </p>
        ) : (
          <>
            <div className="mt-4 grid min-h-0 flex-1 gap-3 overflow-auto md:grid-cols-2 lg:grid-cols-3">
              {laneViews.map(({ lane, items, status, tokens, finalAnswer }) => {
                const diff = diffStats[lane.threadId];
                const running = status === "streaming";
                const isOpen = expanded[lane.threadId] === true;
                return (
                  <article
                    key={lane.threadId}
                    className="flex min-w-0 flex-col rounded-xl border border-border p-3"
                  >
                    <header className="flex items-center justify-between gap-2">
                      <span className="truncate text-sm font-medium">
                        {lane.backendName}
                      </span>
                      <span className="shrink-0 rounded-full border border-border px-2 py-0.5 text-[11px] text-muted-foreground">
                        {lane.isolation === "worktree"
                          ? t("独立 worktree")
                          : t("共享工作区")}
                      </span>
                    </header>
                    <p className="mt-1 text-[11px] text-muted-foreground">
                      {running
                        ? t("运行中")
                        : status
                          ? t("已结束")
                          : t("转录不可用")}
                      {" · "}
                      {tokens === null
                        ? t("token 未知")
                        : t("{count} tokens", { count: tokens })}
                      {" · "}
                      {formatElapsed(Date.now() - lane.startedAt)}
                    </p>
                    <div className="mt-2 min-h-24 flex-1 overflow-auto whitespace-pre-wrap text-sm">
                      {running
                        ? // AC-002: a lane that has not finished shows the
                          // "running" label and no content at all — a partial
                          // stream is not a confirmed answer.
                          null
                        : isOpen
                          ? items.length > 0
                            ? items
                                .map((item) =>
                                  item.kind === "assistant" ||
                                  item.kind === "thought" ||
                                  item.kind === "user"
                                    ? truncateLaneAnswer(item.text ?? "")
                                    : "",
                                )
                                .filter(Boolean)
                                .join("\n\n")
                            : t("转录不可用")
                          : // AC-008: one lane's final answer is capped at
                            // MAX_FANOUT_LANE_CHARS with a visible cut marker.
                            truncateLaneAnswer(finalAnswer) || t("（该路尚无输出）")}
                    </div>
                    <footer className="mt-2 flex flex-wrap items-center gap-2 text-[11px]">
                      <button
                        type="button"
                        aria-expanded={isOpen}
                        onClick={() =>
                          setExpanded((current) => ({
                            ...current,
                            [lane.threadId]: !isOpen,
                          }))
                        }
                        className="rounded-md border border-border px-2 py-1"
                      >
                        {isOpen ? t("收起完整转录") : t("展开完整转录")}
                      </button>
                      <button
                        type="button"
                        onClick={() => void openFanoutLaneThread(lane)}
                        className="rounded-md border border-border px-2 py-1"
                      >
                        {t("打开线程")}
                      </button>
                      {lane.isolation === "worktree" ? (
                        diff === "loading" ? (
                          <span className="text-muted-foreground">
                            {t("改动统计读取中…")}
                          </span>
                        ) : diff && typeof diff !== "string" && "stat" in diff ? (
                          <span className="text-muted-foreground">
                            {t("{files} 个文件 +{added} -{removed}", {
                              files: diff.stat.changedFiles,
                              added: diff.stat.added,
                              removed: diff.stat.removed,
                            })}
                          </span>
                        ) : diff && typeof diff !== "string" ? (
                          <span className="text-muted-foreground">
                            {t("改动统计不可用：{reason}", {
                              reason: diff.unavailable,
                            })}
                          </span>
                        ) : !lane.base ? (
                          // AC-005: a record without a baseline cannot claim a
                          // change size, and the current `HEAD` is not a stand-in.
                          <span className="text-muted-foreground">
                            {t("改动统计不可用：{reason}", {
                              reason: t("该路记录缺少基线提交"),
                            })}
                          </span>
                        ) : (
                          <button
                            type="button"
                            onClick={() => void loadDiffStat(lane)}
                            className="rounded-md border border-border px-2 py-1"
                          >
                            {t("查看改动规模")}
                          </button>
                        )
                      ) : (
                        <span className="text-muted-foreground">
                          {t("共享工作区，无独立改动")}
                        </span>
                      )}
                    </footer>
                  </article>
                );
              })}
            </div>

            <footer className="mt-4 flex flex-wrap items-center gap-2 border-t border-border pt-3 text-sm">
              <label htmlFor="fanout-summary-target" className="text-muted-foreground">
                {t("交给后端汇总")}
              </label>
              <select
                id="fanout-summary-target"
                value={summaryTarget}
                onChange={(event) => setSummaryTarget(event.target.value)}
                className="max-w-48 rounded-md border border-input bg-background px-2 py-1 text-sm"
              >
                {backends.length === 0 ? (
                  <option value="">{t("没有可用后端")}</option>
                ) : (
                  backends.map((backend) => (
                    <option key={backend.id} value={backend.id}>
                      {backend.label}
                    </option>
                  ))
                )}
              </select>
              <button
                type="button"
                disabled={!summaryTarget || summaryBusy}
                onClick={() => {
                  if (!summaryTarget) return;
                  setSummaryBusy(true);
                  void runFanoutSummary(run.id, summaryTarget).finally(() =>
                    setSummaryBusy(false),
                  );
                }}
                className="rounded-md bg-primary px-3 py-1.5 text-primary-foreground disabled:opacity-50"
              >
                {summaryBusy ? t("发送中…") : t("让它汇总各路回答")}
              </button>
              <span className="text-xs text-muted-foreground">
                {t("汇总会新建一条线程，各路原线程不会被改动。")}
              </span>
            </footer>
          </>
        )}
      </section>
    </div>
  );
}
