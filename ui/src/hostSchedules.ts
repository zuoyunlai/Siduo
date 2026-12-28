import { invoke, isTauri } from "@tauri-apps/api/core";
import { translate } from "./i18n";
import type { ThreadHandoff } from "./threads";

export type HostScheduleKind =
  | { type: "interval"; minutes: number }
  | { type: "daily"; time: string };

export interface HostSchedule {
  id: string;
  name: string;
  prompt: string;
  workspace: string;
  backendId?: string | null;
  kind: HostScheduleKind;
  paused: boolean;
  createdAt: number;
  lastRunAt?: number | null;
  lastRunDay?: string | null;
  claimId?: string | null;
  claimedAt?: number | null;
}

export interface SavedHostSchedule {
  id: string;
  message: string;
}

/** Host schedules live in the Tauri process; browser builds cannot reach them. */
export function hostSchedulesAvailable(): boolean {
  return typeof isTauri === "function" && isTauri();
}

export function schedulesPageDisabled(
  capability: "off" | "on" | "unknown",
  hostAvailable: boolean,
): boolean {
  return capability === "off" && !hostAvailable;
}

export async function listHostSchedules(): Promise<HostSchedule[]> {
  return invoke<HostSchedule[]>("host_schedule_list");
}

export async function saveHostSchedule(input: {
  name: string;
  prompt: string;
  workspace: string;
  backendId?: string | null;
  kind: HostScheduleKind;
  id?: string | null;
}): Promise<SavedHostSchedule> {
  return invoke<SavedHostSchedule>("host_schedule_save", {
    name: input.name,
    prompt: input.prompt,
    workspace: input.workspace,
    backendId: input.backendId ?? null,
    kind: input.kind,
    id: input.id ?? null,
  });
}

export async function deleteHostSchedule(id: string): Promise<boolean> {
  return invoke<boolean>("host_schedule_delete", { id });
}

export async function setHostSchedulePaused(
  id: string,
  paused: boolean,
): Promise<void> {
  await invoke("host_schedule_set_paused", { id, paused });
}

export async function runHostScheduleNow(id: string): Promise<HostSchedule> {
  return invoke<HostSchedule>("host_schedule_run_now", { id });
}

/**
 * Commits a successful run for the claim that triggered it, advancing the run
 * markers. Returns false when the claim was already superseded or expired.
 */
export async function confirmHostScheduleRun(
  id: string,
  claimId: string,
): Promise<boolean> {
  return invoke<boolean>("host_schedule_confirm_run", { id, claimId });
}

/**
 * Drops a failed run's claim without advancing run markers so the next tick
 * retries. Returns false when the claim was already superseded or expired.
 */
export async function releaseHostScheduleRun(
  id: string,
  claimId: string,
): Promise<boolean> {
  return invoke<boolean>("host_schedule_release_run", { id, claimId });
}

export function describeHostScheduleKind(
  kind: HostScheduleKind,
  t: (key: string, vars?: Record<string, string | number>) => string,
): string {
  if (kind.type === "interval") {
    return t("每 {minutes} 分钟", { minutes: kind.minutes });
  }
  return t("每天 {time}", { time: kind.time });
}

export interface HostScheduleRunnerDeps {
  workspace: string | null;
  newSession: (
    recipeId?: string,
    handoff?: ThreadHandoff,
    targetBackendId?: string,
  ) => Promise<unknown>;
  send: (text: string) => Promise<void>;
}

/**
 * Executes one claimed plan: open a new session on the plan's backend and send
 * its prompt as a user message. Throws (so callers can surface the error) when
 * the plan targets a different workspace or session creation fails.
 */
export async function runDueHostSchedule(
  plan: HostSchedule,
  deps: HostScheduleRunnerDeps,
): Promise<void> {
  if (deps.workspace && plan.workspace && deps.workspace !== plan.workspace) {
    throw new Error(
      translate(
        "计划 “{name}” 的工作区与当前工作区不同，请切换到该工作区后执行",
        { name: plan.name },
      ),
    );
  }
  await deps.newSession(undefined, undefined, plan.backendId ?? undefined);
  await deps.send(plan.prompt);
}
