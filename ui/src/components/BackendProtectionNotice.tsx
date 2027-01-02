import { ShieldAlert, ShieldCheck } from "lucide-react";
import { useT } from "../i18n";
import {
  DEEP_CAPABILITIES,
  capabilityStates,
  negotiateDeepContract,
  readDeepContract,
  type DeepContractHandshake,
  type ProtectionState,
} from "../backendContract";
import { useAppStore } from "../state/store";
import {
  PROTECTION_TIERS,
  type ProtectionDepth,
  type ProtectionRow,
  type ProtectionTier,
} from "../protectionMatrix";
import {
  DEPTH_LABELS,
  ProtectionMatrix,
  TIER_LABELS,
  useProtectionMatrix,
} from "./ProtectionMatrix";

/**
 * Protection scope of the active backend, rendered by tier instead of by
 * backend kind (differentiation-visibility FR-004 / AC-004).
 *
 * The three templates of the previous version ("bridge baseline / bundled goose
 * patch only / not guaranteed") are gone: each tier now gets its own line whose
 * ladder comes from the cells of the shared matrix, so the same backend can be
 * deeper on one layer than on another. The tiers themselves are described by
 * what intercepts there, never by a conclusion such as "fully governed".
 */

export interface ProtectionLine {
  key: string;
  items?: string[];
  /** Set on the three per-tier lines; `key` is then unused. */
  tier?: ProtectionTier;
  depth?: ProtectionDepth;
}

/** What happens at each tier; the depth itself always comes from the matrix. */
const TIER_ITEMS: Record<ProtectionTier, readonly string[]> = {
  semantic: ["ACP 审批裁决", "CLI hooks 拒绝", "MCP 代理"],
  process: ["Job 限额", "受限令牌（默认关闭）"],
  postHoc: ["回合快照", "diff 与回滚", "治理审计与保护报告"],
};

const TIER_TEMPLATE = "{tier}：{depth}（{items}）";

export function activeRow(
  rows: readonly ProtectionRow[],
  kind: string,
): ProtectionRow | undefined {
  const transport =
    kind === "bundled"
      ? "sidecar"
      : kind === "stdio" || kind === "remote" || kind === "terminal"
        ? kind
        : undefined;
  if (!transport) return undefined;
  return rows.find((row) => row.transport === transport);
}

/**
 * One line per tier for `kind`, plus the bundled-only deep capabilities the
 * backend cannot inherit. Items are capability or bridge names, translated by
 * the caller; nothing here decides a ladder on its own.
 */
export function protectionLines(
  kind: string,
  rows: readonly ProtectionRow[],
  handshake: DeepContractHandshake | null = null,
  disabled: readonly string[] = [],
): ProtectionLine[] {
  const lines: ProtectionLine[] = [];
  const row = activeRow(rows, kind);
  if (row) {
    for (const tier of PROTECTION_TIERS) {
      lines.push({
        key: TIER_TEMPLATE,
        tier,
        depth: row.cells[tier].depth,
        items: [...TIER_ITEMS[tier]],
      });
    }
  }

  const states = capabilityStates(kind, handshake, disabled);
  const byState = (state: ProtectionState) =>
    states.filter((entry) => entry.state === state).map((entry) => entry.label);
  const bundled = kind === "bundled";
  const negotiation = negotiateDeepContract(handshake);

  if (!bundled) {
    const notInherited = byState("unavailable");
    if (notInherited.length > 0) {
      lines.push({ key: "仅内置 goose 进程内提供，本后端不继承：{items}", items: notInherited });
    }
    lines.push({
      key: "外部后端是否加载 hooks、技能与代理由其后端自身决定；司舵 Host 仅在工作区信任门禁下管理对应文件（Claude Code 为 .claude 目录）。",
    });
    lines.push({
      key: "原因：这些保护由 goose 进程内实现，外部后端需要自行提供同类保护。",
    });
    return lines;
  }

  if (row?.cells.semantic.bundledOnly) {
    lines.push({
      key: "「完整（仅内置）」表示该层由内置 goose 的进程内能力补齐，外部后端不可继承。",
    });
  }

  if (!handshake) {
    lines.push({ key: "内置 goose 未声明深度契约，深度能力按每一格的实际推导呈现。" });
  }
  if (negotiation.unsupportedRequired.length > 0) {
    lines.push({
      key: "必需能力未激活：{items}",
      items: negotiation.unsupportedRequired
        .map((id) => DEEP_CAPABILITIES.find((entry) => entry.id === id)?.label)
        .filter((label): label is string => Boolean(label)),
    });
  }
  return lines;
}

/**
 * Formats the lines for display. A tier line reads `层：档位（拦截来源）`, the
 * other lines are a single sentence with an optional item list.
 */
export function formatProtectionLines(
  lines: ProtectionLine[],
  t: (text: string, params?: Record<string, string>) => string,
): string[] {
  return lines.map((line) => {
    const items = (line.items ?? []).map((item) => t(item)).join(t("、"));
    if (line.tier && line.depth) {
      return t(line.key, {
        tier: t(TIER_LABELS[line.tier]),
        depth: t(DEPTH_LABELS[line.depth]),
        items,
      });
    }
    if (!line.items) return t(line.key);
    return t(line.key, { items });
  });
}

export function BackendProtectionNotice({ kind }: { kind?: string }) {
  const t = useT();
  const caps = useAppStore(
    (state) => state.backendInfo?.agentCapabilities ?? null,
  );
  const rows = useProtectionMatrix(kind);
  if (!kind) return null;
  const handshake = readDeepContract(caps);
  const row = activeRow(rows, kind);
  // Success only means every tier of this backend is at least partially
  // reachable; it never claims the backend is protected or isolated.
  const reachable = row
    ? PROTECTION_TIERS.every((tier) =>
        (["full", "partial", "postHocOnly"] as ProtectionDepth[]).includes(
          row.cells[tier].depth,
        ),
      )
    : false;
  const Icon = reachable ? ShieldCheck : ShieldAlert;
  const tone = reachable
    ? "border-success/40 bg-success/10 text-success"
    : "border-warning/40 bg-warning/10 text-warning";
  return (
    <section
      role="note"
      aria-label={t("后端保障范围")}
      className={`mx-3 mt-2 mb-2 flex items-start gap-2 rounded-md border px-3 py-2 text-xs ${tone}`}
    >
      <Icon className="mt-0.5 h-3.5 w-3.5 shrink-0" />
      <div className="space-y-0.5">
        <p className="font-medium">{t("逐层看保护：同一后端在不同层深浅不同")}</p>
        <ProtectionMatrix rows={rows} active={kind} />
        {formatProtectionLines(protectionLines(kind, rows, handshake), t).map(
          (line) => (
            <p key={line}>{line}</p>
          ),
        )}
      </div>
    </section>
  );
}
