import {
  BRIDGE_CAPABILITIES,
  negotiateDeepContract,
  type DeepContractHandshake,
} from "./backendContract";

/**
 * Four backends × three interception tiers, derived per cell instead of per
 * backend kind (differentiation-visibility FR-004 / AC-004). The only source of
 * the ladder is `tool-governance-gateway` FR-003 / FR-015: a cell is the more
 * conservative of
 *
 * 1. the static ceiling of the capability manifest (`backendContract.json` —
 *    whether the governance bridge capabilities are in force for that
 *    transport, and whether the transport keeps a local child / local copy that
 *    the process and post-hoc layers can actually reach), and
 * 2. the last capability probe of that backend (`kind=probe` in the governance
 *    audit stream),
 *
 * with tier facts observed in the audit stream as the weakest fallback. When
 * neither a ceiling nor a probe exists the cell stays `unknown` ("未探测"). No
 * transport is hardcoded to a level such as "完整治理" or "不可用"; dropping a
 * governance capability from the manifest drops the matching cells, which is
 * what makes the ceiling a manifest fact rather than a backend-type guess.
 */

export type ProtectionTransport = "sidecar" | "stdio" | "remote" | "terminal";

export type ProtectionTier = "semantic" | "process" | "postHoc";

export type ProtectionDepth =
  | "full"
  | "partial"
  | "postHocOnly"
  | "unintercepted"
  | "unavailable"
  | "unknown";

/** What one backend can declare about itself (capability probe, FR-015). */
export type ProbeOutcome =
  | "complete"
  | "partial"
  | "unintercepted"
  | "unavailable"
  | "unprobed";

export const PROTECTION_TRANSPORTS: readonly ProtectionTransport[] = [
  "sidecar",
  "stdio",
  "remote",
  "terminal",
];

export const PROTECTION_TIERS: readonly ProtectionTier[] = [
  "semantic",
  "process",
  "postHoc",
];

/**
 * Structural reach of one transport. These are facts about where the host can
 * act at all, not per-kind conclusions: a terminal-hosted CLI has no structured
 * ACP channel, a remote backend keeps no local copy, and only transports whose
 * child process the host spawns itself can be put under job caps.
 */
const TRANSPORT_REACH: Record<
  ProtectionTransport,
  { acp: boolean; localChild: boolean; localCopy: boolean }
> = {
  sidecar: { acp: true, localChild: true, localCopy: true },
  stdio: { acp: true, localChild: true, localCopy: true },
  remote: { acp: true, localChild: false, localCopy: false },
  terminal: { acp: false, localChild: true, localCopy: false },
};

/** Governance bridge capability IDs the matrix ceilings are read from. */
const SEMANTIC_CAPABILITY = "tool-call-governance";
const DEEP_COMMAND_POLICY = "command-policy";

/** Strongest first; the conservative pick is the later entry. */
const DEPTH_ORDER: readonly ProtectionDepth[] = [
  "full",
  "partial",
  "postHocOnly",
  "unintercepted",
  "unavailable",
];

/** What an observed tier event proves at most: the channel ran, compliance seen. */
const OBSERVED_DEPTH: Record<ProtectionTier, ProtectionDepth> = {
  semantic: "partial",
  process: "partial",
  postHoc: "partial",
};

export interface ProtectionMatrixInput {
  /**
   * The active backend's `initialize` handshake. `null` means no deep contract
   * was read; the bundled sidecar row then falls back to the manifest's own
   * declaration instead of claiming a full semantic layer.
   */
  handshake?: DeepContractHandshake | null;
  /** Governance bridge capability IDs the manifest declares. */
  bridgeCapabilities?: readonly string[];
  /** Last `kind=probe` outcome per transport and tier (governance report). */
  probe?: Partial<
    Record<ProtectionTransport, Partial<Record<ProtectionTier, ProbeOutcome>>>
  >;
  /** Tier facts the audit stream recorded (`observed` cells of the report). */
  observed?: Partial<
    Record<ProtectionTransport, Partial<Record<ProtectionTier, boolean>>>
  >;
}

export interface ProtectionCell {
  transport: ProtectionTransport;
  tier: ProtectionTier;
  depth: ProtectionDepth;
  /** True when the depth comes from a deep (bundled-only) capability. */
  bundledOnly: boolean;
}

export interface ProtectionRow {
  transport: ProtectionTransport;
  cells: Record<ProtectionTier, ProtectionCell>;
}

function weaker(left: ProtectionDepth, right: ProtectionDepth): ProtectionDepth {
  const leftRank = DEPTH_ORDER.indexOf(left);
  const rightRank = DEPTH_ORDER.indexOf(right);
  if (leftRank < 0) return right;
  if (rightRank < 0) return left;
  return leftRank >= rightRank ? left : right;
}

function probeDepth(outcome: ProbeOutcome | undefined): ProtectionDepth | null {
  switch (outcome) {
    case "complete":
      return "full";
    case "partial":
      return "partial";
    case "unintercepted":
      return "unintercepted";
    case "unavailable":
      return "unavailable";
    default:
      // `unprobed` is the absence of a result, not a level of its own.
      return null;
  }
}

/** Deep capabilities the handshake actually activated, never substituted. */
export function declaredDeepCapabilities(
  handshake: DeepContractHandshake | null | undefined,
): readonly string[] {
  if (!handshake) return [];
  return negotiateDeepContract(handshake).activated;
}

interface Ceiling {
  depth: ProtectionDepth;
  bundledOnly: boolean;
}

/**
 * Static ceiling for one cell: what the manifest allows this transport at this
 * tier. `null` means the manifest grants nothing here, so the cell can only be
 * filled by a probe (or stays `unknown`).
 */
function ceiling(
  tier: ProtectionTier,
  transport: ProtectionTransport,
  bridge: readonly string[],
  deepActivated: readonly string[],
): Ceiling | null {
  const reach = TRANSPORT_REACH[transport];
  if (tier === "semantic") {
    if (!reach.acp || !bridge.includes(SEMANTIC_CAPABILITY)) {
      // Nothing in front of the call: the host can only report it afterwards.
      return { depth: "unintercepted", bundledOnly: false };
    }
    if (transport === "sidecar" && deepActivated.includes(DEEP_COMMAND_POLICY)) {
      // The bundled sidecar also adjudicates inside its own process, which is
      // the one protection no external backend can inherit.
      return { depth: "full", bundledOnly: true };
    }
    // The bridge adjudicates as soon as the backend asks, but whether a
    // third-party backend stops after a deny is only known from a probe.
    return { depth: "partial", bundledOnly: false };
  }
  if (tier === "process") {
    // Job caps and the restricted token bound how many processes a transport
    // may spawn and how much memory they use; they never block the command.
    // H7: transports without a local child the host spawns (remote/server)
    // have NO process layer available at all — not "unprobed" but "unavailable".
    return reach.localChild
      ? { depth: "partial", bundledOnly: false }
      : { depth: "unavailable", bundledOnly: false };
  }
  // Snapshots, diff, rollback and the audit stream cover a local copy only.
  return reach.localCopy ? { depth: "partial", bundledOnly: false } : null;
}

export function protectionCell(
  transport: ProtectionTransport,
  tier: ProtectionTier,
  input: ProtectionMatrixInput = {},
): ProtectionCell {
  const bridge = input.bridgeCapabilities ?? BRIDGE_CAPABILITIES.map((entry) => entry.id);
  const deep = declaredDeepCapabilities(input.handshake);
  const cap = ceiling(tier, transport, bridge, deep);
  const probe = probeDepth(input.probe?.[transport]?.[tier]);
  if (probe) {
    return {
      transport,
      tier,
      depth: cap ? weaker(cap.depth, probe) : probe,
      bundledOnly: cap?.bundledOnly === true && probe === "full",
    };
  }
  if (cap) {
    return { transport, tier, depth: cap.depth, bundledOnly: cap.bundledOnly };
  }
  const observed = input.observed?.[transport]?.[tier] === true;
  return {
    transport,
    tier,
    depth: observed ? OBSERVED_DEPTH[tier] : "unknown",
    bundledOnly: false,
  };
}

/** The whole four-transport matrix; every surface renders this one function. */
export function deriveProtectionMatrix(
  input: ProtectionMatrixInput = {},
): ProtectionRow[] {
  return PROTECTION_TRANSPORTS.map((transport) => ({
    transport,
    cells: {
      semantic: protectionCell(transport, "semantic", input),
      process: protectionCell(transport, "process", input),
      postHoc: protectionCell(transport, "postHoc", input),
    },
  }));
}

/**
 * Reads the probe and observed facts out of the governance report (FR-013).
 * The report is the single data source; both the matrix and the report's own
 * table therefore describe the same audit stream.
 */
export function matrixFactsFromReport(report: {
  matrix: readonly {
    transport: string;
    semantic: string;
    process: string;
    postHoc: string;
    probe?: {
      semantic?: string | null;
      process?: string | null;
      postHoc?: string | null;
    };
  }[];
}): {
  probe: ProtectionMatrixInput["probe"];
  observed: ProtectionMatrixInput["observed"];
} {
  const probe: NonNullable<ProtectionMatrixInput["probe"]> = {};
  const observed: NonNullable<ProtectionMatrixInput["observed"]> = {};
  for (const row of report.matrix) {
    const transport = row.transport as ProtectionTransport;
    if (!PROTECTION_TRANSPORTS.includes(transport)) continue;
    probe[transport] = {
      semantic: asProbeOutcome(row.probe?.semantic),
      process: asProbeOutcome(row.probe?.process),
      postHoc: asProbeOutcome(row.probe?.postHoc),
    };
    observed[transport] = {
      semantic: row.semantic === "observed",
      process: row.process === "observed",
      postHoc: row.postHoc === "observed",
    };
  }
  return { probe, observed };
}

function asProbeOutcome(value: string | null | undefined): ProbeOutcome | undefined {
  switch (value) {
    case "complete":
    case "partial":
    case "unintercepted":
    case "unavailable":
    case "unprobed":
      return value;
    default:
      return undefined;
  }
}
