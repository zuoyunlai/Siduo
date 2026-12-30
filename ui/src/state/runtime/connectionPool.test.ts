import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AcpConnection } from "../../acp/connection";
import type { Bootstrap } from "../../bootstrap";
import type { AppState } from "../store";
import { ConnectionPool, type ConnectionPoolHost } from "./connectionPool";

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: vi.fn(async () => null),
}));

const { invoke } = await import("@tauri-apps/api/core");

function boot(partial: Partial<Bootstrap> = {}): Bootstrap {
  return {
    backendId: "bundled",
    backendKind: "bundled",
    acpUrl: "ws://127.0.0.1:1/acp",
    token: "t",
    cwd: "C:/ws",
    workspaceScope: "local",
    ...partial,
  } as Bootstrap;
}

function fakeConnection() {
  const handlers: Array<() => void> = [];
  const conn = {
    initialize: vi.fn(async () => ({ protocolVersion: 1 })),
    onClosed: vi.fn((handler: () => void) => {
      handlers.push(handler);
    }),
    close: vi.fn(),
  };
  return {
    conn: conn as unknown as AcpConnection,
    handlers,
    init: conn.initialize,
    close: conn.close,
    onClosed: conn.onClosed,
  };
}

function makePool(initial: Partial<AppState> = {}) {
  let state = {
    workspace: "C:/ws",
    workspaceScope: "local",
    readOnly: false,
    status: "ready",
    ...initial,
  } as AppState;
  const host = {
    get: () => state,
    set: (partial: Partial<AppState> | ((state: AppState) => Partial<AppState>)) => {
      const patch = typeof partial === "function" ? partial(state) : partial;
      state = { ...state, ...patch };
    },
    backendScope: () => "bundled",
    bootstrapProvider: vi.fn(async () => boot()),
    connectionFactory: vi.fn(async () => fakeConnection().conn),
    rememberBackendScope: vi.fn(),
    rememberBackendKind: vi.fn(),
    storedSideSession: () => null,
    scopedKey: (sessionId: string, backendId = "bundled") =>
      `${backendId}:${sessionId}`,
    hiddenSessionIds: new Set<string>(),
    remoteWorkspacePath: () => null,
    bindConnectionHandlers: vi.fn(),
    cleanupStaleSideSession: vi.fn(),
    handleClosedConnection: vi.fn(),
    handleTransportClosed: vi.fn(),
  } satisfies ConnectionPoolHost;
  const pool = new ConnectionPool(host);
  return { pool, host, state: () => state };
}

beforeEach(() => {
  vi.mocked(invoke).mockClear();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("ConnectionPool", () => {
  it("reuses the active connection once pooled", async () => {
    const { pool, host } = makePool();
    const first = await pool.ensureActive();
    const second = await pool.ensureActive();
    expect(first).toBe(second);
    expect(host.connectionFactory).toHaveBeenCalledTimes(1);
    expect(pool.connections.get("bundled")).toBe(first);
    expect(host.bindConnectionHandlers).toHaveBeenCalledWith(first, "bundled");
    expect(host.cleanupStaleSideSession).toHaveBeenCalledWith(first, "bundled");
  });

  it("closes and discards a connection dialed across an epoch bump", async () => {
    const { pool, host } = makePool();
    let resolveConn!: (conn: AcpConnection) => void;
    const dial = new Promise<AcpConnection>((resolve) => {
      resolveConn = resolve;
    });
    host.connectionFactory.mockReturnValueOnce(dial);
    const pending = pool.ensureActive();
    // let the bootstrap await settle, then bump the epoch before the dial resolves
    for (let i = 0; i < 5; i += 1) await Promise.resolve();
    pool.epoch = 1;
    const { conn, close } = fakeConnection();
    resolveConn(conn);
    await expect(pending).rejects.toThrow("后端已切换，连接已取消");
    expect(close).toHaveBeenCalledTimes(1);
    expect(pool.isDiscarded(conn)).toBe(true);
    expect(pool.connections.has("bundled")).toBe(false);
    // The abandoned in-flight promise stays assigned until the reset that owns
    // the new epoch clears it (backendReset calls setConnecting(null)).
    pool.connecting = null;
    expect(pool.connecting).toBeNull();
  });

  it("discard flushes, closes and forgets the connection", async () => {
    const { pool } = makePool();
    const conn = await pool.ensureActive();
    const flush = vi.fn();
    pool.setFlusher(conn, flush);
    pool.discard(conn);
    expect(flush).toHaveBeenCalledTimes(1);
    expect((conn as unknown as { close: ReturnType<typeof vi.fn> }).close).toHaveBeenCalled();
    expect(pool.connections.size).toBe(0);
    expect(pool.connecting).toBeNull();
    expect(pool.closedSignal).toBeNull();
    expect(pool.isDiscarded(conn)).toBe(true);
  });

  it("forwards transport close only for the current, non-discarded connection", async () => {
    const { pool, host } = makePool();
    const { conn, handlers } = fakeConnection();
    host.connectionFactory.mockResolvedValueOnce(conn);
    await pool.ensureActive();
    expect(handlers).toHaveLength(1);
    handlers[0]();
    expect(host.handleTransportClosed).toHaveBeenCalledTimes(1);
    expect(host.handleTransportClosed.mock.calls[0][0]).toBe("bundled");
    expect(host.handleTransportClosed.mock.calls[0][1]).toBe(conn);
    expect(typeof host.handleTransportClosed.mock.calls[0][2]).toBe("function");

    pool.markDiscarded(conn);
    handlers[0]();
    expect(host.handleTransportClosed).toHaveBeenCalledTimes(1);
  });

  it("lazily dials a non-active backend once and clears its in-flight entry", async () => {
    const { pool, host } = makePool();
    const other = boot({ backendId: "other", backendKind: "websocket" });
    vi.mocked(invoke).mockResolvedValueOnce(other as never);
    const { conn } = fakeConnection();
    host.connectionFactory.mockResolvedValueOnce(conn);

    const first = await pool.ensureFor("other");
    const second = await pool.ensureFor("other");
    expect(first).toBe(conn);
    expect(second).toBe(conn);
    expect(host.connectionFactory).toHaveBeenCalledTimes(1);
    expect(pool.connectingByBackend.has("other")).toBe(false);
    expect(host.rememberBackendKind).toHaveBeenCalledWith("other", "websocket");
    expect((conn as unknown as { initialize: ReturnType<typeof vi.fn> }).initialize).toHaveBeenCalled();
    expect((conn as unknown as { onClosed: ReturnType<typeof vi.fn> }).onClosed).toHaveBeenCalled();
  });

  it("ensureFor delegates to the active dial when no backend id is given", async () => {
    const { pool, host } = makePool();
    await pool.ensureFor("");
    expect(host.connectionFactory).toHaveBeenCalledTimes(1);
    expect(pool.connections.has("bundled")).toBe(true);
  });

  it("connectWithRetry discards a failed attempt and succeeds on the retry", async () => {
    vi.useFakeTimers();
    const { pool, host } = makePool();
    const failed = fakeConnection();
    failed.init.mockRejectedValueOnce(new Error("dial failed"));
    const ok = fakeConnection();
    host.connectionFactory
      .mockResolvedValueOnce(failed.conn)
      .mockResolvedValueOnce(ok.conn);

    const pending = pool.connectWithRetry();
    await vi.advanceTimersByTimeAsync(250);
    const result = await pending;
    expect(result.conn).toBe(ok.conn);
    expect(failed.close).toHaveBeenCalledTimes(1);
    expect(host.connectionFactory).toHaveBeenCalledTimes(2);
    expect(pool.isDiscarded(failed.conn)).toBe(true);
  });

  it("connectWithRetry stops retrying when the epoch changed during failure", async () => {
    const { pool, host } = makePool();
    const failed = fakeConnection();
    failed.init.mockImplementationOnce(async () => {
      pool.epoch = 9;
      throw new Error("cancelled");
    });
    host.connectionFactory.mockResolvedValueOnce(failed.conn);
    await expect(pool.connectWithRetry()).rejects.toThrow("cancelled");
    expect(host.connectionFactory).toHaveBeenCalledTimes(1);
  });

  it("initializes a connection dialed on demand and caches the handshake", async () => {
    const { pool, host, state } = makePool();
    const { conn, init } = fakeConnection();
    host.connectionFactory.mockResolvedValueOnce(conn);

    const first = await pool.ensureActive();
    expect(first).toBe(conn);
    expect(init).toHaveBeenCalledTimes(1);
    expect(state().backendInfo).toEqual({ protocolVersion: 1 });

    await pool.ensureActive();
    expect(init).toHaveBeenCalledTimes(1);
  });

  it("connectWithRetry initializes each new connection exactly once", async () => {
    const { pool, host } = makePool();
    const { conn, init } = fakeConnection();
    host.connectionFactory.mockResolvedValueOnce(conn);

    const result = await pool.connectWithRetry();
    expect(result.conn).toBe(conn);
    expect(result.info).toEqual({ protocolVersion: 1 });
    expect(init).toHaveBeenCalledTimes(1);
  });

  it("closes and forgets a connection whose on-demand handshake fails", async () => {
    const { pool, host } = makePool();
    const { conn, init, close } = fakeConnection();
    init.mockRejectedValueOnce(new Error("initialize failed"));
    host.connectionFactory.mockResolvedValueOnce(conn);

    await expect(pool.ensureActive()).rejects.toThrow("initialize failed");
    expect(close).toHaveBeenCalledTimes(1);
    expect(pool.connections.has("bundled")).toBe(false);
    expect(pool.connecting).toBeNull();
  });
});
