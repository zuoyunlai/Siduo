import type { AgentCapabilities } from "@agentclientprotocol/sdk/unstable";
import manifest from "./backendContract.json";

/**
 * Single source of truth for Siduo's backend contract layers (ADR 0009 /
 * `backend-contract` FR-001..FR-005). Bridge capabilities are shared by every
 * backend that goes through Siduo's ACP bridge. Deep capabilities live inside
 * the bundled goose sidecar and are declared by its `initialize` handshake
 * (`agentCapabilities._meta.siduo.deepContract`); everything else is judged
 * from that handshake, never from the backend name or version.
 */

export type CapabilityLayer = "product" | "bridge" | "deep";
export type ProtectionState = "full" | "partial" | "unavailable";
export type DeepCapabilityId = string;

export interface BridgeCapability {
  readonly id: string;
  readonly layer: "bridge";
  readonly required: boolean;
  readonly sinceContract: string;
  readonly label: string;
  readonly source: "bridge";
  readonly guarantees: { readonly full: string };
}

export interface DeepCapability {
  readonly id: DeepCapabilityId;
  readonly layer: "deep";
  readonly required: boolean;
  readonly sinceContract: string;
  readonly label: string;
  readonly source: "bundled-goose";
  readonly guarantees: {
    readonly full: string;
    readonly partial?: string | null;
    readonly unavailable: string;
  };
}

export interface DeepContractHandshake {
  readonly version: string;
  readonly capabilities: readonly string[];
  readonly activated?: readonly string[];
}

export interface ManifestShape {
  readonly schemaVersion: number;
  readonly contractVersion: string;
  readonly bridgeCapabilities: readonly BridgeCapability[];
  readonly deepCapabilities: readonly DeepCapability[];
}

const MANIFEST = manifest as unknown as ManifestShape;

export const CONTRACT_VERSION: string = MANIFEST.contractVersion;
export const BRIDGE_CAPABILITIES: readonly BridgeCapability[] =
  MANIFEST.bridgeCapabilities;
export const DEEP_CAPABILITIES: readonly DeepCapability[] =
  MANIFEST.deepCapabilities;

export function deepCapability(id: string): DeepCapability | undefined {
  return DEEP_CAPABILITIES.find((capability) => capability.id === id);
}

/** The handshake the bundled sidecar is built to declare. */
export function bundledContractHandshake(): DeepContractHandshake {
  return {
    version: CONTRACT_VERSION,
    capabilities: DEEP_CAPABILITIES.map((capability) => capability.id),
  };
}

/**
 * Reads `agentCapabilities._meta.siduo.deepContract` from the last successful
 * ACP handshake. Missing or malformed declarations return null so callers
 * degrade to bridge-level guarantees instead of trusting a partial payload.
 */
export function readDeepContract(
  caps: AgentCapabilities | null | undefined,
): DeepContractHandshake | null {
  const raw = (
    caps as
      | {
          _meta?: { siduo?: { deepContract?: unknown } };
        }
      | null
      | undefined
  )?._meta?.siduo?.deepContract;
  if (!raw || typeof raw !== "object") return null;
  const { version, capabilities, activated } = raw as {
    version?: unknown;
    capabilities?: unknown;
    activated?: unknown;
  };
  if (typeof version !== "string" || version.trim() === "") return null;
  if (!Array.isArray(capabilities)) return null;
  const ids = capabilities.filter(
    (value): value is string => typeof value === "string" && value.trim() !== "",
  );
  const validActivated =
    Array.isArray(activated) &&
    activated.every((value) => typeof value === "string" && value.trim() !== "");
  return {
    version,
    capabilities: [...new Set(ids)],
    ...(validActivated
      ? {
          activated: [
            ...new Set((activated as string[]).map((value) => value.trim())),
          ],
        }
      : {}),
  };
}

export interface ContractNegotiation {
  /** Capabilities the backend declared in its handshake. */
  readonly declared: readonly string[];
  /** Requested capabilities the backend both declared and activated. */
  readonly activated: readonly string[];
  /** Required manifest capabilities that were not activated. */
  readonly unsupportedRequired: readonly string[];
  /** Requested capabilities that were ignored (never substituted). */
  readonly rejected: readonly string[];
}

function contractMajor(version: string): string {
  return version.trim().split(".")[0] ?? "";
}

/**
 * Negotiate requested capabilities against a handshake (FR-011). Extensions
 * are opt-in: undeclared requests are ignored (never substituted), the
 * handshake's `activated` list is the effective set (absent means equal to
 * `capabilities`), and a major contract mismatch activates nothing.
 */
export function negotiateDeepContract(
  handshake: DeepContractHandshake | null | undefined,
  requested: readonly string[] = DEEP_CAPABILITIES.map((capability) => capability.id),
  manifest: readonly Pick<DeepCapability, "id" | "required">[] = DEEP_CAPABILITIES,
): ContractNegotiation {
  const declared = [...new Set(handshake?.capabilities ?? [])];
  const compatible =
    handshake != null &&
    contractMajor(handshake.version) === contractMajor(CONTRACT_VERSION);
  const effective = compatible ? [...new Set(handshake.activated ?? declared)] : [];
  const declaredSet = new Set(declared);
  const activeSet = new Set(effective.filter((id) => declaredSet.has(id)));
  const activated = requested.filter((id) => activeSet.has(id));
  const rejected = [...new Set(requested)].filter((id) => !activeSet.has(id));
  const unsupportedRequired = manifest.filter(
    (capability) => capability.required && !activeSet.has(capability.id),
  ).map((capability) => capability.id);
  return { declared, activated, unsupportedRequired, rejected };
}

/**
 * Three-state guarantee for one deep capability on the given backend kind
 * (FR-003): full only when the bundled sidecar declares it in the handshake;
 * partial when a bridge-level fallback exists; unavailable otherwise.
 */
export function deepProtectionState(
  id: DeepCapabilityId,
  options: {
    kind?: string | null;
    handshake?: DeepContractHandshake | null;
    disabled?: readonly string[];
  } = {},
): ProtectionState {
  const capability = deepCapability(id);
  if (!capability) return "unavailable";
  if (options.disabled?.includes(id)) {
    return capability.guarantees.partial ? "partial" : "unavailable";
  }
  const declared = options.handshake?.capabilities.includes(id) ?? false;
  const negotiation = negotiateDeepContract(options.handshake ?? null, [id]);
  if (options.kind === "bundled" && declared && negotiation.activated.includes(id)) {
    return "full";
  }
  return capability.guarantees.partial ? "partial" : "unavailable";
}

export function capabilityStates(
  kind: string | null | undefined,
  handshake: DeepContractHandshake | null | undefined,
  disabled: readonly string[] = [],
): Array<{ id: string; label: string; state: ProtectionState }> {
  return DEEP_CAPABILITIES.map((capability) => ({
    id: capability.id,
    label: capability.label,
    state: deepProtectionState(capability.id, { kind, handshake, disabled }),
  }));
}

/**
 * Snapshot embedded in the user-triggered diagnostics export (NFR-003):
 * manifest version, the handshake the active backend declared and the
 * three-state view derived from it. Never contains secrets or prompts.
 */
export function contractSnapshot(
  kind: string | null | undefined,
  caps: AgentCapabilities | null | undefined,
  disabled: readonly string[] = [],
): {
  contractVersion: string;
  declared: DeepContractHandshake | null;
  capabilities: Record<string, ProtectionState>;
  negotiation: ContractNegotiation;
} {
  const declared = readDeepContract(caps);
  const capabilities: Record<string, ProtectionState> = {};
  for (const entry of capabilityStates(kind, declared, disabled)) {
    capabilities[entry.id] = entry.state;
  }
  return {
    contractVersion: CONTRACT_VERSION,
    declared,
    capabilities,
    negotiation: negotiateDeepContract(declared),
  };
}
