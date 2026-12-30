import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PromptResponse } from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import type { Bootstrap } from "../bootstrap";
import { setFeatureEnabled } from "../features";
import { saveFanoutRun, type FanoutRun } from "../fanoutRuns";

const invokeMock = vi.hoisted(() =>
  vi.fn(async (..._args: unknown[]): Promise<unknown> => undefined),
);

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: invokeMock,
}));

import { createAppStore } from "./store";

class PoolConnection implements AcpConnection {
  static hang = new Set<string>();
  prompts: Array<{ sessionId: string; text: string }> = [];
  newSessionCalls = 0;
  cancelled = 0;

  constructor(readonly backendId: string) {}

  async initialize() {
    return { protocolVersion: 1 };
  }
  async listSessions() {
    return { sessions: [] } as never;
  }
  async loadSession() {
    return {} as never;
  }
  async newSession() {
    this.newSessionCalls += 1;
    return { sessionId: `${this.backendId}-s${this.newSessionCalls}` } as never;
  }
  async prompt(sessionId: string, content: unknown): Promise<PromptResponse> {
    const text = Array.isArray(content)
      ? (content as Array<{ text?: string }>)
          .map((block) => block.text ?? "")
          .join("")
      : String(content);
    this.prompts.push({ sessionId, text });
    if (PoolConnection.hang.has(this.backendId)) {
      await new Promise<void>(() => {});
    }
    return { stopReason: "end_turn" } as PromptResponse;
  }
  async cancel() {
    this.cancelled += 1;
  }
  async setMode() {
    return {};
  }
  async setConfigOption() {
    return { configOptions: [] };
  }
  onSessionUpdate() {}
  onPermissionRequest() {}
  onClosed() {}
  close() {}
}

const ACTIVE_BOOT: Bootstrap = {
  acpUrl: "ws://alpha/acp",
  token: "alpha-token",
  cwd: "C:\\work",
  backendId: "alpha",
  backendKind: "stdio",
  workspaceScope: "local",
  generation: 1,
  incarnation: 1,
  liveness: "live",
};

function betaBoot(profileId: string): Bootstrap {
  return {
    ...ACTIVE_BOOT,
    acpUrl: `ws://${profileId}/acp`,
    token: `${profileId}-token`,
    cwd: `C:\\${profileId}`,
    backendId: profileId,
  };
}

function harness() {
  const connections: PoolConnection[] = [];
  const store = createAppStore(
    async (boot?: Bootstrap) => {
      const id = boot?.backendId ?? "alpha";
      const connection = new PoolConnection(id);
      connections.push(connection);
      return connection;
    },
    async () => ({ ...ACTIVE_BOOT }),
  );
  return {
    store,
    connections,
    forBackend(id: string) {
      return connections.find((connection) => connection.backendId === id);
    },
  };
}

function fanoutRun(): FanoutRun {
  return {
    id: "fanout-1",
    createdAt: "2026-12-29T00:00:00.000Z",
    prompt: "怎么并行比较？",
    workspace: "C:\\work",
    shared: false,
    lanes: [
      {
        backendId: "codex",
        backendName: "Codex",
        threadId: "fanout-1-codex",
        sessionId: "codex-session",
        workspace: "C:\\work\\.worktrees\\siduo-codex-1",
        branch: "siduo/siduo-codex-1",
        isolation: "worktree",
        startedAt: 1_000,
      },
    ],
  };
}

describe("fan-out comparison store slice", () => {
  let threads: Array<Record<string, unknown>>;

  beforeEach(() => {
    window.localStorage.clear();
    setFeatureEnabled("MultiBackend", true);
    threads = [];
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (...callArgs: unknown[]) => {
      const command = String(callArgs[0]);
      const args = callArgs[1] as Record<string, unknown> | undefined;
      switch (command) {
        case "backend_runtime_ensure": {
          const id = String(args?.profileId ?? "");
          return betaBoot(id);
        }
        case "thread_list":
          return { version: 1, threads };
        case "thread_upsert": {
          const thread = args?.thread as Record<string, unknown>;
          threads = threads.filter((item) => item.threadId !== thread.threadId);
          threads.push(thread);
          return { version: 1, threads };
        }
        case "mcp_registry_list":
          return { version: 1, entries: [] };
        case "mcp_grants_list":
          return { version: 1, grants: [] };
        default:
          return undefined;
      }
    });
  });

  afterEach(() => {
    setFeatureEnabled("MultiBackend", false);
  });

  it("reads an unknown lane without throwing", async () => {
    const { store } = harness();
    await store.getState().init();
    const view = store.getState().readFanoutLaneView("missing", "missing");
    expect(view.items).toEqual([]);
    expect(view.status).toBeNull();
    expect(view.tokens).toBeNull();
  });

  it("hands the lane answers to the chosen backend in a new thread", async () => {
    const { store, forBackend } = harness();
    await store.getState().init();
    store.setState({ workspace: "C:\\work", workspaceScope: "local" });
    saveFanoutRun(fanoutRun());

    const result = await store.getState().runFanoutSummary("fanout-1", "beta");
    expect(result.ok).toBe(true);
    expect(result.threadId).toBeTruthy();

    const beta = forBackend("beta");
    expect(beta?.prompts).toHaveLength(1);
    const prompt = beta?.prompts[0].text ?? "";
    // The original question travels with the request, and every lane is
    // labelled so the summary model knows whose answer it reads.
    expect(prompt).toContain("怎么并行比较？");
    expect(prompt).toContain("codex");
    expect(prompt).toContain("fanout-1-codex");
    expect(prompt).toContain("（该路尚无输出）");

    // The summary lives in its own thread; the lane threads are untouched.
    const summaryThread = threads.find(
      (thread) => thread.threadId === result.threadId,
    );
    expect(summaryThread?.backendId).toBe("beta");
    expect(
      threads.some((thread) => thread.threadId === "fanout-1-codex"),
    ).toBe(false);
  });

  it("reports a missing fan-out record instead of sending anything", async () => {
    const { store, forBackend } = harness();
    await store.getState().init();
    const result = await store.getState().runFanoutSummary("nope", "beta");
    expect(result.ok).toBe(false);
    expect(result.error).toContain("找不到");
    // No backend was dialed, so nothing could be sent.
    expect(forBackend("beta")).toBeUndefined();
  });

  it("applies the inactivity watchdog to summary prompts on another backend", async () => {
    vi.useFakeTimers();
    PoolConnection.hang.add("beta");
    try {
      const { store, forBackend } = harness();
      await store.getState().init();
      store.setState({ workspace: "C:\\work", workspaceScope: "local" });
      saveFanoutRun(fanoutRun());
      const pending = store.getState().runFanoutSummary("fanout-1", "beta");
      await vi.advanceTimersByTimeAsync(0);
      const beta = forBackend("beta");
      expect(beta?.prompts).toHaveLength(1);

      await vi.advanceTimersByTimeAsync(10 * 60 * 1000 + 30 * 1000);
      const result = await pending;
      expect(result.ok).toBe(false);
      expect(result.error).toContain("10 分钟");
      expect(beta?.cancelled).toBe(1);
    } finally {
      PoolConnection.hang.delete("beta");
      vi.useRealTimers();
    }
  });
});
