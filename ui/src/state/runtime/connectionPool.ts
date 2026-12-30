import { isTauri } from "@tauri-apps/api/core";
import type { InitializeResponse } from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../../acp/connection";
import type { Bootstrap } from "../../bootstrap";
import { translate } from "../../i18n";
import { warmSnapshots } from "../../snapshots";
import {
  BUNDLED_BACKEND_ID,
  loadWorkspace,
  setActiveWorkspace,
} from "../../workspace";
import type { GetState, SetState } from "../store";

export interface ConnectionPoolHost {
  get: GetState;
  set: SetState;
  backendScope: () => string;
  /** Current reconnect/session action epoch; stale handshakes must not publish. */
  currentActionEpoch?: () => number;
  bootstrapProvider: () => Promise<Bootstrap>;
  connectionFactory: (boot?: Bootstrap) => Promise<AcpConnection>;
  rememberBackendScope: (boot: Bootstrap) => void;
  rememberBackendKind: (backendId: string, kind?: string) => void;
  storedSideSession: () => string | null;
  scopedKey: (sessionId: string, backendId?: string) => string;
  hiddenSessionIds: Set<string>;
  remoteWorkspacePath: () => string | null;
  bindConnectionHandlers: (conn: AcpConnection, scope: string) => void;
  cleanupStaleSideSession: (conn: AcpConnection, scope: string) => void;
  handleClosedConnection: (scope: string, conn: AcpConnection) => void;
  handleTransportClosed: (
    scope: string,
    conn: AcpConnection,
    rejectClosed: (error: Error) => void,
  ) => void;
}

const CONNECT_RETRY_DELAYS_MS = [250, 500, 1000, 2000, 3000, 5000];
// FR-004: the retry loop has one overall budget; each round dials once
// (the connection factory passes connectAttempts: 1), so the old
// 20-dials × 7-rounds multiplication no longer exists.
const CONNECT_RETRY_BUDGET_MS = 60_000;

/**
 * Per-backend connection pool (audit C4). Owns the pooled connections, the
 * in-flight dials, bootstrapped state, the close signal and the connect epoch
 * used to fence superseded attempts; `ensureActive`/`ensureFor` dial and bind
 * a connection, `discard`/`evictScope` retire one, `connectWithRetry` runs the
 * bounded initial handshake loop.
 */
export class ConnectionPool {
  readonly connections = new Map<string, AcpConnection>();
  readonly connectingByBackend = new Map<string, Promise<AcpConnection>>();
  private connectingPromise: Promise<AcpConnection> | null = null;
  private bootstrapValue: Bootstrap | null = null;
  private closedSignalValue: Promise<never> | null = null;
  private epochValue = 0;
  private readonly discarded = new WeakSet<AcpConnection>();
  private readonly flushers = new WeakMap<AcpConnection, () => void>();
  private readonly initPromises = new WeakMap<
    AcpConnection,
    Promise<InitializeResponse>
  >();
  private initRetryActive = false;

  constructor(private readonly host: ConnectionPoolHost) {}

  get epoch(): number {
    return this.epochValue;
  }

  set epoch(value: number) {
    this.epochValue = value;
  }

  get bootstrap(): Bootstrap | null {
    return this.bootstrapValue;
  }

  set bootstrap(value: Bootstrap | null) {
    this.bootstrapValue = value;
  }

  get closedSignal(): Promise<never> | null {
    return this.closedSignalValue;
  }

  set closedSignal(value: Promise<never> | null) {
    this.closedSignalValue = value;
  }

  get connecting(): Promise<AcpConnection> | null {
    return this.connectingPromise;
  }

  set connecting(value: Promise<AcpConnection> | null) {
    this.connectingPromise = value;
  }

  isDiscarded(conn: AcpConnection): boolean {
    return this.discarded.has(conn);
  }

  markDiscarded(conn: AcpConnection): void {
    this.discarded.add(conn);
  }

  setFlusher(conn: AcpConnection, flush: () => void): void {
    this.flushers.set(conn, flush);
  }

  flush(conn: AcpConnection): void {
    this.flushers.get(conn)?.();
  }

  /**
   * Runs the ACP handshake once per connection and publishes its result as
   * `backendInfo`. Every connection that reaches the UI — initial connect,
   * on-demand dial after a disconnect, or a pooled backend — must go through
   * here: goose gates elicitation, custom notifications and tool-label
   * enrichment on `initialize`, and `promptTransport()` reads the handshake.
   */
  ensureInitialized(conn: AcpConnection): Promise<InitializeResponse> {
    const existing = this.initPromises.get(conn);
    if (existing) return existing;
    const actionEpoch = this.host.currentActionEpoch?.();
    const pending = conn
      .initialize()
      .then((info) => {
        // A session switch / send / cancel while the handshake was in flight
        // supersedes this attempt: its backendInfo must not overwrite the newer
        // connection's state.
        if (
          actionEpoch === undefined ||
          this.host.currentActionEpoch?.() === actionEpoch
        ) {
          this.host.set({ backendInfo: info });
        }
        return info;
      })
      .catch((error) => {
        if (this.initPromises.get(conn) === pending) {
          this.initPromises.delete(conn);
        }
        throw error;
      });
    this.initPromises.set(conn, pending);
    return pending;
  }

  activeConnection(): AcpConnection | null {
    return this.connections.get(this.host.backendScope()) ?? null;
  }

  forget(conn: AcpConnection): void {
    for (const [scope, existing] of this.connections) {
      if (existing === conn) this.connections.delete(scope);
    }
  }

  /** Drops one scope's connection (flushing its batcher) and closes it. */
  evictScope(scope: string): AcpConnection | null {
    const stale = this.connections.get(scope) ?? null;
    if (stale) {
      this.flush(stale);
      this.markDiscarded(stale);
      this.connections.delete(scope);
      this.connectingByBackend.delete(scope);
      try {
        stale.close();
      } catch {
        // The socket may already be closed by the sidecar restart.
      }
    }
    this.connectingPromise = null;
    this.closedSignalValue = null;
    return stale;
  }

  /**
   * The connection for the backend the UI is bound to (single active in P0).
   * `ensureActive` dials it on demand and reuses an in-flight dial.
   */
  async ensureActive(): Promise<AcpConnection> {
    const { host } = this;
    const active = this.activeConnection();
    if (active) return active;
    if (!this.connectingPromise) {
      const epoch = this.epochValue;
      this.connectingPromise = (async () => {
        const resolved = await host.bootstrapProvider();
        if (epoch !== this.epochValue) {
          throw new Error(translate("后端已切换，连接已取消"));
        }
        this.bootstrapValue = resolved;
        host.rememberBackendScope(resolved);
        const scope = resolved.backendId || BUNDLED_BACKEND_ID;
        host.rememberBackendKind(scope, resolved.backendKind);
        const staleSide = host.storedSideSession();
        if (staleSide) {
          host.hiddenSessionIds.add(host.scopedKey(staleSide, scope));
        }
        const pooled = this.connections.get(scope);
        if (pooled) return pooled;
        if (resolved.readOnly) host.set({ readOnly: true });
        const effectiveScope = resolved.workspaceScope || "local";
        // `workspaceScope` is derived on the Rust side by the single predicate
        // `workspace_scope::remote_scope_declared`, so it is authoritative (F-9)
        // — but it must never be applied on its own. The remote path is runtime
        // state (`remoteWorkspacePath`), never inferred from a path shape.
        const remotePath = host.remoteWorkspacePath();
        const staleRemotePath =
          effectiveScope === "local" &&
          !!remotePath &&
          host.get().workspace === remotePath;
        host.set({ workspaceScope: effectiveScope });
        if (staleRemotePath || !host.get().workspace) {
          const workspace = loadWorkspace(
            resolved.cwd,
            resolved.backendId || BUNDLED_BACKEND_ID,
            effectiveScope,
          );
          host.set({ workspace });
          if (isTauri()) {
            await setActiveWorkspace(
              effectiveScope === "local" ? workspace : null,
            );
          }
          void warmSnapshots(workspace);
          if (isTauri()) void host.get().refreshWorkspaceTrust();
        }
        const conn = await host.connectionFactory();
        if (epoch !== this.epochValue) {
          // The reset owns this epoch's connection; close ours without touching
          // the newer `connecting` promise, and fail the abandoned attempt.
          this.discarded.add(conn);
          try {
            conn.close();
          } catch {
            // The socket may already be closed.
          }
          throw new Error(translate("后端已切换，连接已取消"));
        }
        let rejectClosed: ((error: Error) => void) | null = null;
        const closed = new Promise<never>((_, reject) => {
          rejectClosed = reject;
        });
        closed.catch(() => {});
        this.closedSignalValue = closed;
        host.bindConnectionHandlers(conn, scope);
        conn.onClosed(() => {
          if (this.discarded.has(conn) || this.initRetryActive) return;
          if (this.connections.get(scope) !== conn) return;
          host.handleTransportClosed(scope, conn, (error) => {
            rejectClosed?.(error);
          });
        });
        this.connections.set(scope, conn);
        try {
          await this.ensureInitialized(conn);
        } catch (error) {
          // A handshake failure owns this connection: make sure the close
          // handler ignores it and the pool does not keep an uninitialized one.
          this.markDiscarded(conn);
          this.connections.delete(scope);
          try {
            conn.close();
          } catch {
            // The socket may already be closed.
          }
          throw error;
        }
        if (epoch !== this.epochValue) {
          this.markDiscarded(conn);
          this.connections.delete(scope);
          try {
            conn.close();
          } catch {
            // The socket may already be closed.
          }
          throw new Error(translate("后端已切换，连接已取消"));
        }
        void host.cleanupStaleSideSession(conn, scope);
        return conn;
      })().catch((error) => {
        if (epoch === this.epochValue) this.connectingPromise = null;
        throw error;
      });
    }
    return this.connectingPromise;
  }

  /**
   * Returns a connection for any backend in the pool. The active backend keeps
   * using `ensureActive`; other backends lazily start their own runtime via
   * `backend_runtime_ensure` and dial its distinct loopback bridge/ticket.
   */
  async ensureFor(backendId: string): Promise<AcpConnection> {
    const { host } = this;
    if (!backendId || backendId === host.backendScope()) {
      return this.ensureActive();
    }
    const existing = this.connections.get(backendId);
    if (existing) return existing;
    const inflight = this.connectingByBackend.get(backendId);
    if (inflight) return inflight;
    if (!isTauri()) {
      throw new Error(
        translate("当前环境缺少桌面端进程启动能力，无法启动该后端"),
      );
    }
    let task: Promise<AcpConnection>;
    task = (async () => {
      const core = await import("@tauri-apps/api/core");
      const boot = await core.invoke<Bootstrap | null>("backend_runtime_ensure", {
        profileId: backendId,
      });
      if (!boot || typeof boot !== "object" || !boot.acpUrl) {
        throw new Error(
          translate(
            "后端运行时未就绪：无法启动该后端或缺少 ACP 桥地址，请检查后端命令与安装状态",
          ),
        );
      }
      host.rememberBackendKind(backendId, boot.backendKind);
      const conn = await host.connectionFactory(boot);
      try {
        await conn.initialize();
      } catch (error) {
        conn.close();
        throw error;
      }
      host.bindConnectionHandlers(conn, backendId);
      conn.onClosed(() => {
        if (this.connections.get(backendId) !== conn) return;
        host.handleClosedConnection(backendId, conn);
      });
      this.connections.set(backendId, conn);
      return conn;
    })().finally(() => {
      if (this.connectingByBackend.get(backendId) === task) {
        this.connectingByBackend.delete(backendId);
      }
    });
    this.connectingByBackend.set(backendId, task);
    return task;
  }

  /** Tears a connection down and forgets it (reset, retry, provider reload). */
  discard(conn: AcpConnection): void {
    this.flush(conn);
    this.discarded.add(conn);
    this.forget(conn);
    this.connectingPromise = null;
    this.closedSignalValue = null;
    try {
      conn.close();
    } catch {
      // The socket may already be closed.
    }
  }

  /**
   * Initial connect loop: dials and initializes within one overall budget,
   * discarding failed attempts and stopping once a reset owns the epoch.
   */
  async connectWithRetry(): Promise<{
    conn: AcpConnection;
    info: InitializeResponse;
  }> {
    this.initRetryActive = true;
    const epoch = this.epochValue;
    const startedAt = Date.now();
    try {
      let lastError: unknown = null;
      for (
        let attempt = 0;
        attempt <= CONNECT_RETRY_DELAYS_MS.length;
        attempt += 1
      ) {
        let conn: AcpConnection | null = null;
        try {
          conn = await this.ensureActive();
          const info = await this.ensureInitialized(conn);
          return { conn, info };
        } catch (error) {
          lastError = error;
          // A reset owns the retry now; do not redial the abandoned backend.
          if (epoch !== this.epochValue) break;
          if (conn) this.discard(conn);
          if (attempt === CONNECT_RETRY_DELAYS_MS.length) break;
          const delay = CONNECT_RETRY_DELAYS_MS[attempt];
          if (Date.now() + delay - startedAt > CONNECT_RETRY_BUDGET_MS) break;
          await new Promise((resolve) => setTimeout(resolve, delay));
        }
      }
      throw lastError instanceof Error
        ? lastError
        : new Error("websocket error");
    } finally {
      this.initRetryActive = false;
    }
  }
}
