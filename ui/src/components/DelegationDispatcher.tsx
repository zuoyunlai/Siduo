import { useEffect, useRef } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { logError } from "../log";
import { listThreads } from "../threads";
import { useAppStore } from "../state/store";
import {
  childThreadTitles,
  deliverableMessages,
  mapDelegationAsks,
  sameDelegatedSessions,
  sameDelegationAsks,
  sameDelegationGates,
  toDelegationNodes,
  type OrchestrationFile,
} from "../delegationRuntime";
import {
  EMPTY_ORCHESTRATION,
  fetchOrchestrationUpdate,
  type OrchestrationChanges,
} from "../orchestrationSubscription";

/**
 * Delivers persisted orchestration wakes and dispatch work while Siduo MCP is
 * enabled, independent of whether a thread is currently open or the lineage
 * dock is mounted. Renders nothing.
 */
export function DelegationDispatcher() {
  const deliverDelegationWakes = useAppStore(
    (state) => state.deliverDelegationWakes,
  );
  const deliverDelegationDispatches = useAppStore(
    (state) => state.deliverDelegationDispatches,
  );
  const setDelegationState = useAppStore((state) => state.setDelegationState);
  const setDelegatedSessions = useAppStore(
    (state) => state.setDelegatedSessions,
  );
  const orchestrationRef = useRef<OrchestrationFile>(EMPTY_ORCHESTRATION);

  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    let loading = false;
    const load = async () => {
      if (loading || disposed) return;
      loading = true;
      try {
        const [file, orchestration] = await Promise.all([
          listThreads(),
          fetchOrchestrationUpdate(
            orchestrationRef.current,
            () => invoke<OrchestrationFile>("orchestration_list"),
            (since) =>
              invoke<OrchestrationChanges>("orchestration_changes", { since }),
          ),
        ]);
        if (disposed) return;
        orchestrationRef.current = orchestration;
        const nodes = toDelegationNodes(file.threads);
        // FR-031 (audit C3): write to the store only when a value actually
        // changed; polling repeatedly with unchanged data must not re-render
        // the delegation consumers.
        const nextSessions = childThreadTitles(file.threads);
        const state = useAppStore.getState();
        if (!sameDelegatedSessions(state.delegatedSessions, nextSessions)) {
          setDelegatedSessions(nextSessions);
        }
        const nextAsks = mapDelegationAsks(
          orchestration.messages,
          orchestration.dispatches,
        );
        const nextGates = orchestration.gates ?? [];
        if (
          !sameDelegationAsks(state.delegationAsks, nextAsks) ||
          !sameDelegationGates(state.delegationGates, nextGates)
        ) {
          setDelegationState(nextAsks, nextGates);
        }
        void deliverDelegationWakes(
          deliverableMessages(orchestration.messages),
          nodes,
        ).catch((error) => logError("delegation-wakes", error));
        void deliverDelegationDispatches(
          orchestration.tasks ?? [],
          orchestration.dispatches ?? [],
          file.threads,
        ).catch((error) => logError("delegation-dispatches", error));
      } catch (error) {
        logError("delegation-dispatcher", error);
      } finally {
        loading = false;
      }
    };
    void load();
    // Events stay the primary trigger; polling is a slower fallback now.
    const timer = window.setInterval(() => void load(), 10000);
    let unlisten: (() => void) | undefined;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen("orchestration://changed", () => {
          void load();
        }),
      )
      .then((stop) => {
        if (typeof stop !== "function") return;
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // Polling above remains the fallback when events are unavailable.
      });
    return () => {
      disposed = true;
      unlisten?.();
      window.clearInterval(timer);
    };
  }, [
    deliverDelegationWakes,
    deliverDelegationDispatches,
    setDelegationState,
    setDelegatedSessions,
  ]);

  return null;
}
