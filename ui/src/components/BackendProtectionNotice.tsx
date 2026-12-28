import { ShieldAlert, ShieldCheck } from "lucide-react";
import { useT } from "../i18n";
import {
  BRIDGE_CAPABILITIES,
  DEEP_CAPABILITIES,
  capabilityStates,
  negotiateDeepContract,
  readDeepContract,
  type DeepContractHandshake,
  type ProtectionState,
} from "../backendContract";
import { useAppStore } from "../state/store";

export interface ProtectionLine {
  key: string;
  items?: string[];
}

/**
 * Protection scope matrix for the active backend (FR-001/FR-003). Every line
 * is derived from the versioned capability manifest plus the active backend's
 * `initialize` handshake, so a backend without the declared deep contract can
 * never be shown as fully protected.
 */
/** The three backend kinds shown in the protection matrix (FR-004). */
export const PROTECTION_MATRIX_KINDS = [
  { kind: "bundled", label: "goose（内置）" },
  { kind: "stdio", label: "外部 ACP 后端" },
  { kind: "terminal", label: "终端托管后端" },
] as const;

const BRIDGE_TEMPLATE = "桥基线（所有后端）：{items}";
const FULL_TEMPLATE = "完整（内置 goose 进程内）：{items}";
const PARTIAL_TEMPLATE = "桥层部分：{items}";
const UNAVAILABLE_TEMPLATE = "不可用：{items}";
const UNAVAILABLE_EXTERNAL_TEMPLATE =
  "不继承（仅内置 goose 进程内提供）：{items}";
const EXTERNAL_HOST_ASSETS =
  "外部后端是否加载 hooks、技能与代理由其后端自身决定；司舵 Host 仅在工作区信任门禁下管理对应文件（Claude Code 为 .claude 目录），不继承内置 goose 的进程内语义。";
const NOT_GUARANTEED_BUNDLED =
  "不保障：未标为完整的项不享有内置 goose 的进程内保证。";
const NOT_GUARANTEED_EXTERNAL =
  "不保障：不继承司舵的 goose 深度能力（含工作区信任门禁），上述保护需由你自行把关。";
const NO_DEEP_CONTRACT =
  "内置 goose 未声明深度契约，深度能力按桥层部分或不可用降级。";
const TERMINAL_DEGRADED =
  "终端托管降级：不提供结构化审批卡、能力探测与工具卡，能力层级低于结构化 ACP 后端。";
const TERMINAL_APPROVAL =
  "权限与交互提示需在终端视图直接回答，不经过结构化审批。";
const REQUIRED_MISSING_TEMPLATE = "必需能力未激活：{items}";

export function protectionLines(
  kind: string,
  handshake: DeepContractHandshake | null = null,
  disabled: readonly string[] = [],
): ProtectionLine[] {
  const bridgeItems = BRIDGE_CAPABILITIES.map((capability) => capability.label);
  const states = capabilityStates(kind, handshake, disabled);
  const byState = (state: ProtectionState) =>
    states.filter((entry) => entry.state === state).map((entry) => entry.label);

  const lines: ProtectionLine[] = [];
  const bundled = kind === "bundled";
  if (kind === "terminal") {
    lines.push({ key: TERMINAL_DEGRADED }, { key: TERMINAL_APPROVAL });
  }
  lines.push({ key: BRIDGE_TEMPLATE, items: bridgeItems });

  const full = byState("full");
  const partial = byState("partial");
  const unavailable = byState("unavailable");
  if (full.length > 0) lines.push({ key: FULL_TEMPLATE, items: full });
  if (partial.length > 0) lines.push({ key: PARTIAL_TEMPLATE, items: partial });
  if (unavailable.length > 0) {
    lines.push({
      key: bundled ? UNAVAILABLE_TEMPLATE : UNAVAILABLE_EXTERNAL_TEMPLATE,
      items: unavailable,
    });
  }
  const negotiation = negotiateDeepContract(handshake);
  // A backend that does not implement the goose deep contract (external /
  // terminal) cannot be "missing" a goose-required capability; saying so
  // would read as a broken backend. Only bundled goose is expected to
  // activate required capabilities.
  if (bundled && negotiation.unsupportedRequired.length > 0) {
    lines.push({
      key: REQUIRED_MISSING_TEMPLATE,
      items: negotiation.unsupportedRequired
        .map((id) => DEEP_CAPABILITIES.find((entry) => entry.id === id)?.label)
        .filter((label): label is string => Boolean(label)),
    });
  }

  if (kind === "bundled") {
    if (!handshake) lines.push({ key: NO_DEEP_CONTRACT });
    if (partial.length > 0 || unavailable.length > 0) {
      lines.push({ key: NOT_GUARANTEED_BUNDLED });
    } else {
      lines.push({ key: "不保障项：无。" });
    }
  } else {
    lines.push({ key: EXTERNAL_HOST_ASSETS });
    lines.push({ key: NOT_GUARANTEED_EXTERNAL });
  }
  return lines;
}

export function formatProtectionLines(
  lines: ProtectionLine[],
  t: (text: string, params?: Record<string, string>) => string,
): string[] {
  return lines.map((line) => {
    if (!line.items) return t(line.key);
    const items = line.items.map((item) => t(item)).join(t("、"));
    return t(line.key, { items });
  });
}

export function BackendProtectionNotice({ kind }: { kind?: string }) {
  const t = useT();
  const caps = useAppStore(
    (state) => state.backendInfo?.agentCapabilities ?? null,
  );
  if (!kind) return null;
  const handshake = readDeepContract(caps);
  const bundled = kind === "bundled";
  const fullForBundled =
    bundled && handshake != null && capabilityStates(kind, handshake).every(
      (entry) => entry.state === "full",
    );
  const Icon = fullForBundled ? ShieldCheck : ShieldAlert;
  const tone = fullForBundled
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
        {formatProtectionLines(protectionLines(kind, handshake), t).map(
          (line) => (
            <p key={line}>{line}</p>
          ),
        )}
      </div>
    </section>
  );
}
