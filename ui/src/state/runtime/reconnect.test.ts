import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import type { AcpConnection } from "../../acp/connection";
import type { Bootstrap } from "../../bootstrap";
import type { AppState } from "../store";
import { ReconnectController, type ReconnectHost } from "./reconnect";

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: vi.fn(async () => undefined),
}));

function boot(partial: Partial<Bootstrap> = {}): Bootstrap {
  return {
    backendId: "bundled",
    backendKind: "bundled",
    acpUrl: "ws://127.0.0.1:1/acp",
    token: "t",
    cwd: "C:/ws",
    ...partial,
  } as Bootstrap;
}

function fakeConnection(overrides: Record<string, unknown> = {}) {
  const conn = {
    initialize: vi.fn(async () => ({ protocolVersion: 1 })),
    loadSession: vi.fn(async () => ({})),
    resumeSession: undefined as undefined | ReturnType<typeof vi.fn>,
    ...overrides,
  };
  return {
    conn: conn as unknown as AcpConnection,
    initialize: conn.initialize as ReturnType<typeof vi.fn>,
    loadSession: conn.loadSession as ReturnType<typeof vi.fn>,
  };
}

function makeController(initial: Partial<AppState> = {}) {
  let state = {
    status: "connecting" as AppState["status"],
    error: null as string | null,
    notice: null as string | null,
    backendInfo: null as AppState["backendInfo"],
    items: [],
    currentId: null as string | null,
    ...initial,
  } as AppState;
  let epoch = 0;
  let restoreMethod: "load" | "resume" = "load";
  const host = {
    get: () => state,
    set: (partial: Partial<AppState> | ((state: AppState) => Partial<AppState>)) => {
      const patch = typeof partial === "function" ? partial(state) : partial;
      state = { ...state, ...patch };
    },
    backendScope: () => "bundled",
    connectEpoch: () => epoch,
    bootstrapProvider: vi.fn(async () => boot()),
    ensureConnection: vi.fn(async () => fakeConnection().conn),
    ensureInitialized: vi.fn(async (conn: AcpConnection) => conn.initialize()),
    evictScope: vi.fn(() => null),
    flushConnection: vi.fn(),
    loadSessions: vi.fn(async () => undefined),
    scopedKey: (sessionId: string, backendId = "bundled") =>
      `${backendId}:${sessionId}`,
    sessionRestoreMethod: () => restoreMethod,
    cwdForSession: () => "C:/ws",
    resolveMcpServers: vi.fn(async () => []),
    snapshotFor: vi.fn(() => undefined),
    threadIdFor: (sessionId: string) => `t-${sessionId}`,
    drainQueue: vi.fn(async () => undefined),
    isLoadingSession: () => false,
  } satisfies ReconnectHost;
  const controller = new ReconnectController(host);
  return {
    controller,
    host,
    state: () => state,
    setEpoch: (value: number) => {
      epoch = value;
    },
    setRestoreMethod: (value: "load" | "resume") => {
      restoreMethod = value;
    },
    openSession: vi.fn(),
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(invoke).mockClear();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("ReconnectController", () => {
  it("re-dials, reloads sessions and restores the current session view", async () => {
    const { controller, host, state } = makeController({
      status: "streaming",
      currentId: "s1",
    });
    const { conn, loadSession } = fakeConnection();
    host.ensureConnection.mockResolvedValueOnce(conn);

    controller.schedule();
    expect(state().status).toBe("connecting");
    await vi.advanceTimersByTimeAsync(1000);
    await vi.runOnlyPendingTimersAsync();

    expect(host.ensureConnection).toHaveBeenCalledTimes(1);
    expect(host.loadSessions).toHaveBeenCalledWith(conn, 0);
    expect(loadSession).toHaveBeenCalledWith("s1", "C:/ws", [], "t-s1");
    expect(state().status).toBe("ready");
    expect(host.drainQueue).toHaveBeenCalledWith("s1");
  });

  it("applies modes and config options returned by the reconnect reload", async () => {
    const { controller, host, state } = makeController({
      status: "streaming",
      currentId: "s1",
    });
    const modes = {
      currentModeId: "approve",
      availableModes: [{ id: "approve", name: "Approve" }],
    };
    const configOptions = [{ id: "model", currentValue: "b" }];
    const { conn } = fakeConnection({
      loadSession: vi.fn(async () => ({ modes, configOptions })),
    });
    host.ensureConnection.mockResolvedValueOnce(conn);

    controller.schedule();
    await vi.advanceTimersByTimeAsync(1000);
    await vi.advanceTimersByTimeAsync(0);

    expect(state().modes).toEqual(modes);
    expect(state().configOptions).toEqual(configOptions);
  });

  it("restores via resume when the backend has no load replay", async () => {
    const { controller, host, state, setRestoreMethod } = makeController({
      status: "streaming",
      currentId: "s1",
    });
    setRestoreMethod("resume");
    const resumeSession = vi.fn(async () => ({}));
    const { conn, loadSession } = fakeConnection({ resumeSession });
    host.ensureConnection.mockResolvedValueOnce(conn);
    state().items = [
      { id: "u1", kind: "user", text: "hi" },
    ] as AppState["items"];
    const itemsBefore = state().items;

    controller.schedule();
    await vi.advanceTimersByTimeAsync(1000);
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(0);

    expect(resumeSession).toHaveBeenCalledWith("s1", "C:/ws", [], "t-s1");
    expect(loadSession).not.toHaveBeenCalled();
    // Resume keeps the live view instead of clearing it (the interrupted
    // marker is appended to the preserved items, never a fresh empty list).
    expect(state().items[0]).toBe(itemsBefore[0]);
  });

  it("restores the snapshot when the reload fails after clearing the view", async () => {
    const { controller, host, state } = makeController({
      status: "streaming",
      currentId: "s1",
    });
    const { conn, initialize } = fakeConnection({
      loadSession: vi.fn(async () => {
        throw new Error("load failed");
      }),
    });
    host.ensureConnection.mockResolvedValueOnce(conn);
    host.snapshotFor.mockReturnValueOnce({
      items: [{ id: "a1", kind: "assistant", text: "kept" }],
    } as never);

    controller.schedule();
    await vi.advanceTimersByTimeAsync(1000);
    await vi.advanceTimersByTimeAsync(0);

    expect(initialize).toHaveBeenCalled();
    expect(state().error).toBe("load failed");
    expect(state().items).toEqual([{ id: "a1", kind: "assistant", text: "kept" }]);
  });

  it("surfaces the interrupted notice after a streaming reconnect", async () => {
    const { controller, state } = makeController({
      status: "streaming",
      currentId: "s1",
    });
    controller.markInterrupted();
    controller.schedule();
    await vi.advanceTimersByTimeAsync(1000);
    await vi.advanceTimersByTimeAsync(0);
    expect(state().notice).toBe("上一轮回复因连接中断而停止");
  });

  it("restarts the bundled backend on connect failure but never an external one", async () => {
    const bundled = makeController();
    bundled.host.ensureConnection.mockRejectedValueOnce(new Error("dial failed"));
    bundled.controller.schedule();
    await vi.advanceTimersByTimeAsync(1000);
    await vi.advanceTimersByTimeAsync(0);
    expect(invoke).toHaveBeenCalledWith("restart_backend");

    vi.mocked(invoke).mockClear();
    const external = makeController();
    external.host.bootstrapProvider.mockResolvedValue(
      boot({ backendKind: "stdio" }),
    );
    external.host.ensureConnection.mockRejectedValueOnce(new Error("dial failed"));
    external.controller.schedule();
    await vi.advanceTimersByTimeAsync(1000);
    await vi.advanceTimersByTimeAsync(0);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("cancel clears a pending attempt and its interrupted state", async () => {
    const { controller, host } = makeController();
    controller.markInterrupted();
    controller.schedule();
    controller.cancel();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(host.ensureConnection).not.toHaveBeenCalled();

    controller.schedule();
    await vi.advanceTimersByTimeAsync(1000);
    await vi.advanceTimersByTimeAsync(0);
    expect(host.ensureConnection).toHaveBeenCalledTimes(1);
  });

  it("reconnectScope falls back to the last remembered scope on read failure", async () => {
    const { controller, host } = makeController();
    controller.rememberScope(boot({ backendKind: "websocket", generation: 3 }));
    host.bootstrapProvider.mockRejectedValueOnce(new Error("offline"));
    await expect(controller.reconnectScope()).resolves.toEqual({
      kind: "websocket",
      generation: 3,
    });
  });

  it("softReconnectAfterRestart evicts the scope, re-initializes and reopens", async () => {
    const { controller, host, state, openSession } = makeController({
      currentId: "s1",
    });
    state().openSession = openSession;
    host.ensureConnection.mockImplementationOnce(async () => {
      const { conn } = fakeConnection();
      return conn;
    });
    await controller.softReconnectAfterRestart();
    expect(host.evictScope).toHaveBeenCalledWith("bundled");
    expect(host.loadSessions).toHaveBeenCalledTimes(1);
    expect(openSession).toHaveBeenCalledWith("s1");
    expect(state().status).toBe("ready");
  });
});
