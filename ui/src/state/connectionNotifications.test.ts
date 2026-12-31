import { afterEach, describe, expect, it, vi } from "vitest";
import type {
  SessionNotification,
  SessionUpdate,
} from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import { transcriptText } from "../acp/transcript";
import {
  registerConnectionNotifications,
  type ConnectionNotificationDeps,
} from "./connectionNotifications";
import {
  clearRetainedUpdates,
  getRetainedUpdates,
} from "./protocolUpdateRetention";
import type { SessionSnapshot } from "./sessionSnapshots";

class FakeConnection {
  private updateHandler: ((notification: SessionNotification) => void) | null =
    null;
  private blockedHandler: ((params: unknown) => void) | null = null;

  onSessionUpdate(handler: (notification: SessionNotification) => void) {
    this.updateHandler = handler;
  }
  onGovernanceBlocked(handler: (params: unknown) => void) {
    this.blockedHandler = handler;
  }
  onPermissionRequest() {}
  onElicitationRequest() {}
  onClosed() {}
  close() {}

  emit(sessionId: string, update: Record<string, unknown>) {
    this.updateHandler?.({
      sessionId,
      update: update as unknown as SessionUpdate,
    });
  }

  emitBlocked(params: unknown) {
    this.blockedHandler?.(params);
  }
}

interface HarnessState {
  currentId: string | null;
  items: import("../acp/transcript").TranscriptItem[];
  sideChat: null;
  usage: { used: number; size: number; cost?: { amount: number; currency: string } | null } | null;
  notice: string | null;
  slashCommandsEpoch?: number;
  modes?: Record<string, unknown> | null;
  sessions: Array<{
    sessionId: string;
    title?: string | null;
    updatedAt?: string | null;
  }>;
}

function makeHarness(backendId = "bundled") {
  let state: HarnessState = {
    currentId: "s1",
    items: [],
    sideChat: null,
    usage: null,
    notice: null,
    modes: null,
    sessions: [
      { sessionId: "s1", title: "One", updatedAt: "2026-12-27T00:00:00Z" },
      { sessionId: "s2", title: "Two", updatedAt: "2026-12-26T00:00:00Z" },
    ],
  };
  let setCalls = 0;
  const get = (() => state) as ConnectionNotificationDeps["get"];
  const set = ((updater: unknown) => {
    setCalls += 1;
    const patch =
      typeof updater === "function"
        ? (updater as (current: HarnessState) => Partial<HarnessState>)(state)
        : (updater as Partial<HarnessState>);
    state = { ...state, ...patch };
  }) as ConnectionNotificationDeps["set"];
  const connection = new FakeConnection();
  const sessionSnapshots = new Map<string, SessionSnapshot>();
  let seq = 0;
  const deps: ConnectionNotificationDeps = {
    get,
    set,
    uniqueId: (prefix) => `${prefix}-${++seq}`,
    openReplayCaptures: new Map(),
    replayCaptures: new Map(),
    lastActivityBySession: new Map(),
    pendingCheckpoints: new Set(),
    racedCheckpoints: new Set(),
    pendingSteerMessages: new Set(),
    activeRunBySession: new Map(),
    failedSessions: new Set(),
    runningSessions: new Set(),
    sessionSnapshots,
    syncRunning: () => {},
    notifyIdle: () => {},
    resolvePermissionsForSession: () => {},
    patchActiveSession: () => {},
    sessionLabel: () => "s1",
    addAttention: () => {},
    backendId,
    runtimeKey: (sessionId) => `${backendId}:${sessionId}`,
    isActiveBackend: () => true,
    isCurrentConnection: () => true,
  };
  const runtime = registerConnectionNotifications(
    connection as unknown as AcpConnection,
    deps,
  );
  return {
    connection,
    runtime,
    getState: () => state,
    setState: (patch: Partial<HarnessState>) => {
      state = { ...state, ...patch };
    },
    sessionSnapshots,
    setCalls: () => setCalls,
  };
}

function text(update: string, extra: Record<string, unknown> = {}) {
  return {
    sessionUpdate: "agent_message_chunk",
    content: { type: "text", text: update },
    ...extra,
  };
}

describe("connectionNotifications chunk batching", () => {
  afterEach(() => {
    vi.useRealTimers();
    clearRetainedUpdates();
  });

  it("applies the leading chunk immediately and merges the rest of the window", () => {
    vi.useFakeTimers();
    const harness = makeHarness();
    const chunks = Array.from({ length: 20 }, (_, index) => String.fromCharCode(97 + index));
    chunks.forEach((chunk) => harness.connection.emit("s1", text(chunk)));

    // Leading edge: the first chunk is already visible synchronously.
    expect(harness.getState().items).toHaveLength(1);
    expect(transcriptText(harness.getState().items[0])).toBe("a");

    vi.advanceTimersByTime(16);
    expect(transcriptText(harness.getState().items[0])).toBe(chunks.join(""));
    expect(harness.getState().items).toHaveLength(1);
    expect(harness.setCalls()).toBe(2);
  });

  it("flushes buffered text before a non-text update to preserve order", () => {    vi.useFakeTimers();
    const harness = makeHarness();
    harness.connection.emit("s1", text("A"));
    harness.connection.emit("s1", text("B"));
    harness.connection.emit("s1", {
      sessionUpdate: "tool_call",
      toolCallId: "tool-1",
      title: "shell",
      status: "pending",
    });

    const items = harness.getState().items;
    expect(items).toHaveLength(2);
    expect(items[0]).toMatchObject({ kind: "assistant" });
    expect(transcriptText(items[0])).toBe("AB");
    expect(items[1]).toMatchObject({ kind: "tool", toolCallId: "tool-1" });

    // The window was flushed and closed: the next chunk is immediate again
    // and starts a new assistant item after the tool call.
    harness.connection.emit("s1", text("C"));
    expect(harness.getState().items).toHaveLength(3);
    expect(transcriptText(harness.getState().items[2])).toBe("C");
  });

  it("does not merge across messageId boundaries or chunk types", () => {
    vi.useFakeTimers();
    const harness = makeHarness();
    harness.connection.emit("s1", text("A", { messageId: "m1" }));
    harness.connection.emit("s1", text("B", { messageId: "m1" }));
    harness.connection.emit("s1", text("C", { messageId: "m2" }));
    harness.connection.emit("s1", {
      sessionUpdate: "agent_thought_chunk",
      content: { type: "text", text: "T" },
      messageId: "m2",
    });
    vi.advanceTimersByTime(16);

    const items = harness.getState().items;
    expect(items.map((item) => item.kind)).toEqual(["assistant", "thought"]);
    expect(transcriptText(items[0])).toBe("ABC");
    expect(transcriptText(items[1])).toBe("T");
    // leading A + merged B + C + T
    expect(harness.setCalls()).toBe(4);
  });

  it("routes a buffered flush by the view state at flush time", () => {
    vi.useFakeTimers();
    const harness = makeHarness();
    harness.connection.emit("s1", text("A"));
    harness.connection.emit("s1", text("B"));

    // User switches to s2 before the window ends; s1's snapshot keeps its
    // already-visible text and receives the buffered chunk.
    harness.sessionSnapshots.set("s1", {
      items: harness.getState().items,
      status: "ready",
      usage: null,
      notice: null,
      suggestion: null,
      permission: null,
    });
    harness.setState({ currentId: "s2", items: [] });

    vi.advanceTimersByTime(16);
    expect(harness.getState().items).toEqual([]);
    const snapshot = harness.sessionSnapshots.get("s1");
    expect(snapshot).toBeDefined();
    expect(transcriptText(snapshot!.items[0])).toBe("AB");
  });

  it("flush() applies pending text before teardown", () => {
    vi.useFakeTimers();
    const harness = makeHarness();
    harness.connection.emit("s1", text("A"));
    harness.connection.emit("s1", text("B"));
    harness.runtime.flush();
    expect(transcriptText(harness.getState().items[0])).toBe("AB");
    // Timer was cleared: advancing time must not double-apply.
    vi.advanceTimersByTime(64);
    expect(harness.setCalls()).toBe(2);
  });

  it("keeps per-session and per-backend batches isolated", () => {
    vi.useFakeTimers();
    const harness = makeHarness();
    harness.connection.emit("s1", text("1a"));
    harness.connection.emit("s2", text("2a"));
    harness.connection.emit("s1", text("1b"));
    harness.connection.emit("s2", text("2b"));
    vi.advanceTimersByTime(16);

    expect(transcriptText(harness.getState().items[0])).toBe("1a1b");
    const background = harness.sessionSnapshots.get("s2");
    expect(background).toBeDefined();
    expect(transcriptText(background!.items[0])).toBe("2a2b");

    const other = makeHarness("other");
    other.connection.emit("s1", text("other-a"));
    vi.advanceTimersByTime(16);
    expect(transcriptText(other.getState().items[0])).toBe("other-a");
    expect(transcriptText(harness.getState().items[0])).toBe("1a1b");
  });

  it("retains unknown updates without touching the transcript", () => {
    const harness = makeHarness();
    harness.connection.emit("s1", {
      sessionUpdate: "future_update",
      payload: { a: 1 },
    });
    expect(harness.getState().items).toEqual([]);
    expect(getRetainedUpdates("bundled:s1")).toMatchObject([
      {
        kind: "future_update",
        update: { sessionUpdate: "future_update", payload: { a: 1 } },
      },
    ]);
  });

  it("routes notice updates to the live notice channel without touching the transcript", () => {
    const harness = makeHarness();
    harness.connection.emit("s1", {
      sessionUpdate: "notice",
      severity: "warning",
      title: "会话提醒",
      description: "请检查配置",
    });
    expect(harness.getState().items).toEqual([]);
    expect(harness.getState().notice).toBe("会话提醒：请检查配置");
    expect(getRetainedUpdates("bundled:s1")).toEqual([]);

    // Live notices only surface for the visible session; background ones are ignored.
    harness.connection.emit("s1", {
      sessionUpdate: "notice",
      severity: "info",
      title: "仅标题",
    });
    expect(harness.getState().notice).toBe("仅标题");
    harness.connection.emit("s2", {
      sessionUpdate: "notice",
      severity: "error",
      title: "后台会话提醒",
    });
    expect(harness.getState().notice).toBe("仅标题");
    expect(harness.getState().items).toEqual([]);
  });

  it("attaches raw protocol payloads to derived transcript items", () => {
    const harness = makeHarness();
    const chunk = text("你好");
    harness.connection.emit("s1", chunk);
    expect(harness.getState().items[0]).toMatchObject({ raw: chunk });
    harness.connection.emit("s1", {
      sessionUpdate: "plan",
      entries: [{ content: "一步", priority: "high", status: "pending" }],
    });
    expect(harness.getState().items[1]).toMatchObject({
      kind: "plan",
      raw: expect.objectContaining({ sessionUpdate: "plan" }),
    });
  });

  it("stores usage_update cost and preserves it when later updates omit it", () => {
    const harness = makeHarness();
    harness.connection.emit("s1", {
      sessionUpdate: "usage_update",
      used: 10,
      size: 100,
      cost: { amount: 1.25, currency: "USD" },
    });
    expect(harness.getState().usage).toEqual({
      used: 10,
      size: 100,
      cost: { amount: 1.25, currency: "USD" },
    });

    harness.connection.emit("s1", {
      sessionUpdate: "usage_update",
      used: 20,
      size: 100,
    });
    expect(harness.getState().usage).toEqual({
      used: 20,
      size: 100,
      cost: { amount: 1.25, currency: "USD" },
    });

    harness.connection.emit("s1", {
      sessionUpdate: "usage_update",
      used: 30,
      size: 100,
      cost: { amount: 2, currency: "EUR" },
    });
    expect(harness.getState().usage?.cost).toEqual({
      amount: 2,
      currency: "EUR",
    });
  });

  it("applies current_mode_update to the visible session instead of dropping it as unknown", () => {
    const harness = makeHarness();
    harness.setState({
      modes: {
        currentModeId: "auto",
        availableModes: [
          { id: "auto", name: "Auto" },
          { id: "plan", name: "Plan" },
        ],
      },
    });
    harness.connection.emit("s1", {
      sessionUpdate: "current_mode_update",
      currentModeId: "plan",
    });
    expect(harness.getState().modes).toMatchObject({
      currentModeId: "plan",
      availableModes: expect.any(Array),
    });
    expect(harness.getState().items).toEqual([]);
    expect(getRetainedUpdates("bundled:s1")).toEqual([]);

    // A background session's mode change never overwrites the visible mode.
    harness.connection.emit("s2", {
      sessionUpdate: "current_mode_update",
      currentModeId: "auto",
    });
    expect(harness.getState().modes).toMatchObject({ currentModeId: "plan" });
    expect(getRetainedUpdates("bundled:s2")).toEqual([]);
  });

  it("syncs session_info_update title and updatedAt and clears a null title", () => {
    const harness = makeHarness();
    harness.connection.emit("s1", {
      sessionUpdate: "session_info_update",
      title: "新标题",
      updatedAt: "2026-12-28T10:00:00Z",
    });
    expect(harness.getState().sessions).toEqual([
      {
        sessionId: "s1",
        title: "新标题",
        updatedAt: "2026-12-28T10:00:00Z",
      },
      { sessionId: "s2", title: "Two", updatedAt: "2026-12-26T00:00:00Z" },
    ]);
    harness.connection.emit("s1", {
      sessionUpdate: "session_info_update",
      title: null,
    });
    expect(harness.getState().sessions[0].title).toBeNull();
    expect(harness.getState().sessions[0].updatedAt).toBe("2026-12-28T10:00:00Z");
    // A background session still updates the session list.
    harness.connection.emit("s2", {
      sessionUpdate: "session_info_update",
      title: "后台标题",
    });
    expect(harness.getState().sessions[1].title).toBe("后台标题");
    expect(getRetainedUpdates("bundled:s1")).toEqual([]);
    expect(harness.getState().items).toEqual([]);
  });
});

describe("governance blocked notice", () => {
  it("surfaces a translated banner without touching the transcript", () => {
    const harness = makeHarness();
    harness.connection.emitBlocked({
      sessionId: "s1",
      toolCallId: "t-1",
      ruleId: "builtin.rm-recursive",
      reasonKey: "governance.reason.rm-recursive",
      matched: "rm -rf",
      intentHash: "abc",
    });
    const notice = harness.getState().notice;
    expect(notice).toContain("builtin.rm-recursive");
    expect(notice).toContain("递归强制删除");
    expect(harness.getState().items).toEqual([]);
  });
});
