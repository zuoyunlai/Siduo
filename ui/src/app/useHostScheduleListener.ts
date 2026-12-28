import { useEffect } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { errorMessage } from "../errors";
import { logError } from "../log";
import {
  runDueHostSchedule,
  type HostSchedule,
} from "../hostSchedules";
import { useAppStore } from "../state/store";

const SCHEDULE_DUE_EVENT = "host-schedule-due";

/**
 * Executes plans claimed by the Host scheduler: open a session on the plan's
 * backend and send its prompt. Failures are logged and surfaced through the
 * store error slot instead of being swallowed.
 */
export function useHostScheduleListener(): void {
  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      const { listen } = await import("@tauri-apps/api/event");
      if (disposed) return;
      unlisten = await listen<HostSchedule[]>(SCHEDULE_DUE_EVENT, (event) => {
        for (const plan of event.payload ?? []) {
          void (async () => {
            try {
              const store = useAppStore.getState();
              await runDueHostSchedule(plan, {
                workspace: store.workspace,
                newSession: (recipeId, handoff, targetBackendId) =>
                  store.newSession(recipeId, handoff, targetBackendId),
                send: (text) => store.send(text),
              });
            } catch (error) {
              const message = errorMessage(error);
              logError("host-schedule", error);
              useAppStore.setState({ error: message });
            }
          })();
        }
      });
    })();
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);
}
