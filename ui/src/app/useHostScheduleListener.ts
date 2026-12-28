import { useEffect } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { errorMessage } from "../errors";
import { translate } from "../i18n";
import { logError } from "../log";
import {
  confirmHostScheduleRun,
  releaseHostScheduleRun,
  runDueHostSchedule,
  type HostSchedule,
} from "../hostSchedules";
import { useAppStore } from "../state/store";

const SCHEDULE_DUE_EVENT = "host-schedule-due";

/** Plans from an older host may not carry a claim id; skip ledger calls then. */
function hasClaim(plan: HostSchedule): plan is HostSchedule & { claimId: string } {
  return typeof plan.claimId === "string" && plan.claimId.length > 0;
}

async function confirmRun(plan: HostSchedule & { claimId: string }): Promise<void> {
  try {
    const confirmed = await confirmHostScheduleRun(plan.id, plan.claimId);
    if (!confirmed) {
      logError(
        "host-schedule",
        new Error(
          translate("计划 “{name}” 的认领已失效，本次执行未记账", {
            name: plan.name,
          }),
        ),
      );
    }
  } catch (error) {
    logError("host-schedule", error);
  }
}

async function releaseRun(plan: HostSchedule & { claimId: string }): Promise<void> {
  try {
    const released = await releaseHostScheduleRun(plan.id, plan.claimId);
    if (!released) {
      logError(
        "host-schedule",
        new Error(
          translate("计划 “{name}” 的认领已失效，无法释放", {
            name: plan.name,
          }),
        ),
      );
    }
  } catch (error) {
    logError("host-schedule", error);
  }
}

/**
 * Executes plans claimed by the Host scheduler: open a session on the plan's
 * backend and send its prompt, then confirm the claim on success or release it
 * on failure so the next tick retries. Failures are logged and surfaced through
 * the store error slot instead of being swallowed.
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
              if (hasClaim(plan)) {
                await releaseRun(plan);
              }
              const message = errorMessage(error);
              logError("host-schedule", error);
              useAppStore.setState({ error: message });
              return;
            }
            if (hasClaim(plan)) {
              await confirmRun(plan);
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
