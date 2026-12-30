import type { AppState, GetState, SetState } from "../store";

/** Identifies one prompt attempt so a stale turn cannot clear a newer one. */
export interface TurnToken {
  key: string;
  value: number;
}

export interface TurnRuntimeHost {
  get: GetState;
  set: SetState;
  backendScope: () => string;
  scopedKey: (sessionId: string, backendId?: string) => string;
}

/**
 * Owns per-session turn state (audit C4): active run ids, prompt generations,
 * the running set projected as `state.running`, pending steer messages and
 * failed sessions. The store keeps orchestration (watchdog, queue, snapshots)
 * and delegates the state transitions here so they can be tested in isolation.
 */
export class TurnRuntime {
  readonly activeRunBySession = new Map<string, string>();
  readonly promptGenerations = new Map<string, number>();
  readonly runningSessions = new Set<string>();
  readonly pendingSteerMessages = new Set<string>();
  readonly failedSessions = new Set<string>();

  constructor(private readonly host: TurnRuntimeHost) {}

  generation(key: string): number {
    return this.promptGenerations.get(key) ?? 0;
  }

  /** Starts a new prompt generation for the key (superseding older turns). */
  beginTurn(key: string): TurnToken {
    this.failedSessions.delete(key);
    const value = this.generation(key) + 1;
    this.promptGenerations.set(key, value);
    return { key, value };
  }

  /** Bumps the generation without starting a turn (cancel/regenerate). */
  bumpGeneration(key: string): void {
    this.promptGenerations.set(key, this.generation(key) + 1);
  }

  isStale(token: TurnToken | null): boolean {
    return token !== null && this.generation(token.key) !== token.value;
  }

  /** Drops the generation entry only when it still belongs to `token`. */
  finishGeneration(token: TurnToken): void {
    if (this.generation(token.key) === token.value) {
      this.promptGenerations.delete(token.key);
    }
  }

  markActive(key: string, runId: string): void {
    this.activeRunBySession.set(key, runId);
  }

  clearActive(key: string): void {
    this.activeRunBySession.delete(key);
  }

  markFailed(key: string): void {
    this.failedSessions.add(key);
  }

  /** Marks both the active run and the projected running set for the key. */
  markRunning(key: string): void {
    this.runningSessions.add(key);
  }

  endTurn(key: string): void {
    this.activeRunBySession.delete(key);
    this.runningSessions.delete(key);
  }

  /** Drops every per-session entry once the session itself is gone. */
  forgetSession(key: string): void {
    this.activeRunBySession.delete(key);
    this.promptGenerations.delete(key);
    this.runningSessions.delete(key);
    this.failedSessions.delete(key);
  }

  runningSessionIds(scope: string = this.host.backendScope()): string[] {
    const prefix = `${scope}:`;
    return [...this.runningSessions]
      .filter((key) => key.startsWith(prefix))
      .map((key) => key.slice(prefix.length))
      .sort();
  }

  /**
   * Removes every running/active entry for one backend and returns the session
   * ids whose projection changed (the store settles delegation and notifies
   * idle waiters for each).
   */
  clearBackendRunning(scope: string): string[] {
    const prefix = `${scope}:`;
    const sessionIds = [...this.runningSessions]
      .filter((key) => key.startsWith(prefix))
      .map((key) => key.slice(prefix.length));
    for (const sessionId of sessionIds) {
      const key = this.host.scopedKey(sessionId, scope);
      this.activeRunBySession.delete(key);
      this.runningSessions.delete(key);
    }
    for (const key of [...this.failedSessions]) {
      if (key.startsWith(prefix)) this.failedSessions.delete(key);
    }
    return sessionIds;
  }

  /** Projects the running set of the active backend into `state.running`. */
  syncRunning(): void {
    const running = this.runningSessionIds();
    const current = this.host.get().running;
    if (
      running.length !== current.length ||
      running.some((id, index) => id !== current[index])
    ) {
      this.host.set({ running });
    }
  }

  isIdleSession(
    sessionId: string,
    backendId: string = this.host.backendScope(),
  ): boolean {
    if (this.activeRunBySession.has(this.host.scopedKey(sessionId, backendId))) {
      return false;
    }
    if (
      backendId === this.host.backendScope() &&
      this.host.get().currentId === sessionId &&
      this.host.get().status === "streaming"
    ) {
      return false;
    }
    return true;
  }
}

export type TurnRuntimeState = Pick<AppState, "running">;
