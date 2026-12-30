import type { InitializeResponse, McpServer } from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../../acp/connection";
import { interruptedMarker } from "../../acp/transcript";
import type { Bootstrap } from "../../bootstrap";
import { errorMessage } from "../../errors";
import { translate } from "../../i18n";
import type { SessionSnapshot } from "../sessionSnapshots";
import type { GetState, SetState } from "../store";

export interface ReconnectHost {
  get: GetState;
  set: SetState;
  backendScope: () => string;
  connectEpoch: () => number;
  bootstrapProvider: () => Promise<Bootstrap>;
  ensureConnection: () => Promise<AcpConnection>;
  ensureInitialized: (conn: AcpConnection) => Promise<InitializeResponse>;
  evictScope: (scope: string) => AcpConnection | null;
  flushConnection: (conn: AcpConnection) => void;
  persistLoadedSession?: (loaded: {
    modes?: unknown;
    configOptions?: unknown;
  }) => void;
  loadSessions: (conn: AcpConnection, epoch: number) => Promise<void>;
  scopedKey: (sessionId: string, backendId?: string) => string;
  sessionRestoreMethod: () => "load" | "resume";
  cwdForSession: (sessionId: string) => string;
  resolveMcpServers: (
    backendId?: string,
    workspaceId?: string,
  ) => Promise<McpServer[]>;
  snapshotFor: (sessionId: string) => SessionSnapshot | undefined;
  threadIdFor: (sessionId: string) => string;
  drainQueue: (sessionId: string) => Promise<void>;
  isLoadingSession: (key: string) => boolean;
}

const RECONNECT_DELAYS_MS = [1000, 3000, 6000, 12000, 20000];

function externalBackendKind(kind?: string): boolean {
  return kind === "stdio" || kind === "websocket" || kind === "ssh";
}

/**
 * Owns reconnect scheduling and backend restart state (audit C4): the timer,
 * attempt counter, restart-attempted and interrupted flags, the reconnect
 * action epoch and the last known backend scope; `schedule` re-dials, reloads
 * sessions and restores the active session view, `cancel` clears everything.
 */
export class ReconnectController {
  private timer: ReturnType<typeof setTimeout> | null = null;
  private attempt = 0;
  private restartAttempted = false;
  private interrupted = false;
  private actionEpochValue = 0;
  private lastScope: { kind?: string; generation?: number } | null = null;

  constructor(private readonly host: ReconnectHost) {}

  get actionEpoch(): number {
    return this.actionEpochValue;
  }

  rememberScope(resolved: Bootstrap): void {
    this.lastScope = {
      kind: resolved.backendKind,
      generation: resolved.generation,
    };
  }

  /** The backend the next reconnect attempt is talking to. */
  async reconnectScope(): Promise<{ kind?: string; generation?: number }> {
    try {
      const boot = await this.host.bootstrapProvider();
      this.rememberScope(boot);
      return { kind: boot.backendKind, generation: boot.generation };
    } catch {
      // Fail closed: keep the last known scope, so a read failure can never turn
      // an external backend into a bundled one and restart it behind the user.
      return this.lastScope ?? {};
    }
  }

  markInterrupted(): void {
    this.interrupted = true;
  }

  cancel(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    this.attempt = 0;
    this.restartAttempted = false;
    this.actionEpochValue += 1;
    this.interrupted = false;
  }

  schedule(): void {
    const host = this.host;
    if (this.timer !== null) return;
    if (this.attempt >= RECONNECT_DELAYS_MS.length) {
      host.set({ status: "error", error: translate("连接已断开，请重连") });
      return;
    }
    const delay =
      RECONNECT_DELAYS_MS[Math.min(this.attempt, RECONNECT_DELAYS_MS.length - 1)];
    host.set({ status: "connecting", error: null });
    this.timer = setTimeout(() => {
      this.timer = null;
      const epoch = this.actionEpochValue;
      const sessionEpoch = host.connectEpoch();
      void (async () => {
        // Captured before dialing: the failure path must know whether the
        // backend this attempt targets is the bundled one.
        const attemptScope = await this.reconnectScope();
        let conn: AcpConnection;
        let info: InitializeResponse;
        try {
          conn = await host.ensureConnection();
          info = await host.ensureInitialized(conn);
        } catch {
          if (epoch !== this.actionEpochValue) return;
          // Only connection-level failures restart the shared backend. A
          // failing session reload below must not, or a deleted workspace or
          // stale session would kill and respawn the sidecar forever.
          this.attempt += 1;
          // An external backend is never restarted behind the user's back
          // (FR-015): it keeps redialing its own upstream and surfaces `error`
          // once the delays are exhausted.
          if (!this.restartAttempted && !externalBackendKind(attemptScope.kind)) {
            this.restartAttempted = true;
            await this.tryRestartBackend();
          }
          this.schedule();
          return;
        }

        // A send or session switch happened while connecting; it owns the
        // connection now, so do not reload over it or reset its status.
        if (epoch !== this.actionEpochValue) return;

        // TECH.md:107: a reconnect that landed after the backend was replaced
        // belongs to the old one. Additive to the epoch guards above; without a
        // generation on either side the check is a no-op.
        const currentScope = await this.reconnectScope();
        if (
          typeof attemptScope.generation === "number" &&
          typeof currentScope.generation === "number" &&
          attemptScope.generation !== currentScope.generation
        ) {
          return;
        }

        this.attempt = 0;
        this.restartAttempted = false;
        host.set({ status: "ready", error: null, backendInfo: info });

        await host.loadSessions(conn, sessionEpoch);
        if (epoch !== this.actionEpochValue) return;
        const currentId = host.get().currentId;
        if (!currentId) return;
        if (!host.isLoadingSession(host.scopedKey(currentId))) {
          try {
            const useResume =
              host.sessionRestoreMethod() === "resume" &&
              typeof conn.resumeSession === "function";
            // A resumed session has no history replay; keep the live view
            // instead of clearing it (acp-session-resume FR-003/FR-006).
            if (!useResume) host.set({ items: [] });
            const loaded = useResume
              ? await conn.resumeSession!(
                  currentId,
                  host.cwdForSession(currentId),
                  await host.resolveMcpServers(
                    undefined,
                    host.cwdForSession(currentId),
                  ),
                  host.threadIdFor(currentId),
                )
              : await conn.loadSession(
                  currentId,
                  host.cwdForSession(currentId),
                  await host.resolveMcpServers(
                    undefined,
                    host.cwdForSession(currentId),
                  ),
                  host.threadIdFor(currentId),
                );
            // Replay chunks may still be inside a batching window; flush
            // before the interrupted check below reads `items`.
            host.flushConnection(conn);
            if (loaded && typeof loaded === "object") {
              const result = loaded as {
                modes?: unknown;
                configOptions?: unknown;
              };
              if (result.modes) host.set({ modes: result.modes });
              if (Array.isArray(result.configOptions)) {
                host.set({ configOptions: result.configOptions });
              }
              host.persistLoadedSession?.(result);
            }
          } catch (error) {
            host.set({ error: errorMessage(error) });
            // Audit C3: `items` was cleared before the load; a failed reload
            // must not leave an empty chat with only a banner. Restore the
            // snapshot the user left behind.
            const snapshot = host.snapshotFor(currentId);
            if (
              host.get().currentId === currentId &&
              host.get().items.length === 0 &&
              snapshot &&
              snapshot.items.length > 0
            ) {
              host.set({ items: [...snapshot.items] });
            }
          }
          if (host.get().currentId === currentId && host.get().status !== "streaming") {
            const marker = interruptedMarker(host.get().items);
            if (marker) {
              host.set((state) => ({ items: [...state.items, marker] }));
            }
          }
        }
        if (this.interrupted) {
          this.interrupted = false;
          host.set({
            notice: translate("上一轮回复因连接中断而停止"),
          });
        }
        if (host.get().currentId === currentId) {
          setTimeout(() => {
            void host.drainQueue(currentId);
          }, 0);
        }
      })();
    }, delay);
  }

  private async tryRestartBackend(): Promise<boolean> {
    try {
      const core = await import("@tauri-apps/api/core");
      if (!core.isTauri()) return false;
      await core.invoke("restart_backend");
      return true;
    } catch {
      return false;
    }
  }

  /** Re-dials the active backend after a provider configuration change. */
  async softReconnectAfterRestart(): Promise<void> {
    const host = this.host;
    this.cancel();
    host.evictScope(host.backendScope());
    const epoch = host.connectEpoch();
    host.set({ status: "connecting", error: null });
    try {
      const conn = await host.ensureConnection();
      const info = await host.ensureInitialized(conn);
      if (epoch !== host.connectEpoch()) return;
      host.set({ status: "ready", error: null, backendInfo: info });
      await host.loadSessions(conn, epoch);
      if (epoch !== host.connectEpoch()) return;
      const currentId = host.get().currentId;
      if (currentId) await host.get().openSession(currentId);
    } catch (error) {
      if (epoch !== host.connectEpoch()) return;
      const message = errorMessage(error);
      host.set({ status: "error", error: message });
      throw error;
    }
  }
}
