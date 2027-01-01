import { useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { errorText as errorMessage } from "../../errors";
import { Activity, Copy, Download } from "lucide-react";
import { useCapability } from "../../backendCapabilities";
import { useT } from "../../i18n";
import { redactText } from "../../redaction";
import { allFeatureFlags } from "../../features";
import { getLocalMetrics } from "../../metrics";
import { buildDiagnosticsExport } from "../../diagnosticsExport";
import {
  buildGovernanceMarkdown,
  type GovernanceProcessState,
  type GovernanceReport,
} from "../../governanceReport";
import { CONTRACT_VERSION, contractSnapshot, readDeepContract } from "../../backendContract";
import { getPlatformCapabilities } from "../../platform/policy";
import { useAppStore } from "../../state/store";
import { listBackends } from "../../backendAdmin";
import { backendLabel } from "../../backendProfiles";
import { UnsupportedNotice } from "../UnsupportedNotice";
import { ProtectionMatrix, useProtectionMatrix } from "../ProtectionMatrix";
import { AuditUsagePanel, type AuditUsageBackend } from "./AuditUsagePanel";

function record(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}

function text(value: unknown): string {
  return typeof value === "string" ? value : "";
}

function stringList(value: unknown): string[] {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === "string")
    : [];
}

export function DiagnosticsSettings() {
  const t = useT();
  const currentId = useAppStore((state) => state.currentId);
  const getDiagnostics = useAppStore((state) => state.getDiagnostics);
  const disabled = useCapability("diagnostics") === "off";
  const backendKind = useAppStore((state) => state.backendStatus?.kind ?? null);
  const matrixRows = useProtectionMatrix(backendKind);
  const contractCapabilities = useAppStore(
    (state) => state.backendInfo?.agentCapabilities ?? null,
  );
  const declaredContract = readDeepContract(contractCapabilities);
  const contractLabel = `${CONTRACT_VERSION}${
    declaredContract
      ? ` · ${t("后端声明 {version}", { version: declaredContract.version })}`
      : ""
  }`;
  const [report, setReport] = useState<unknown>(null);
  const [level, setLevel] = useState<"summary" | "full">("summary");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [exportedPath, setExportedPath] = useState<string | null>(null);
  const [backends, setBackends] = useState<AuditUsageBackend[]>([]);
  const [governance, setGovernance] = useState<GovernanceReport | null>(null);
  const [governanceBusy, setGovernanceBusy] = useState(false);
  const [process, setProcess] = useState<GovernanceProcessState | null>(null);
  const [processBusy, setProcessBusy] = useState(false);
  const tRef = useRef(t);
  tRef.current = t;

  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    void invoke<GovernanceProcessState>("governance_process_state")
      .then((state) => {
        if (!cancelled) setProcess(state);
      })
      .catch(() => {
        // Keep the block empty when the process layer cannot be read.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    void listBackends()
      .then((list) => {
        if (cancelled) return;
        // The list already carries the bundled backend flagged `builtin`.
        setBackends(
          (list.profiles ?? []).map((profile) => ({
            id: profile.id,
            name: backendLabel(profile, tRef.current),
          })),
        );
      })
      .catch(() => {
        // Keep the empty list when the backend list is unavailable.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const json = report ? redactText(JSON.stringify(report, null, 2)) : "";
  const system = record(record(report).system);
  const errors = Array.isArray(record(report).errors)
    ? (record(report).errors as unknown[]).map(record)
    : [];
  const extensions = stringList(record(record(report).extensions).enabled);
  const logs = record(record(report).logs);
  const cliLogs = Array.isArray(logs.cli) ? logs.cli.length : 0;
  const llmLogs = Array.isArray(logs.llm) ? logs.llm.length : 0;

  async function load(next: "summary" | "full") {
    setBusy(true);
    setError(null);
    setCopied(false);
    try {
      setReport(await getDiagnostics(next));
      setLevel(next);
    } catch (loadError) {
      setError(errorMessage(loadError));
    } finally {
      setBusy(false);
    }
  }

  async function copy() {
    if (!json) return;
    try {
      await navigator.clipboard.writeText(json);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      setError(t("复制失败"));
    }
  }

  async function exportPackage() {
    if (!report) return;
    setError(null);
    setExportedPath(null);
    try {
      const { backendStatus, backendInfo } = useAppStore.getState();
      let backendDiagnostics: unknown;
      if (isTauri()) {
        try {
          backendDiagnostics = await invoke("backend_diagnostics");
        } catch {
          backendDiagnostics = undefined;
        }
      }
      const content = buildDiagnosticsExport({
        report,
        metrics: getLocalMetrics(),
        features: allFeatureFlags(),
        contract: contractSnapshot(
          backendStatus?.kind,
          backendInfo?.agentCapabilities ?? null,
        ),
        backendDiagnostics,
      });
      const stamp = new Date()
        .toISOString()
        .slice(0, 19)
        .replace(/[:T]/g, "-");
      if (!getPlatformCapabilities().desktop) {
        // Browser hosts have no native save dialog: hand the JSON to the
        // browser's download path instead.
        const blob = new Blob([content], { type: "application/json" });
        const url = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.href = url;
        link.download = `siduo-diagnostics-${stamp}.json`;
        link.click();
        URL.revokeObjectURL(url);
        setExportedPath(`siduo-diagnostics-${stamp}.json`);
        return;
      }
      const path = await invoke<string | null>("save_file_as", {
        defaultName: `siduo-diagnostics-${stamp}.json`,
        content,
        title: t("导出诊断包"),
        filterLabel: t("JSON 文件"),
        extension: "json",
      });
      if (path) setExportedPath(path);
    } catch (exportError) {
      setError(
        t("导出失败：{message}", { message: errorMessage(exportError) }),
      );
    }
  }

  async function exportGovernanceReport() {
    setError(null);
    setExportedPath(null);
    setGovernanceBusy(true);
    try {
      const loaded = await invoke<GovernanceReport>("governance_report");
      setGovernance(loaded);
      const markdown = buildGovernanceMarkdown(loaded, t);
      const stamp = new Date()
        .toISOString()
        .slice(0, 19)
        .replace(/[:T]/g, "-");
      if (!getPlatformCapabilities().desktop) {
        for (const [name, type, content] of [
          [`siduo-governance-${stamp}.md`, "text/markdown", markdown],
          [
            `siduo-governance-${stamp}.json`,
            "application/json",
            JSON.stringify(loaded, null, 2),
          ],
        ] as const) {
          const blob = new Blob([content], { type });
          const url = URL.createObjectURL(blob);
          const link = document.createElement("a");
          link.href = url;
          link.download = name;
          link.click();
          URL.revokeObjectURL(url);
        }
        setExportedPath(`siduo-governance-${stamp}`);
        return;
      }
      const markdownPath = await invoke<string | null>("save_file_as", {
        defaultName: `siduo-governance-${stamp}.md`,
        content: markdown,
        title: t("导出保护报告"),
        filterLabel: t("Markdown 文件"),
        extension: "md",
      });
      if (!markdownPath) return;
      const jsonPath = await invoke<string | null>("save_file_as", {
        defaultName: `siduo-governance-${stamp}.json`,
        content: JSON.stringify(loaded, null, 2),
        title: t("导出保护报告（机器可读）"),
        filterLabel: t("JSON 文件"),
        extension: "json",
      });
      setExportedPath(jsonPath ?? markdownPath);
    } catch (reportError) {
      setError(
        t("导出失败：{message}", { message: errorMessage(reportError) }),
      );
    } finally {
      setGovernanceBusy(false);
    }
  }

  async function toggleRestrictedToken(next: boolean) {
    setError(null);
    setProcessBusy(true);
    try {
      setProcess(
        await invoke<GovernanceProcessState>("governance_set_restricted_token", {
          enabled: next,
        }),
      );
    } catch (toggleError) {
      setError(
        t("切换受限令牌失败：{message}", {
          message: errorMessage(toggleError),
        }),
      );
    } finally {
      setProcessBusy(false);
    }
  }

  if (disabled) {
    return (
      <div className="space-y-4 text-sm">
        <div>
          <h3 className="flex items-center gap-2 text-sm font-medium">
            <Activity className="h-4 w-4 text-muted-foreground" />
            {t("诊断")}
          </h3>
          <p className="mt-1 text-xs text-muted-foreground">
            {t("生成当前会话的 Agent 诊断报告，包含系统、扩展、日志与错误。")}
          </p>
          <p data-testid="diagnostics-contract-version" className="mt-1 text-xs text-muted-foreground">
            {t("后端契约版本")}：{contractLabel}
          </p>
        </div>
        <UnsupportedNotice capability="diagnostics" />
      </div>
    );
  }

  return (
    <div className="space-y-4 text-sm">
      <div>
        <h3 className="flex items-center gap-2 text-sm font-medium">
          <Activity className="h-4 w-4 text-muted-foreground" />
          {t("诊断")}
        </h3>
        <p className="mt-1 text-xs text-muted-foreground">
          {t("生成当前会话的 Agent 诊断报告，包含系统、扩展、日志与错误。")}
        </p>
        <p data-testid="diagnostics-contract-version" className="mt-1 text-xs text-muted-foreground">
          {t("后端契约版本")}：{contractLabel}
        </p>
      </div>

      <AuditUsagePanel backends={backends} />

      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onClick={() => void load("summary")}
          disabled={!currentId || busy}
          className="rounded-md border border-border px-3 py-1.5 text-sm disabled:opacity-50"
        >
          {t("生成摘要")}
        </button>
        <button
          type="button"
          onClick={() => void load("full")}
          disabled={!currentId || busy}
          className="rounded-md border border-border px-3 py-1.5 text-sm disabled:opacity-50"
        >
          {t("生成完整报告")}
        </button>
        <button
          type="button"
          onClick={() => void copy()}
          disabled={!json}
          className="flex items-center gap-1.5 rounded-md border border-border px-3 py-1.5 text-sm disabled:opacity-50"
        >
          <Copy className="h-3.5 w-3.5" />
          {copied ? t("已复制") : t("复制 JSON")}
        </button>
        <button
          type="button"
          onClick={() => void exportPackage()}
          disabled={!report || busy}
          className="flex items-center gap-1.5 rounded-md border border-border px-3 py-1.5 text-sm disabled:opacity-50"
        >
          <Download className="h-3.5 w-3.5" />
          {t("导出诊断包")}
        </button>
      </div>

      <p className="text-xs text-muted-foreground">
        {t(
          "诊断包只含结构统计与计数，不含会话正文、命令、文件路径与工具输出。",
        )}
      </p>

      <div className="rounded-md border border-border p-3 text-xs">
        <p className="font-medium">{t("保护矩阵")}</p>
        <p className="mt-1 text-muted-foreground">
          {t(
            "四类后端逐层显示：每一格取「能力清单静态上限」与该后端最近一次探测结果的较保守者，两者都缺时显示「未探测」。",
          )}
        </p>
        <ProtectionMatrix rows={matrixRows} active={backendKind} />
      </div>

      <div className="rounded-md border border-border p-3 text-xs">
        <p className="font-medium">{t("保护报告")}</p>
        <p className="mt-1 text-muted-foreground">
          {t(
            "导出本机治理观察事实（决策统计、被阻止样本与三层深度），不含命令原文与密钥。",
          )}
        </p>
        <button
          type="button"
          onClick={() => void exportGovernanceReport()}
          disabled={governanceBusy}
          className="mt-2 flex items-center gap-1.5 rounded-md border border-border px-3 py-1.5 text-sm disabled:opacity-50"
        >
          <Download className="h-3.5 w-3.5" />
          {t("导出保护报告")}
        </button>
        {governance ? (
          <p role="status" className="mt-2 text-muted-foreground">
            {t("本机已阻止 {blocked} 次调用，共记录 {total} 条裁决。", {
              blocked: governance.decisions
                .filter((row) => row.kind === "blocked")
                .reduce((sum, row) => sum + row.count, 0),
              total: governance.decisions.reduce(
                (sum, row) => sum + row.count,
                0,
              ),
            })}
          </p>
        ) : null}
      </div>

      <div className="rounded-md border border-border p-3 text-xs">
        <p className="font-medium">{t("进程层（高级）")}</p>
        <p className="mt-1 text-muted-foreground">
          {t(
            "内置 goose、外部后端与终端都以 Job Object 限额启动；受限令牌默认关闭，开启后只影响新启动的进程，且不是沙箱。",
          )}
        </p>
        <label className="mt-2 flex items-center gap-2">
          <input
            type="checkbox"
            checked={process?.restrictedToken ?? false}
            disabled={processBusy || !process}
            onChange={(event) =>
              void toggleRestrictedToken(event.target.checked)
            }
          />
          <span>{t("受限令牌（高级，默认关闭）")}</span>
        </label>
        {process ? (
          <>
            <dl className="mt-2 grid grid-cols-2 gap-x-3 gap-y-1 text-muted-foreground">
              <dt>{t("活动进程上限")}</dt>
              <dd data-testid="process-active-limit">
                {process.activeProcesses}
              </dd>
              <dt>{t("单进程内存上限（MB）")}</dt>
              <dd>{process.processMemoryMb}</dd>
              <dt>{t("内置 goose 内存上限（MB）")}</dt>
              <dd>{process.sidecarMemoryMb ?? t("未设")}</dd>
              <dt>{t("Job 创建失败次数")}</dt>
              <dd>{process.jobFailures}</dd>
            </dl>
            {process.restrictedToken ? (
              <p className="mt-2 text-muted-foreground">
                {t("已运行的进程不受影响；切换后端或重启后生效。")}
              </p>
            ) : null}
            {process.lastSmoke.length > 0 ? (
              <table
                data-testid="process-smoke"
                className="mt-2 w-full text-left text-muted-foreground"
              >
                <thead>
                  <tr>
                    <th>{t("冒烟项")}</th>
                    <th>{t("结果")}</th>
                    <th>{t("详情")}</th>
                  </tr>
                </thead>
                <tbody>
                  {process.lastSmoke.map((row) => (
                    <tr key={row.name}>
                      <td>{row.name}</td>
                      <td>{row.ok ? t("通过") : t("失败")}</td>
                      <td>
                        {row.detail === "ok"
                          ? t("通过")
                          : row.detail === "missing"
                            ? t("未安装")
                            : row.detail}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : null}
          </>
        ) : null}
      </div>

      {exportedPath ? (
        <p role="status" className="text-xs text-muted-foreground">
          {t("已导出到 {path}", { path: exportedPath })}
        </p>
      ) : null}

      {!currentId ? (
        <p className="text-sm text-muted-foreground">{t("请先选择会话")}</p>
      ) : null}

      {level === "full" ? (
        <p className="text-xs text-warning">
          {t("完整报告包含配置与日志，分享前请检查。")}
        </p>
      ) : null}

      {error ? (
        <p role="alert" className="text-xs text-destructive">
          {error}
        </p>
      ) : null}

      {report ? (
        <div className="space-y-3">
          <div className="rounded-md border border-border bg-background/60 p-3 text-xs">
            <p>
              {t("模型")}：{text(system.provider)} / {text(system.model)}
            </p>
            <p className="mt-1 text-muted-foreground">
              {text(system.os)} {text(system.osVersion)} ·{" "}
              {text(system.architecture)} · {text(system.appVersion)}
            </p>
            <p className="mt-1 text-muted-foreground">
              {t("扩展")}：{extensions.length > 0 ? extensions.join(", ") : "—"} ·
              CLI {cliLogs} · LLM {llmLogs}
            </p>
          </div>

          <div>
            <p className="text-xs font-medium">{t("错误")}</p>
            {errors.length === 0 ? (
              <p className="mt-1 text-xs text-muted-foreground">
                {t("没有错误")}
              </p>
            ) : (
              <ul className="mt-1 space-y-1 text-xs">
                {errors.map((entry, index) => (
                  <li key={index} className="text-destructive">
                    {text(entry.path) ? `${text(entry.path)}: ` : ""}
                    {text(entry.message)}
                  </li>
                ))}
              </ul>
            )}
          </div>

          <details className="rounded-md border border-border bg-background/60 p-3 text-xs">
            <summary className="cursor-pointer font-medium">
              {t("完整 JSON")}
            </summary>
            <pre className="mt-2 max-h-96 overflow-auto whitespace-pre-wrap font-mono text-[11px]">
              {json}
            </pre>
          </details>
        </div>
      ) : null}
    </div>
  );
}
