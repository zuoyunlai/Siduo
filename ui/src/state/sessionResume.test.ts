import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  InitializeResponse,
  PromptResponse,
  SessionNotification,
  SessionUpdate,
} from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import { transcriptText } from "../acp/transcript";
import { createAppStore } from "./store";

const BOOT = {
  acpUrl: "ws://127.0.0.1:1/acp",
  token: "ticket",
  cwd: "C:\\",
};

/** A fake ACP backend that can be configured as resume-only or load-capable. */
class ResumeConnection implements AcpConnection {
  loads: string[] = [];
  resumes: string[] = [];
  newSessions = 0;
  failResume = false;
  resumeResponse: Record<string, unknown> = {};
  private updateHandler: (notification: SessionNotification) => void = () => {};
  private closedHandler: () => void = () => {};

  constructor(private readonly caps: unknown) {}

  async initialize(): Promise<InitializeResponse> {
    return {
      protocolVersion: 1,
      agentInfo: { name: "resume-only", version: "1.0.0" },
      agentCapabilities: this.caps,
      authMethods: [],
    } as never;
  }
  async listSessions() {
    return {
      sessions: [
        { sessionId: "s1", cwd: "C:\\", title: "One", updatedAt: "2026-12-03" },
        { sessionId: "s2", cwd: "C:\\", title: "Two", updatedAt: "2026-12-02" },
      ],
    } as never;
  }
  async newSession() {
    this.newSessions += 1;
    return { sessionId: "new" } as never;
  }
  async loadSession(sessionId: string) {
    this.loads.push(sessionId);
    return {} as never;
  }
  async resumeSession(sessionId: string) {
    this.resumes.push(sessionId);
    if (this.failResume) throw new Error("resume failed");
    return this.resumeResponse as never;
  }
  async prompt(): Promise<PromptResponse> {
    return { stopReason: "end_turn" } as never;
  }
  async cancel() {}
  async setMode() {
    return {};
  }
  async setConfigOption() {
    return { configOptions: [] };
  }
  onSessionUpdate(handler: (notification: SessionNotification) => void) {
    this.updateHandler = handler;
  }
  onPermissionRequest() {}
  onClosed(handler: () => void) {
    this.closedHandler = handler;
  }
  close() {}
  emitUpdate(sessionId: string, update: SessionUpdate) {
    this.updateHandler({ sessionId, update });
  }
  emitClosed() {
    this.closedHandler();
  }
}

const RESUME_ONLY = {
  loadSession: false,
  sessionCapabilities: { resume: {} },
};
const LOAD_AND_RESUME = {
  loadSession: true,
  sessionCapabilities: { resume: {} },
};

function makeStore(connection: ResumeConnection) {
  return createAppStore(async () => connection, BOOT);
}

function renderedText(store: ReturnType<typeof makeStore>): string {
  return store
    .getState()
    .items.map(transcriptText)
    .join("\n");
}

beforeEach(() => {
  localStorage.clear();
});

describe("acp-session-resume", () => {
  it("restores with session/resume when the backend does not advertise loadSession", async () => {
    const conn = new ResumeConnection(RESUME_ONLY);
    const store = makeStore(conn);
    await store.getState().init();
    expect(store.getState().status).toBe("ready");

    await store.getState().openSession("s1");

    expect(conn.resumes).toEqual(["s1"]);
    expect(conn.loads).toEqual([]);
    expect(store.getState().error).toBeNull();
    expect(store.getState().status).toBe("ready");
  });

  it("keeps session/load when the backend advertises loadSession, even with resume too", async () => {
    const conn = new ResumeConnection(LOAD_AND_RESUME);
    const store = makeStore(conn);
    await store.getState().init();

    await store.getState().openSession("s1");

    expect(conn.loads).toEqual(["s1"]);
    expect(conn.resumes).toEqual([]);
  });

  it("keeps the in-process view across a session switch on a resume-only backend", async () => {
    const conn = new ResumeConnection(RESUME_ONLY);
    const store = makeStore(conn);
    await store.getState().init();

    await store.getState().openSession("s1");
    conn.emitUpdate("s1", {
      sessionUpdate: "agent_message_chunk",
      content: { type: "text", text: "hello from resume" },
    } as never);
    expect(renderedText(store)).toContain("hello from resume");

    await store.getState().openSession("s2");
    await store.getState().openSession("s1");

    expect(conn.resumes).toEqual(["s1", "s2", "s1"]);
    expect(conn.loads).toEqual([]);
    expect(renderedText(store)).toContain("hello from resume");
  });

  it("applies modes and configOptions from the resume response", async () => {
    const conn = new ResumeConnection(RESUME_ONLY);
    conn.resumeResponse = {
      modes: {
        currentModeId: "auto",
        availableModes: [{ id: "auto", name: "Auto" }],
      },
      configOptions: [
        {
          id: "model",
          name: "Model",
          type: "select",
          currentValue: "m1",
          options: [{ value: "m1", name: "Model 1" }],
        },
      ],
    };
    const store = makeStore(conn);
    await store.getState().init();

    await store.getState().openSession("s1");

    expect(
      (store.getState().modes as { currentModeId?: string } | null)
        ?.currentModeId,
    ).toBe("auto");
    expect(store.getState().configOptions).toHaveLength(1);
  });

  it("reports resume failures as errors without creating a replacement session", async () => {
    const conn = new ResumeConnection(RESUME_ONLY);
    conn.failResume = true;
    const store = makeStore(conn);
    await store.getState().init();

    await store.getState().openSession("s1");

    expect(store.getState().status).toBe("error");
    expect(store.getState().error).toContain("resume failed");
    expect(conn.newSessions).toBe(0);
  });

  it("resumes without replay when collecting items for a non-current session", async () => {
    const conn = new ResumeConnection(RESUME_ONLY);
    const store = makeStore(conn);
    await store.getState().init();
    await store.getState().openSession("s1");

    const items = await store.getState().loadSessionItems("s2");

    expect(items).toEqual([]);
    expect(conn.resumes).toEqual(["s1", "s2"]);
    expect(conn.loads).toEqual([]);
  });

  it("keeps the live view and uses resume after a reconnect", async () => {
    vi.useFakeTimers();
    try {
      const first = new ResumeConnection(RESUME_ONLY);
      const second = new ResumeConnection(RESUME_ONLY);
      let calls = 0;
      const store = createAppStore(
        async () => (calls++ === 0 ? first : second),
        BOOT,
      );
      await store.getState().init();
      await store.getState().openSession("s1");
      first.emitUpdate("s1", {
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "keep across reconnect" },
      } as never);
      expect(renderedText(store)).toContain("keep across reconnect");

      first.emitClosed();
      await vi.advanceTimersByTimeAsync(30_000);

      expect(second.resumes).toEqual(["s1"]);
      expect(second.loads).toEqual([]);
      expect(renderedText(store)).toContain("keep across reconnect");
    } finally {
      vi.useRealTimers();
    }
  });
});
