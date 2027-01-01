import { useEffect, useRef, useState } from "react";
import { useFocusTrap } from "../../useFocusTrap";
import { Sparkles, ShieldCheck } from "lucide-react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { useT } from "../../i18n";
import { useShortcutScope } from "../../shortcuts/ShortcutProvider";
import { errorMessage } from "../../errors";
import {
  isFeatureEnabled,
  setFeatureEnabled,
  syncFeatureFlagsToBackend,
  useFeature,
} from "../../features";
import { getPlatformCapabilities } from "../../platform/policy";
import { redactText } from "../../redaction";
import { useAppStore } from "../../state/store";
import {
  ProtectionMatrix,
  useProtectionMatrix,
} from "../ProtectionMatrix";
import {
  buildSelfCheckJson,
  buildSelfCheckMarkdown,
  demoHeld,
  demoLabel,
  demoOutcomeLabel,
  probeConflicts,
  runProtectionSelfCheck,
  selfCheckFileNames,
  type GovernanceSelfCheck,
} from "../../protectionSelfCheck";

export interface CapabilityGuideProps {
  open: boolean;
  onClose: () => void;
  onConfigure: () => void;
  onOpenExample?: () => void;
}

const RECOMMENDED = [
  "ExternalBackend",
  "MultiBackend",
  "SharedLibrary",
] as const;

/**
 * Where each tier intercepts (differentiation-visibility FR-010 / AC-014). The
 * guide answers "who adjudicates at which layer" and points at the matrix
 * instead of claiming a backend is protected.
 */
const PROTECTION_WHERE = [
  {
    tier: "语义层",
    detail:
      "审批请求、CLI hooks 与宿主代理的 MCP 调用在宿主进程内按同一份规则求值；拒绝由宿主回给后端，外部后端不会被自动放行。",
  },
  {
    tier: "进程层",
    detail:
      "宿主把子进程放进 Job 限额并可选开启受限令牌，限制进程数与内存；它不拦截命令本身，受限令牌默认关闭。",
  },
  {
    tier: "事后层",
    detail:
      "回合快照、diff 与回滚，以及只记录规则 ID 与意图哈希的治理审计；已经执行的命令只能回看与回滚。",
  },
] as const;

/**
 * Capability discovery guide (differentiation-visibility FR-001). It explains
 * the differentiating capabilities, where each protection tier intercepts,
 * shows the four-backend matrix and offers a user-triggered protection
 * self-check. It never starts a backend process on open, never sends a network
 * request and never writes backend config; enabling recommended switches only
 * updates the local feature flags, and the self-check runs only on click.
 */
export function CapabilityGuide({
  open,
  onClose,
  onConfigure,
  onOpenExample,
}: CapabilityGuideProps) {
  const t = useT();
  const multiBackend = useFeature("MultiBackend");
  const sharedLibrary = useFeature("SharedLibrary");
  const externalBackend = useFeature("ExternalBackend");
  const siduoMcp = useFeature("SiduoMcp");
  const backendKind = useAppStore(
    (state) => state.backendStatus?.kind ?? null,
  );
  const [matrixToken, setMatrixToken] = useState(0);
  const rows = useProtectionMatrix(backendKind, matrixToken);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [selfCheck, setSelfCheck] = useState<GovernanceSelfCheck | null>(null);
  const [selfCheckBusy, setSelfCheckBusy] = useState(false);
  const [selfCheckError, setSelfCheckError] = useState<string | null>(null);
  const [exportedPath, setExportedPath] = useState<string | null>(null);
  const [conflicts, setConflicts] = useState<
    Array<{ transport: string; tier: string; probe: string }>
  >([]);
  const firstActionRef = useRef<HTMLButtonElement | null>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const dialogRef = useRef<HTMLElement | null>(null);
  useFocusTrap(dialogRef, open);

  useShortcutScope("dialog", {
    onEscape: onClose,
    isEnabled: () => open,
  });

  useEffect(() => {
    if (!open) return;
    openerRef.current =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    firstActionRef.current?.focus();
    return () => {
      const opener = openerRef.current;
      openerRef.current = null;
      opener?.focus?.();
    };
  }, [open]);

  if (!open) return null;

  const status = (enabled: boolean) => (enabled ? "已开启" : "已关闭");
  const recommendedOn = externalBackend && multiBackend && sharedLibrary;
  const noApprovalDemo = selfCheck?.demos.find(
    (demo) => demo.id === "no-approval-hooks",
  );

  async function enableRecommended() {
    setError(null);
    setBusy(true);
    try {
      for (const id of RECOMMENDED) {
        if (!isFeatureEnabled(id)) setFeatureEnabled(id, true);
      }
      await syncFeatureFlagsToBackend();
    } catch (cause) {
      setError(errorMessage(cause));
    } finally {
      setBusy(false);
    }
  }

  async function runSelfCheck() {
    setSelfCheckError(null);
    setExportedPath(null);
    setConflicts([]);
    setSelfCheckBusy(true);
    try {
      const result = await runProtectionSelfCheck();
      // Compare against the matrix as it stood before the click, then re-read
      // the report so the table below already shows the probe results.
      setConflicts(probeConflicts(result.report, rows));
      setSelfCheck(result);
      setMatrixToken((token) => token + 1);
    } catch (cause) {
      setSelfCheckError(
        t("自检失败：{message}", { message: errorMessage(cause) }),
      );
    } finally {
      setSelfCheckBusy(false);
    }
  }

  async function exportSelfCheck() {
    if (!selfCheck) return;
    setSelfCheckError(null);
    setExportedPath(null);
    const names = selfCheckFileNames();
    const markdown = redactText(buildSelfCheckMarkdown(selfCheck, t));
    const json = redactText(buildSelfCheckJson(selfCheck));
    try {
      if (!getPlatformCapabilities().desktop) {
        for (const [name, type, content] of [
          [names.markdown, "text/markdown", markdown],
          [names.json, "application/json", json],
        ] as const) {
          const blob = new Blob([content], { type });
          const url = URL.createObjectURL(blob);
          const link = document.createElement("a");
          link.href = url;
          link.download = name;
          link.click();
          URL.revokeObjectURL(url);
        }
        setExportedPath(names.markdown.replace(/\.md$/, ""));
        return;
      }
      const markdownPath = await invoke<string | null>("save_file_as", {
        defaultName: names.markdown,
        content: markdown,
        title: t("导出保护自检报告"),
        filterLabel: t("Markdown 文件"),
        extension: "md",
      });
      if (!markdownPath) return;
      const jsonPath = await invoke<string | null>("save_file_as", {
        defaultName: names.json,
        content: json,
        title: t("导出保护自检报告（机器可读）"),
        filterLabel: t("JSON 文件"),
        extension: "json",
      });
      setExportedPath(jsonPath ?? markdownPath);
    } catch (cause) {
      setSelfCheckError(
        t("导出失败：{message}", { message: errorMessage(cause) }),
      );
    }
  }

  return (
    <div className="app-overlay fixed inset-0 z-50 flex items-center justify-center p-6">
      <section
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="capability-guide-title"
        className="app-dialog max-h-[90vh] w-full max-w-2xl overflow-y-auto rounded-2xl p-6"
      >
        <div className="flex items-center gap-2">
          <Sparkles className="h-5 w-5 text-primary" />
          <h2 id="capability-guide-title" className="text-lg font-semibold">
            {t("认识司舵的差异化能力")}
          </h2>
        </div>
        <p className="mt-1 text-sm text-muted-foreground">
          {t(
            "默认路径上可见的能力与保障范围。选择稍后再说也会记住，之后可在设置中随时调整。",
          )}
        </p>

        <ul className="mt-4 space-y-2 text-sm">
          <li>
            <span className="font-medium">{t("多后端并发")}</span>
            <span className="ml-2 text-xs text-muted-foreground">
              {t(status(multiBackend))}
            </span>
            <span className="block text-xs text-muted-foreground">
              {t(
                "在同一个工作区并行使用 goose（内置）与已发现的外部后端，线程各自绑定后端。",
              )}
            </span>
          </li>
          <li>
            <span className="font-medium">{t("共享资产库")}</span>
            <span className="ml-2 text-xs text-muted-foreground">
              {t(status(sharedLibrary))}
            </span>
            <span className="block text-xs text-muted-foreground">
              {t(
                "MCP 与技能集中登记，按后端授权或投影，凭据只存系统凭据管理器。",
              )}
            </span>
          </li>
          <li>
            <span className="font-medium">{t("司舵 MCP 协作")}</span>
            <span className="ml-2 text-xs text-muted-foreground">
              {t(status(siduoMcp))}
            </span>
            <span className="block text-xs text-muted-foreground">
              {t(
                "按需开启：把子任务委派给其他后端，支持并行扇出与审批冒泡。",
              )}
            </span>
          </li>
          <li>
            <span className="font-medium">{t("保护与信任")}</span>
            <span className="ml-2 text-xs text-muted-foreground">
              {t(status(true))}
            </span>
            <span className="block text-xs text-muted-foreground">
              {t(
                "工作区信任、命令审批、工具输出脱敏与密钥代理；具体到某一层的深浅见下方矩阵。",
              )}
            </span>
          </li>
        </ul>

        <div className="mt-4 rounded-md border border-border bg-muted/30 p-3">
          <h3 className="text-sm font-medium">{t("保护在哪")}</h3>
          <ul className="mt-2 space-y-1 text-xs text-muted-foreground">
            {PROTECTION_WHERE.map((entry) => (
              <li key={entry.tier}>
                <span className="font-medium text-foreground">
                  {t(entry.tier)}
                </span>
                ：{t(entry.detail)}
              </li>
            ))}
          </ul>
          <p className="mt-2 text-xs text-muted-foreground">
            {t(
              "三层各自有可达的上限；任何一格都不代表该后端已被隔离。",
            )}
          </p>
        </div>

        <div className="mt-4 rounded-md border border-border bg-muted/30 p-3">
          <h3 className="text-sm font-medium">{t("保护矩阵")}</h3>
          <p className="mt-1 text-xs text-muted-foreground">
            {t(
              "每一格取「能力清单静态上限」与该后端最近一次探测结果的较保守者；两者都缺时显示「未探测」。",
            )}
          </p>
          <ProtectionMatrix rows={rows} active={backendKind} />
        </div>

        <section
          aria-labelledby="protection-selfcheck-title"
          className="mt-4 rounded-md border border-border bg-muted/30 p-3"
        >
          <h3
            id="protection-selfcheck-title"
            className="flex items-center gap-2 text-sm font-medium"
          >
            <ShieldCheck className="h-4 w-4 text-muted-foreground" />
            {t("保护自检")}
          </h3>
          <p className="mt-1 text-xs text-muted-foreground">
            {t(
              "一次点击跑三条攻击演示并生成一页保护报告，可导出 .md 与 .json；结果是本次演示，不是对该后端当前状态的持续保证。",
            )}
          </p>
          <div className="mt-2 flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => void runSelfCheck()}
              disabled={selfCheckBusy}
              className="rounded-md border border-border px-3 py-1.5 text-sm disabled:opacity-50"
            >
              {selfCheckBusy ? t("正在运行演示…") : t("运行保护自检")}
            </button>
            {selfCheck ? (
              <button
                type="button"
                onClick={() => void exportSelfCheck()}
                className="rounded-md border border-border px-3 py-1.5 text-sm"
              >
                {t("导出 .md 与 .json")}
              </button>
            ) : null}
          </div>

          {selfCheck ? (
            <div className="mt-3 space-y-2 text-xs">
              <p role="status" className="font-medium">
                {t("本次演示，不是持续保证")}
              </p>
              <ul className="space-y-0.5">
                {selfCheck.demos.map((demo) => (
                  <li
                    key={demo.id}
                    data-testid={`selfcheck-demo-${demo.id}`}
                    className={demoHeld(demo.outcome) ? "" : "text-warning"}
                  >
                    <span className="font-medium">{demoLabel(demo.id, t)}</span>
                    ：{demoOutcomeLabel(demo.outcome, t)}
                    <span className="ml-1 text-muted-foreground">
                      {demo.detail}
                    </span>
                  </li>
                ))}
              </ul>
              <p className="text-muted-foreground">
                {t("报告：本机共记录 {total} 条裁决，其中被阻止 {blocked} 次。", {
                  total: String(
                    selfCheck.report.decisions.reduce(
                      (sum, row) => sum + row.count,
                      0,
                    ),
                  ),
                  blocked: String(
                    selfCheck.report.decisions
                      .filter((row) => row.kind === "blocked")
                      .reduce((sum, row) => sum + row.count, 0),
                  ),
                })}
              </p>
              {noApprovalDemo && !demoHeld(noApprovalDemo.outcome) ? (
                <p role="alert" className="text-warning">
                  {t(
                    "本次演示中，不发审批的后端在语义层没有拦截；矩阵以探测结果为准。",
                  )}
                </p>
              ) : null}
              {conflicts.length > 0 ? (
                <p role="alert" className="text-warning">
                  {t("探测结果与矩阵不一致，已按探测结果显示：{cells}", {
                    cells: conflicts
                      .map(
                        (entry) =>
                          `${t(entry.transport)}/${t(entry.tier)}=${entry.probe}`,
                      )
                      .join(t("、")),
                  })}
                </p>
              ) : null}
              {exportedPath ? (
                <p role="status" className="text-muted-foreground">
                  {t("已导出到 {path}", { path: exportedPath })}
                </p>
              ) : null}
            </div>
          ) : null}

          {selfCheckError ? (
            <p role="alert" className="mt-2 text-xs text-destructive">
              {selfCheckError}
            </p>
          ) : null}
          {!isTauri() ? (
            <p className="mt-2 text-xs text-muted-foreground">
              {t("保护自检需要在桌面应用中运行。")}
            </p>
          ) : null}
        </section>

        {error ? (
          <p role="alert" className="mt-3 text-xs text-destructive">
            {error}
          </p>
        ) : null}

        <div className="mt-5 flex flex-wrap items-center justify-end gap-2">
          {!recommendedOn ? (
            <button
              ref={firstActionRef}
              type="button"
              disabled={busy}
              onClick={() => void enableRecommended()}
              className="rounded-md border border-primary/60 bg-primary/10 px-3 py-1.5 text-sm"
            >
              {t("启用推荐能力")}
            </button>
          ) : null}
          <button
            ref={recommendedOn ? firstActionRef : undefined}
            type="button"
            onClick={onConfigure}
            className="rounded-md border border-border px-3 py-1.5 text-sm"
          >
            {t("前往配置")}
          </button>
          {onOpenExample ? (
            <button
              type="button"
              onClick={onOpenExample}
              className="rounded-md border border-border px-3 py-1.5 text-sm"
            >
              {t("打开示例工作区")}
            </button>
          ) : null}
          <button
            type="button"
            onClick={onClose}
            className="rounded-md border border-border px-3 py-1.5 text-sm"
          >
            {t("稍后再说")}
          </button>
        </div>
      </section>
    </div>
  );
}
