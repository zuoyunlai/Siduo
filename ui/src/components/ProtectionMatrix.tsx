import { useEffect, useMemo, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { useT } from "../i18n";
import {
  bundledContractHandshake,
  readDeepContract,
} from "../backendContract";
import type { GovernanceReport } from "../governanceReport";
import {
  deriveProtectionMatrix,
  matrixFactsFromReport,
  PROTECTION_TIERS,
  type ProtectionDepth,
  type ProtectionMatrixInput,
  type ProtectionRow,
  type ProtectionTier,
  type ProtectionTransport,
} from "../protectionMatrix";
import { useAppStore } from "../state/store";
import { beginMatrixRequest } from "../startupTiming";

/**
 * The four-backend × three-tier protection matrix (differentiation-visibility
 * FR-004). One component renders it in the first-run guide, in settings and on
 * the thread page, and all three read the same derivation and the same
 * governance report, so the three surfaces cannot drift cell by cell.
 */

const TRANSPORT_LABELS: Record<ProtectionTransport, string> = {
  sidecar: "内置 goose",
  stdio: "外部 stdio",
  remote: "远端 wss / SSH",
  terminal: "终端托管",
};

export const TIER_LABELS: Record<ProtectionTier, string> = {
  semantic: "语义层",
  process: "进程层",
  postHoc: "事后层",
};

export const DEPTH_LABELS: Record<ProtectionDepth, string> = {
  full: "完整",
  partial: "部分",
  postHocOnly: "仅事后兜底",
  unintercepted: "未拦截",
  unavailable: "不可用",
  unknown: "未探测",
};

/** Tone per depth; only theme variables, never a hardcoded colour. */
function depthClass(depth: ProtectionDepth): string {
  switch (depth) {
    case "full":
      return "text-success";
    case "partial":
    case "postHocOnly":
      return "text-warning";
    case "unintercepted":
    case "unavailable":
      return "text-destructive";
    default:
      return "text-muted-foreground";
  }
}

/**
 * Reads the matrix inputs: the deep contract of the active backend, plus the
 * probe and observed facts of the governance report. The report call is a
 * one-shot read and only exists on the desktop host; without it the cells fall
 * back to their manifest ceiling.
 */
export function useProtectionMatrix(
  kindOverride?: string | null,
  refreshToken = 0,
): ProtectionRow[] {
  const caps = useAppStore(
    (state) => state.backendInfo?.agentCapabilities ?? null,
  );
  const storedKind = useAppStore((state) => state.backendStatus?.kind ?? null);
  const kind = kindOverride === undefined ? storedKind : kindOverride;
  const [facts, setFacts] = useState<Pick<
    ProtectionMatrixInput,
    "probe" | "observed"
  > | null>(null);

  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    // AC-011 保护矩阵请求: timed apart from rendering, first request only.
    const settle = beginMatrixRequest();
    void invoke<GovernanceReport>("governance_report")
      .then((report) => {
        settle(true);
        if (!cancelled) setFacts(matrixFactsFromReport(report));
      })
      .catch(() => {
        settle(false);
        // Keep the manifest ceiling when the host cannot read the audit stream.
      });
    return () => {
      cancelled = true;
    };
  }, [refreshToken]);

  return useMemo(() => {
    const handshake =
      kind === "bundled"
        ? readDeepContract(caps)
        : bundledContractHandshake();
    return deriveProtectionMatrix({
      handshake,
      probe: facts?.probe,
      observed: facts?.observed,
    });
  }, [caps, facts, kind]);
}

export function ProtectionMatrix({
  rows,
  active,
}: {
  rows: readonly ProtectionRow[];
  /** Highlights the row of the backend the window is currently talking to. */
  active?: string | null;
}) {
  const t = useT();
  const activeTransport: ProtectionTransport | undefined =
    active === "bundled"
      ? "sidecar"
      : active === "stdio" || active === "remote" || active === "terminal"
        ? active
        : undefined;
  return (
    <table className="mt-2 w-full border-collapse text-left text-xs">
      <caption className="sr-only">{t("后端 × 三层深度")}</caption>
      <thead>
        <tr className="text-muted-foreground">
          <th scope="col" className="pr-2 font-medium">
            {t("后端")}
          </th>
          {PROTECTION_TIERS.map((tier) => (
            <th scope="col" key={tier} className="pr-2 font-medium">
              {t(TIER_LABELS[tier])}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr
            key={row.transport}
            data-testid={`protection-row-${row.transport}`}
            aria-current={activeTransport === row.transport ? "true" : undefined}
            className={activeTransport === row.transport ? "font-medium" : ""}
          >
            <th scope="row" className="pr-2 font-normal">
              {t(TRANSPORT_LABELS[row.transport])}
            </th>
            {PROTECTION_TIERS.map((tier) => {
              const cell = row.cells[tier];
              return (
                <td
                  key={tier}
                  data-testid={`protection-cell-${row.transport}-${tier}`}
                  data-depth={cell.depth}
                  className={`pr-2 ${depthClass(cell.depth)}`}
                >
                  {t(DEPTH_LABELS[cell.depth])}
                  {cell.bundledOnly ? (
                    <span className="ml-1 text-muted-foreground">
                      {t("（仅内置）")}
                    </span>
                  ) : null}
                </td>
              );
            })}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
