import type {
  DelegationDispatch,
  DelegationGate,
  DelegationTask,
} from "./delegation";
import type { OrchestrationFile, OrchestrationMessage } from "./delegationRuntime";

/**
 * Incremental read model for delegated tasks (FR-023). The first snapshot is
 * `orchestration_list` (it carries `revision`); later updates call
 * `orchestration_changes({ since })` and merge entities by id. A `reset`
 * payload replaces the local sets because pruning removed entries the delta
 * cannot describe.
 */
export interface OrchestrationChanges {
  revision: number;
  prunedAtRevision?: number;
  reset: boolean;
  tasks?: DelegationTask[];
  dispatches?: DelegationDispatch[];
  messages?: OrchestrationMessage[];
  gates?: DelegationGate[];
}

export const EMPTY_ORCHESTRATION: OrchestrationFile = {
  revision: 0,
  prunedAtRevision: 0,
  tasks: [],
  dispatches: [],
  messages: [],
  gates: [],
};

export function mergeOrchestrationChanges(
  current: OrchestrationFile,
  changes: OrchestrationChanges,
): OrchestrationFile {
  if (changes.reset) {
    return {
      revision: changes.revision,
      prunedAtRevision: changes.prunedAtRevision ?? current.prunedAtRevision,
      tasks: changes.tasks ?? [],
      dispatches: changes.dispatches ?? [],
      messages: changes.messages ?? [],
      gates: changes.gates ?? [],
    };
  }
  return {
    revision: Math.max(current.revision ?? 0, changes.revision),
    prunedAtRevision: Math.max(
      current.prunedAtRevision ?? 0,
      changes.prunedAtRevision ?? 0,
    ),
    tasks: mergeById(current.tasks ?? [], changes.tasks ?? [], (item) => item.taskId),
    dispatches: mergeById(
      current.dispatches ?? [],
      changes.dispatches ?? [],
      (item) => item.dispatchId,
    ),
    messages: mergeById(
      current.messages ?? [],
      changes.messages ?? [],
      (item) => item.messageId,
    ),
    gates: mergeById(current.gates ?? [], changes.gates ?? [], (item) => item.gateId),
  };
}

function mergeById<T>(
  current: readonly T[],
  incoming: readonly T[],
  keyOf: (item: T) => string,
): T[] {
  if (incoming.length === 0) return [...current];
  const incomingByKey = new Map(incoming.map((item) => [keyOf(item), item]));
  const merged = current.map((item) => incomingByKey.get(keyOf(item)) ?? item);
  const seen = new Set(current.map(keyOf));
  for (const item of incoming) {
    if (!seen.has(keyOf(item))) {
      merged.push(item);
      seen.add(keyOf(item));
    }
  }
  return merged;
}

/** True when `input` looks like an incremental payload rather than a full file. */
export function isOrchestrationChanges(input: unknown): input is OrchestrationChanges {
  if (!input || typeof input !== "object") return false;
  const raw = input as Record<string, unknown>;
  return typeof raw.revision === "number" && typeof raw.reset === "boolean";
}

/**
 * Snapshot-then-delta loader. Callers keep the returned file and pass it back
 * next time: revision > 0 requests only changes, and any transport failure or
 * stale payload falls back to a full `orchestration_list` snapshot.
 */
export async function fetchOrchestrationUpdate(
  current: OrchestrationFile,
  loadList: () => Promise<OrchestrationFile>,
  loadChanges: (since: number) => Promise<OrchestrationChanges>,
): Promise<OrchestrationFile> {
  const revision = current.revision ?? 0;
  if (revision > 0) {
    try {
      const changes = await loadChanges(revision);
      if (isOrchestrationChanges(changes)) {
        return mergeOrchestrationChanges(current, changes);
      }
    } catch {
      // Older backends or a transient failure: fall through to a full load.
    }
  }
  const file = await loadList();
  return {
    revision: file.revision ?? 0,
    prunedAtRevision: file.prunedAtRevision ?? 0,
    tasks: file.tasks ?? [],
    dispatches: file.dispatches ?? [],
    messages: file.messages ?? [],
    gates: file.gates ?? [],
  };
}
