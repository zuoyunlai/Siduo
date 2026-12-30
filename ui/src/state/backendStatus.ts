import { translate } from "../i18n";
import type { AppState, GetState, SetState } from "./store";

export type BackendStatusActions = Pick<AppState, "applyBackendStatus">;

interface BackendStatusDeps {
  get: GetState;
  set: SetState;
  backendScope: () => string;
  getRuntimeKey: () => string | null;
  setRuntimeKey: (value: string) => void;
  getProviderReconnectInFlight: () => boolean;
}

/**
 * Reacts to backend status snapshots: forwards error/ready attention to the
 * current thread and schedules a reset only when the runtime identity changes.
 */
export function createBackendStatusActions({
  get,
  set,
  backendScope,
  getRuntimeKey,
  setRuntimeKey,
  getProviderReconnectInFlight,
}: BackendStatusDeps): BackendStatusActions {
  return {
    applyBackendStatus(status) {
      set({ backendStatus: status });
      if (status.state === "error") {
        // P1 T014: only the thread bound to the failing backend gets the error;
        // there is no automatic sidecar start or backend fallback here.
        const threadId = get().currentThreadId;
        if (threadId && status.activeId === backendScope()) {
          const reason = status.reason ?? translate("后端不可用");
          set((state) => ({
            threadErrors: { ...state.threadErrors, [threadId]: reason },
            error: reason,
          }));
        }
        return;
      }
      const key = `${status.activeId}:${status.kind}:${status.generation}:${status.incarnation ?? "legacy"}`;
      const previousKey = getRuntimeKey();
      if (status.state === "ready") {
        const threadId = get().currentThreadId;
        if (threadId && get().threadErrors[threadId]) {
          set((state) => {
            const next = { ...state.threadErrors };
            delete next[threadId];
            return { threadErrors: next };
          });
        }
        // A ready event for a runtime we have not adopted yet (cold start, or a
        // manual reconnect after the backend errored) means the previous init
        // raced the startup and the view should rebuild on the new runtime. A
        // repeated ready for the SAME runtime after a local error (a failed
        // turn/openSession, or an unrelated backend save that re-emits status)
        // must not wipe the current session.
        if (get().status === "error" && previousKey !== key) {
          setRuntimeKey(key);
          void get().resetBackend();
          return;
        }
      }
      if (previousKey === null) {
        setRuntimeKey(key);
        return;
      }
      // A `starting` snapshot can still carry the old generation while the
      // profile file already names the new target, so it is not evidence of a
      // replacement: wait for the ready/error that ends the switch.
      if (status.state === "starting") return;
      if (previousKey === key) return;
      // A controlled provider-config reload reconnects softly in place; the
      // hard reset would drop the current session the reload must preserve
      // (differentiation-visibility FR-005).
      if (getProviderReconnectInFlight()) {
        setRuntimeKey(key);
        return;
      }
      setRuntimeKey(key);
      void get().resetBackend();
    },
  };
}
