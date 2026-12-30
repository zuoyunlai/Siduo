import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  PromptResponse,
  RequestPermissionRequest,
  RequestPermissionResponse,
  SessionNotification,
  SessionUpdate,
} from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import { createAppStore } from "./store";

class SideChatConnection implements AcpConnection {
  forked: string[] = [];
  createdForks: string[] = [];
  deleted: string[] = [];
  failDeleteIds = new Set<string>();
  modes: Array<{ sessionId: string; modeId: string }> = [];
  prompts: Array<{ sessionId: string; text: string }> = [];
  listCalls = 0;
  forkHook: ((index: number) => Promise<void> | void) | null = null;
  setModeHook: ((index: number) => Promise<void> | void) | null = null;
  listSessionsHook: (() => Promise<void> | void) | null = null;
  private updateHandler = (_notification: SessionNotification) => {};
  permissionHandler:
    | ((request: RequestPermissionRequest) => Promise<RequestPermissionResponse>)
    | null = null;

  async initialize() {
    return { protocolVersion: 1 };
  }
  async listSessions() {
    this.listCalls += 1;
    if (this.listSessionsHook) await this.listSessionsHook();
    return {
      sessions: [
        { sessionId: "s1", cwd: "C:\\", title: "主会话" },
        ...this.createdForks
          .filter(
            (id) => !this.deleted.includes(id) || this.failDeleteIds.has(id),
          )
          .map((id) => ({ sessionId: id, cwd: "C:\\", title: "副本" })),
      ],
    } as never;
  }
  async newSession() {
    return { sessionId: "s1" } as never;
  }
  async loadSession() {
    return {} as never;
  }
  async forkSession(sessionId: string) {
    this.forked.push(sessionId);
    const id = `side${this.createdForks.length + 1}`;
    this.createdForks.push(id);
    if (this.forkHook) await this.forkHook(this.forked.length - 1);
    return { sessionId: id } as never;
  }
  async prompt(sessionId: string, content: unknown): Promise<PromptResponse> {
    const text =
      typeof content === "string"
        ? content
        : Array.isArray(content)
          ? (content as Array<{ text?: string }>)
              .map((block) => block.text ?? "")
              .join("")
          : "";
    this.prompts.push({ sessionId, text });
    if (this.promptGate) await this.promptGate;
    if (this.failPrompt) throw new Error("prompt failed");
    this.emit(sessionId, {
      sessionUpdate: "agent_message_chunk",
      content: { type: "text", text: "侧边回答" },
    });
    return { stopReason: "end_turn" } as PromptResponse;
  }
  promptGate: Promise<void> | null = null;
  failPrompt = false;
  async cancel() {}
  async setMode(sessionId: string, modeId: string) {
    this.modes.push({ sessionId, modeId });
    if (this.setModeHook) await this.setModeHook(this.modes.length - 1);
    return {};
  }
  async setConfigOption() {
    return { configOptions: [] };
  }
  async deleteSession(sessionId: string) {
    this.deleted.push(sessionId);
    if (this.failDeleteIds.has(sessionId)) {
      throw new Error("delete failed");
    }
    return {};
  }
  onSessionUpdate(handler: (notification: SessionNotification) => void) {
    this.updateHandler = handler;
  }
  onPermissionRequest(
    handler: (request: RequestPermissionRequest) => Promise<RequestPermissionResponse>,
  ) {
    this.permissionHandler = handler;
  }
  onClosed(_handler: () => void) {}
  close() {}

  emit(sessionId: string, update: SessionUpdate) {
    this.updateHandler({ sessionId, update });
  }
}

function makeStore(connection: SideChatConnection) {
  return createAppStore(async () => connection, {
    acpUrl: "ws://127.0.0.1:1/acp",
    token: "token",
    cwd: "C:\\",
  });
}

async function readyStore(connection: SideChatConnection) {
  const store = makeStore(connection);
  await store.getState().init();
  await store.getState().newSession();
  return store;
}

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

describe("side chat", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("forks the current session and hides the fork from the list", async () => {
    const connection = new SideChatConnection();
    const store = await readyStore(connection);

    await store.getState().openSideChat();

    const side = store.getState().sideChat;
    expect(connection.forked).toEqual(["s1"]);
    expect(side).toMatchObject({
      sessionId: "side1",
      status: "ready",
      items: [],
    });
    expect(connection.modes).toEqual([
      { sessionId: "side1", modeId: "approve" },
    ]);
    expect(
      store.getState().sessions.map((session) => session.sessionId),
    ).toEqual(["s1"]);
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBe("side1");
  });

  it("routes side updates into the side transcript only", async () => {
    const connection = new SideChatConnection();
    const store = await readyStore(connection);
    await store.getState().openSideChat();

    await store.getState().sendSideMessage("为什么会这样？");

    const side = store.getState().sideChat;
    expect(connection.prompts).toEqual([
      { sessionId: "side1", text: "为什么会这样？" },
    ]);
    expect(side?.items[0]).toMatchObject({
      kind: "user",
      text: "为什么会这样？",
    });
    expect(side?.items[1]).toMatchObject({ kind: "assistant" });
    expect(side?.status).toBe("ready");
    expect(store.getState().items).toEqual([]);
  });

  it("surfaces side permissions in the side panel", async () => {
    const connection = new SideChatConnection();
    const store = await readyStore(connection);
    await store.getState().openSideChat();

    const pending = connection.permissionHandler!({
      sessionId: "side1",
      options: [
        { optionId: "allow_once", name: "允许一次", kind: "allow_once" },
        { optionId: "reject_once", name: "拒绝", kind: "reject_once" },
      ],
      toolCall: { title: "shell" },
    } as unknown as RequestPermissionRequest);

    expect(store.getState().sideChat?.permission).toMatchObject({
      title: "shell",
    });
    store.getState().answerSidePermission("allow_once");
    await expect(pending).resolves.toMatchObject({
      outcome: { outcome: "selected", optionId: "allow_once" },
    });
    expect(store.getState().sideChat?.permission).toBeNull();
  });

  it("deletes the fork when the side chat closes", async () => {
    const connection = new SideChatConnection();
    const store = await readyStore(connection);
    await store.getState().openSideChat();

    await store.getState().closeSideChat();

    expect(store.getState().sideChat).toBeNull();
    expect(connection.deleted).toEqual(["side1"]);
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBeNull();
  });

  it("drops the side chat when the main session switches", async () => {
    const connection = new SideChatConnection();
    const store = await readyStore(connection);
    await store.getState().openSideChat();

    await store.getState().newSession();

    expect(store.getState().sideChat).toBeNull();
    expect(connection.deleted).toEqual(["side1"]);
  });

  it("does not revive the side chat when a delayed setMode resolves after close", async () => {
    const connection = new SideChatConnection();
    const modeGate = deferred();
    connection.setModeHook = async () => {
      await modeGate.promise;
    };
    const store = await readyStore(connection);
    const opening = store.getState().openSideChat();
    await vi.waitFor(() => expect(connection.modes).toHaveLength(1));
    expect(store.getState().sideChat).toMatchObject({
      sessionId: "",
      status: "starting",
    });
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBe("side1");

    await store.getState().closeSideChat();
    expect(store.getState().sideChat).toBeNull();
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBeNull();

    modeGate.resolve();
    await opening;

    expect(store.getState().sideChat).toBeNull();
    expect(connection.deleted).toEqual(["side1"]);
    expect(connection.modes).toEqual([
      { sessionId: "side1", modeId: "approve" },
    ]);
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBeNull();
  });

  it("clears hidden and persisted records when closing while starting, then reopens fresh", async () => {
    const connection = new SideChatConnection();
    connection.failDeleteIds.add("side1");
    const modeGate = deferred();
    connection.setModeHook = async () => {
      await modeGate.promise;
    };
    const store = await readyStore(connection);
    const opening = store.getState().openSideChat();
    await vi.waitFor(() => expect(connection.modes).toHaveLength(1));
    expect(store.getState().sideChat).toMatchObject({
      sessionId: "",
      status: "starting",
    });
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBe("side1");

    await store.getState().closeSideChat();
    expect(store.getState().sideChat).toBeNull();
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBeNull();

    modeGate.resolve();
    await opening;
    expect(store.getState().sideChat).toBeNull();
    expect(connection.deleted).toEqual(["side1"]);
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBeNull();

    await store.getState().openSideChat();
    expect(store.getState().sideChat).toMatchObject({
      sessionId: "side2",
      status: "ready",
    });
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBe("side2");
    expect(
      store.getState().sessions.map((session) => session.sessionId),
    ).toEqual(["s1", "side1"]);
  });

  it("keeps a reopened side chat intact when the old delayed setMode resolves later", async () => {
    const connection = new SideChatConnection();
    const firstModeGate = deferred();
    connection.setModeHook = async (index) => {
      if (index === 0) await firstModeGate.promise;
    };
    const store = await readyStore(connection);
    const firstOpening = store.getState().openSideChat();
    await vi.waitFor(() => expect(connection.modes).toHaveLength(1));
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBe("side1");

    await store.getState().closeSideChat();
    await store.getState().openSideChat();
    expect(store.getState().sideChat).toMatchObject({
      sessionId: "side2",
      status: "ready",
    });
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBe("side2");

    firstModeGate.resolve();
    await firstOpening;

    expect(store.getState().sideChat).toMatchObject({
      sessionId: "side2",
      status: "ready",
    });
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBe("side2");
    expect(connection.deleted).toEqual(["side1"]);
    expect(connection.modes.map((mode) => mode.sessionId)).toEqual([
      "side1",
      "side2",
    ]);
  });

  it("deletes a fork that lands after close before the side chat is ready", async () => {
    const connection = new SideChatConnection();
    const forkGate = deferred();
    connection.forkHook = async () => {
      await forkGate.promise;
    };
    const store = await readyStore(connection);
    const opening = store.getState().openSideChat();
    await vi.waitFor(() => expect(connection.forked).toHaveLength(1));
    expect(store.getState().sideChat).toMatchObject({
      sessionId: "",
      status: "starting",
    });

    await store.getState().closeSideChat();
    expect(store.getState().sideChat).toBeNull();
    forkGate.resolve();
    await opening;

    expect(store.getState().sideChat).toBeNull();
    expect(connection.deleted).toEqual(["side1"]);
    expect(connection.modes).toEqual([]);
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBeNull();
  });

  it("discards the fork when close lands while sessions are reloading", async () => {
    const connection = new SideChatConnection();
    const listGate = deferred();
    let gated = false;
    connection.listSessionsHook = async () => {
      if (gated) await listGate.promise;
    };
    const store = await readyStore(connection);
    const baseListCalls = connection.listCalls;
    gated = true;
    const opening = store.getState().openSideChat();
    await vi.waitFor(() =>
      expect(connection.listCalls).toBeGreaterThan(baseListCalls),
    );
    expect(store.getState().sideChat).toMatchObject({
      sessionId: "",
      status: "starting",
    });

    await store.getState().closeSideChat();
    listGate.resolve();
    await opening;

    expect(store.getState().sideChat).toBeNull();
    expect(connection.deleted).toEqual(["side1"]);
    expect(window.localStorage.getItem("siduo.sideChat.session")).toBeNull();
  });

  it("keeps a cancelled side prompt from writing an error over the panel", async () => {
    const connection = new SideChatConnection();
    const store = await readyStore(connection);
    await store.getState().openSideChat();
    let release!: () => void;
    connection.promptGate = new Promise<void>((resolve) => {
      release = resolve;
    });
    connection.failPrompt = true;

    const sending = store.getState().sendSideMessage("问题");
    await vi.waitFor(() => expect(connection.prompts).toHaveLength(1));
    expect(store.getState().sideChat?.status).toBe("streaming");

    await store.getState().cancelSideChat();
    release();
    await sending;

    expect(store.getState().sideChat?.status).toBe("ready");
    expect(store.getState().sideChat?.error).toBeNull();
  });
});
