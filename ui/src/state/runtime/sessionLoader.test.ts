import { describe, expect, it, vi } from "vitest";
import type { AcpConnection } from "../../acp/connection";
import type { AppState } from "../store";
import { SessionLoader } from "./sessionLoader";

function makeLoader(initial: Partial<AppState> = {}) {
  let state = {
    workspace: "C:/ws",
    sessions: [],
    error: null,
    backendInfo: null,
    ...initial,
  } as AppState;
  const host = {
    currentEpoch: 0,
    hidden: new Set<string>(),
    syncThreadIndex: vi.fn(),
    setCalls: 0,
  };
  const loader = new SessionLoader({
    get: () => state,
    set: (partial) => {
      host.setCalls += 1;
      const patch = typeof partial === "function" ? partial(state) : partial;
      state = { ...state, ...patch };
    },
    currentEpoch: () => host.currentEpoch,
    scopedKey: (sessionId) => `bundled:${sessionId}`,
    hiddenSessionIds: host.hidden,
    syncThreadIndex: () => host.syncThreadIndex(),
  });
  return {
    loader,
    host,
    state: () => state,
    setState: (patch: Partial<AppState>) => {
      state = { ...state, ...patch };
    },
  };
}

function session(sessionId: string) {
  return { sessionId, cwd: `C:/ws/${sessionId}`, title: sessionId };
}

describe("SessionLoader", () => {
  it("loads all sessions when the backend supports it and filters hidden ones", async () => {
    const { loader, host, state } = makeLoader();
    host.hidden.add("bundled:s2");
    const conn = {
      listAllSessions: vi.fn(async () => ({
        sessions: [session("s1"), session("s2")],
      })),
      listSessions: vi.fn(),
    } as unknown as AcpConnection;

    await loader.loadList(conn, 0);
    expect(conn.listAllSessions).toHaveBeenCalledTimes(1);
    expect(conn.listSessions).not.toHaveBeenCalled();
    expect(state().sessions.map((item) => item.sessionId)).toEqual(["s1"]);
    expect(host.syncThreadIndex).toHaveBeenCalledTimes(1);
  });

  it("syncs the thread index when the backend omits session/list", async () => {
    const { loader, host, state } = makeLoader({
      backendInfo: {
        protocolVersion: 1,
        agentCapabilities: { sessionCapabilities: {} },
      } as never,
    });
    const conn = {
      listAllSessions: vi.fn(),
      listSessions: vi.fn(),
    } as unknown as AcpConnection;
    await loader.loadList(conn, 0);
    expect(state().sessions).toEqual([]);
    expect(host.syncThreadIndex).toHaveBeenCalledTimes(1);
  });

  it("drops results and errors that arrive after the epoch was superseded", async () => {
    const { loader, host, state } = makeLoader({
      sessions: [session("old")],
    });
    const conn = {
      listAllSessions: vi.fn(async () => {
        host.currentEpoch = 1;
        return { sessions: [session("new")] };
      }),
      listSessions: vi.fn(),
    } as unknown as AcpConnection;

    await loader.loadList(conn, 0);
    expect(state().sessions.map((item) => item.sessionId)).toEqual(["old"]);
    expect(host.syncThreadIndex).not.toHaveBeenCalled();

    const failing = {
      listAllSessions: vi.fn(async () => {
        throw new Error("boom");
      }),
    } as unknown as AcpConnection;
    host.currentEpoch = 2;
    await loader.loadList(failing, 1);
    expect(state().error).toBeNull();
  });

  it("sets the error when the session list fails for the current epoch", async () => {
    const { loader, state } = makeLoader();
    const conn = {
      listAllSessions: vi.fn(async () => {
        throw new Error("list failed");
      }),
    } as unknown as AcpConnection;
    await loader.loadList(conn, 0);
    expect(state().error).toBe("list failed");
  });

  it("registers one in-flight open per key and releases it once", async () => {
    const { loader } = makeLoader();
    const first = loader.begin("bundled:s1");
    expect(loader.inFlight("bundled:s1")).toBe(first.done);
    expect(loader.inFlight("bundled:s2")).toBeUndefined();
    let resolved = false;
    void first.done.then(() => {
      resolved = true;
    });
    first.release();
    await Promise.resolve();
    expect(resolved).toBe(true);
    expect(loader.inFlight("bundled:s1")).toBeUndefined();

    // A stale handle must not remove a newer open for the same key.
    const second = loader.begin("bundled:s1");
    first.release();
    expect(loader.inFlight("bundled:s1")).toBe(second.done);
  });

  it("captures replays and resumed markers per session", () => {
    const { loader } = makeLoader();
    const items = loader.captureReplay("bundled:s1");
    expect(loader.takeReplay("bundled:s1", [])).toBe(items);
    loader.endReplay("bundled:s1");
    expect(loader.takeReplay("bundled:s1", [])).toEqual([]);

    const open = loader.beginCapture("bundled:s1");
    expect(loader.takeOpenCapture("bundled:s1", [])).toBe(open);
    loader.dropOpenCapture("bundled:s1");
    expect(loader.takeOpenCapture("bundled:s1", [])).toEqual([]);

    loader.markResumed("bundled:s1");
    expect(loader.isResumed("bundled:s1")).toBe(true);
    expect(loader.clearResumed("bundled:s1")).toBe(true);
    expect(loader.isResumed("bundled:s1")).toBe(false);
  });

  it("chooses load vs resume from the handshake and resolves cwd from sessions", () => {
    const { loader, setState } = makeLoader({
      sessions: [session("s1")],
    });
    expect(loader.restoreMethod()).toBe("load");
    setState({
      backendInfo: {
        agentCapabilities: {
          loadSession: false,
          sessionCapabilities: { resume: {} },
        },
      } as AppState["backendInfo"],
    });
    expect(loader.restoreMethod()).toBe("resume");
    setState({
      backendInfo: {
        agentCapabilities: { loadSession: true },
      } as AppState["backendInfo"],
    });
    expect(loader.restoreMethod()).toBe("load");

    expect(loader.cwdFor("s1")).toBe("C:/ws/s1");
    expect(loader.cwdFor("missing")).toBe("C:/ws");
  });
});
