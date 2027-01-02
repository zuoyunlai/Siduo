import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  PromptResponse,
  SessionNotification,
} from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import type { Bootstrap } from "../bootstrap";
import type { BackendProfile } from "../backendProfiles";
import type { CollaborationTemplate } from "../collaboration";
import { setFeatureEnabled } from "../features";

const invokeMock = vi.hoisted(() =>
  vi.fn(async (..._args: unknown[]): Promise<unknown> => undefined),
);

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: invokeMock,
}));

import { loadCollaborationRuns } from "../collaboration";
import { createAppStore } from "./store";

/**
 * Every stage goes through session creation plus orchestration invokes, and a
 * full-suite run on a busy machine can take well over vitest's default 1s
 * budget. The assertions stay exact; only the wait budget is explicit.
 */
const WAIT = { timeout: 5000 };

interface PendingPrompt {
  sessionId: string;
  text: string;
  resolve: (response: PromptResponse) => void;
  reject: (error: Error) => void;
  settled: boolean;
}

class CollabConnection implements AcpConnection {
  readonly prompts: PendingPrompt[] = [];
  readonly cancelledSessions: string[] = [];
  sessions = 0;
  private updateHandler: (notification: SessionNotification) => void =
    () => {};
  private closeHandlers: Array<() => void> = [];

  constructor(readonly backendId: string) {}

  async initialize() {
    return { protocolVersion: 1 };
  }
  async listSessions() {
    return { sessions: [] } as never;
  }
  async newSession() {
    this.sessions += 1;
    return {
      sessionId: `${this.backendId}-session-${this.sessions}`,
      configOptions: [],
    } as never;
  }
  async loadSession() {
    return {} as never;
  }
  async prompt(sessionId: string, content: unknown): Promise<PromptResponse> {
    const text = Array.isArray(content)
      ? (content as Array<{ text?: string }>)
          .map((block) => block.text ?? "")
          .join("")
      : String(content);
    return new Promise<PromptResponse>((resolve, reject) => {
      this.prompts.push({
        sessionId,
        text,
        resolve,
        reject,
        settled: false,
      });
    });
  }
  async cancel(sessionId: string) {
    this.cancelledSessions.push(sessionId);
  }
  async setMode() {
    return {};
  }
  async setConfigOption() {
    return { configOptions: [] };
  }
  async deleteSession() {
    return {};
  }
  onSessionUpdate(handler: (notification: SessionNotification) => void) {
    this.updateHandler = handler;
  }
  onPermissionRequest() {}
  onElicitationRequest() {}
  onCustomNotification() {}
  onClosed(handler: () => void) {
    this.closeHandlers.push(handler);
  }
  close() {
    for (const handler of [...this.closeHandlers]) handler();
  }
  emit(sessionId: string, text: string) {
    this.updateHandler({
      sessionId,
      update: {
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text },
      },
    });
  }
  answer(output: string, index = 0) {
    const pending = this.prompts[index];
    if (!pending) throw new Error(`no prompt queued at ${index}`);
    pending.settled = true;
    this.emit(pending.sessionId, output);
    pending.resolve({ stopReason: "end_turn" } as PromptResponse);
  }
  fail(message: string, index = 0) {
    const pending = this.prompts[index];
    if (!pending) throw new Error(`no prompt queued at ${index}`);
    pending.settled = true;
    pending.reject(new Error(message));
  }
}

interface Harness {
  activeId: string;
  activeWorkspace: string | null;
  threads: Array<Record<string, unknown>>;
  overrides: Map<string, (args: Record<string, unknown>) => unknown>;
  connections: Map<string, CollabConnection>;
}

const PROFILES: BackendProfile[] = [
  {
    id: "alpha",
    name: "Alpha",
    builtin: true,
    trusted: true,
    transport: { kind: "bundled" },
  },
  {
    id: "beta",
    name: "Beta",
    builtin: false,
    trusted: true,
    transport: {
      kind: "stdio",
      command: "x",
      args: [],
      cwd: "",
      envNames: [],
    },
  },
];

let harness: Harness;
let consoleErrorSpy: ReturnType<typeof vi.spyOn>;

function bootFor(id: string): Bootstrap {
  return {
    acpUrl: `ws://${id}/acp`,
    token: `${id}-token`,
    cwd: "C:\\work",
    backendId: id,
    backendKind: "stdio",
    workspaceScope: "local",
    generation: 1,
    incarnation: 1,
    liveness: "live",
  };
}

function connectionFor(id: string): CollabConnection {
  let connection = harness.connections.get(id);
  if (!connection) {
    connection = new CollabConnection(id);
    harness.connections.set(id, connection);
  }
  return connection;
}

function makeStore() {
  return createAppStore(
    async () => connectionFor(harness.activeId),
    async () => bootFor(harness.activeId),
  );
}

function invokeCalls(command: string): Array<Record<string, unknown>> {
  return invokeMock.mock.calls
    .filter(([name]) => String(name) === command)
    .map(([, args]) => (args ?? {}) as Record<string, unknown>);
}

beforeEach(() => {
  localStorage.clear();
  setFeatureEnabled("MultiBackend", true);
  harness = {
    activeId: "alpha",
    activeWorkspace: null,
    threads: [],
    overrides: new Map(),
    connections: new Map(),
  };
  consoleErrorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (...callArgs: unknown[]) => {
    const command = String(callArgs[0]);
    const args = (callArgs[1] ?? {}) as Record<string, unknown>;
    const override = harness.overrides.get(command);
    if (override) return override(args);
    switch (command) {
      case "backend_list":
        return { version: 1, activeId: harness.activeId, profiles: PROFILES };
      case "backend_select":
        harness.activeId = String(args.id ?? harness.activeId);
        return { version: 1, activeId: harness.activeId, profiles: PROFILES };
      case "thread_list":
        return { version: 1, threads: harness.threads };
      case "thread_upsert": {
        const thread = args.thread as Record<string, unknown>;
        harness.threads = harness.threads.filter(
          (item) => item.threadId !== thread.threadId,
        );
        harness.threads.push(thread);
        return { version: 1, threads: harness.threads };
      }
      case "mcp_registry_list":
        return { version: 1, entries: [] };
      case "mcp_grants_list":
        return { version: 1, grants: [] };
      case "siduo_stub_sync":
        return null;
      case "workspace_trust_status":
        return "trusted";
      case "workspace_set_active":
        harness.activeWorkspace = (args.workspace as string | null) ?? null;
        return null;
      case "workspace_git_worktree_create":
        return `C:\\work\\.worktrees\\${String(args.name)}`;
      case "workspace_git_log":
        return [{ hash: "abc1234" }];
      case "workspace_git_worktree_diff_stat":
        return {
          files: [
            { path: "src/main.rs", added: 10, removed: 2, untracked: false },
            { path: "new.rs", added: 5, removed: 0, untracked: true },
          ],
          changed_files: 2,
          added: 15,
          removed: 2,
          truncated: false,
        };
      case "workspace_git_worktree_commit":
        return "deadbeef1234";
      case "orchestration_collaboration_start":
        return { id: args.taskId, state: "dispatched" };
      case "orchestration_collaboration_finish":
        return null;
      case "orchestration_collaboration_cancel":
        return null;
      default:
        return undefined;
    }
  });
});

afterEach(() => {
  consoleErrorSpy.mockRestore();
  setFeatureEnabled("MultiBackend", false);
});

describe("collaboration run engine integration (batch 8)", () => {
  it("registers every stage with orchestration start/finish in order and exact arguments", async () => {
    const template: CollaborationTemplate = {
      id: "three-stage",
      name: "Three",
      isolation: "shared",
      stages: [
        {
          role: "plan",
          backendId: "alpha",
          model: "m-plan",
          prompt: "plan {task}",
        },
        {
          role: "execute",
          backendId: "alpha",
          prompt: "execute {task}\n{previous}",
        },
        {
          role: "review",
          backendId: "alpha",
          prompt: "review {task}\n{previous}",
        },
      ],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");

    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "ship feature",
      backendIds: ["alpha", "alpha", "alpha"],
      isolation: "shared",
    });
    const outputs = ["plan-output", "exec-output", "review-output"];
    for (let index = 0; index < outputs.length; index += 1) {
      await vi.waitFor(() => expect(alpha.prompts.length).toBe(index + 1), WAIT);
      alpha.answer(outputs[index], index);
    }
    const result = await runPromise;
    expect(result.error).toBeUndefined();
    expect(result.run.stages.map((stage) => stage.status)).toEqual([
      "completed",
      "completed",
      "completed",
    ]);

    const runId = result.run.id;
    const starts = invokeCalls("orchestration_collaboration_start");
    const finishes = invokeCalls("orchestration_collaboration_finish");
    expect(starts).toHaveLength(3);
    expect(finishes).toHaveLength(3);
    for (let index = 0; index < 3; index += 1) {
      const requested =
        index === 0
          ? JSON.stringify({ backendId: "alpha", model: "m-plan" })
          : null;
      expect(starts[index]).toEqual({
        taskId: `${runId}-${index}`,
        dispatchId: `${runId}-${index}-d1`,
        parentThreadId: runId,
        spec: alpha.prompts[index].text,
        backendId: "alpha",
        threadId: `${runId}-${index}`,
        requested,
        effective: requested,
      });
      expect(finishes[index]).toEqual({
        taskId: `${runId}-${index}`,
        dispatchId: `${runId}-${index}-d1`,
        outcome: "succeeded",
        result: outputs[index],
      });
    }
    expect(alpha.prompts[0].text).toContain("ship feature");
    expect(alpha.prompts[1].text).toContain("plan-output");
    expect(alpha.prompts[2].text).toContain("exec-output");

    const events = invokeMock.mock.calls
      .filter(([name]) =>
        [
          "orchestration_collaboration_start",
          "orchestration_collaboration_finish",
        ].includes(String(name)),
      )
      .map(
        ([name, args]) =>
          `${String(name)}:${String((args as Record<string, unknown>).taskId)}`,
      );
    expect(events).toEqual([
      `orchestration_collaboration_start:${runId}-0`,
      `orchestration_collaboration_finish:${runId}-0`,
      `orchestration_collaboration_start:${runId}-1`,
      `orchestration_collaboration_finish:${runId}-1`,
      `orchestration_collaboration_start:${runId}-2`,
      `orchestration_collaboration_finish:${runId}-2`,
    ]);

    const stored = loadCollaborationRuns().find((run) => run.id === runId);
    expect(stored?.stages.map((stage) => stage.status)).toEqual([
      "completed",
      "completed",
      "completed",
    ]);
  });

  it("finishes a failed stage as failed, keeps earlier completed stages and stops later ones", async () => {
    const template: CollaborationTemplate = {
      id: "three-stage-fail",
      name: "Three fail",
      isolation: "shared",
      stages: [
        { role: "plan", backendId: "alpha", prompt: "plan {task}" },
        { role: "execute", backendId: "alpha", prompt: "run {task}" },
        { role: "review", backendId: "alpha", prompt: "review {task}" },
      ],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "fail me",
      backendIds: ["alpha", "alpha", "alpha"],
      isolation: "shared",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(1), WAIT);
    alpha.answer("plan-ok", 0);
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(2), WAIT);
    alpha.fail("stage exploded", 1);
    const result = await runPromise;
    expect(result.error).toContain("stage exploded");
    expect(result.run.stages.map((stage) => stage.status)).toEqual([
      "completed",
      "failed",
      "pending",
    ]);
    expect(result.run.stages[0].output).toBe("plan-ok");
    expect(alpha.prompts).toHaveLength(2);
    const starts = invokeCalls("orchestration_collaboration_start");
    const finishes = invokeCalls("orchestration_collaboration_finish");
    expect(starts).toHaveLength(2);
    expect(finishes).toHaveLength(2);
    expect(finishes[0]).toEqual({
      taskId: `${result.run.id}-0`,
      dispatchId: `${result.run.id}-0-d1`,
      outcome: "succeeded",
      result: "plan-ok",
    });
    expect(finishes[1]).toEqual({
      taskId: `${result.run.id}-1`,
      dispatchId: `${result.run.id}-1-d1`,
      outcome: "failed",
      result: "stage exploded",
    });
    const stored = loadCollaborationRuns().find(
      (run) => run.id === result.run.id,
    );
    expect(stored?.stages.map((stage) => stage.status)).toEqual([
      "completed",
      "failed",
      "pending",
    ]);
    expect(stored?.stages[0].output).toBe("plan-ok");
  });

  it("fails the stage without sending a prompt when orchestration start fails", async () => {
    harness.overrides.set("orchestration_collaboration_start", () => {
      throw new Error("engine start failed");
    });
    const template: CollaborationTemplate = {
      id: "two-stage-start",
      name: "Two",
      isolation: "shared",
      stages: [
        { role: "plan", backendId: "alpha", prompt: "plan {task}" },
        { role: "execute", backendId: "alpha", prompt: "run {task}" },
      ],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const result = await store.getState().runCollaborationTemplate({
      template,
      task: "never send",
      backendIds: ["alpha", "alpha"],
      isolation: "shared",
    });
    expect(result.error).toContain("engine start failed");
    expect(result.run.stages.map((stage) => stage.status)).toEqual([
      "failed",
      "pending",
    ]);
    expect(alpha.prompts).toHaveLength(0);
    expect(invokeCalls("orchestration_collaboration_start")).toHaveLength(1);
    expect(invokeCalls("orchestration_collaboration_finish")).toHaveLength(0);
  });

  it("removes the stage worktree after a successful worktree stage", async () => {
    const template: CollaborationTemplate = {
      id: "worktree-one",
      name: "Worktree",
      isolation: "worktree",
      stages: [{ role: "plan", backendId: "alpha", prompt: "do {task}" }],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "worktree task",
      backendIds: ["alpha"],
      isolation: "worktree",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(1), WAIT);
    const create = invokeCalls("workspace_git_worktree_create")[0];
    expect(create).toBeTruthy();
    const stagePath = `C:\\work\\.worktrees\\${String(create.name)}`;
    expect(store.getState().workspace).toBe(stagePath);
    // The stage turn is still running: its worktree must stay in place.
    expect(invokeCalls("workspace_git_worktree_remove")).toHaveLength(0);
    alpha.answer("worktree done", 0);
    const result = await runPromise;
    expect(result.error).toBeUndefined();
    expect(result.run.stages[0].status).toBe("completed");
    expect(invokeCalls("workspace_git_worktree_remove")).toEqual([
      { workspace: "C:\\work", path: stagePath },
    ]);
    expect(harness.activeWorkspace).toBe("C:\\work");
    expect(store.getState().workspace).toBe("C:\\work");
  });

  it("captures the stage's change stat before removing its worktree (FR-012)", async () => {
    const template: CollaborationTemplate = {
      id: "worktree-change",
      name: "Worktree change",
      isolation: "worktree",
      stages: [{ role: "execute", backendId: "alpha", prompt: "do {task}" }],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "change task",
      backendIds: ["alpha"],
      isolation: "worktree",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(1), WAIT);
    alpha.answer("edited files", 0);
    const result = await runPromise;
    expect(result.error).toBeUndefined();
    const change = result.run.stages[0].change;
    // The mock diff_stat returns 2 files, so the captured change is real.
    expect(change?.kind).toBe("captured");
    if (change?.kind !== "captured") throw new Error("change not captured");
    expect(change.changedFiles).toBe(2);
    expect(change.added).toBe(15);
    expect(change.files[1].untracked).toBe(true);
    expect(change.truncated).toBe(false);
    // The diff_stat must run BEFORE the worktree is removed.
    const diffCalls = invokeCalls("workspace_git_worktree_diff_stat");
    expect(diffCalls).toHaveLength(1);
    expect(diffCalls[0].base).toBe("abc1234");
    // FR-014: the execute stage's preserved worktree is committed BEFORE the
    // run-end removal, so the branch keeps the commit (remove runs once).
    expect(invokeCalls("workspace_git_worktree_commit")).toHaveLength(1);
    expect(invokeCalls("workspace_git_worktree_remove")).toHaveLength(1);
  });

  it("reports none honestly when the stage leaves no change (FR-012)", async () => {
    harness.overrides.set("workspace_git_worktree_diff_stat", () => ({
      files: [],
      changed_files: 0,
      added: 0,
      removed: 0,
      truncated: false,
    }));
    const template: CollaborationTemplate = {
      id: "worktree-nochange",
      name: "Worktree no change",
      isolation: "worktree",
      stages: [{ role: "execute", backendId: "alpha", prompt: "do {task}" }],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "no change task",
      backendIds: ["alpha"],
      isolation: "worktree",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(1), WAIT);
    alpha.answer("just talked, no files touched", 0);
    const result = await runPromise;
    expect(result.error).toBeUndefined();
    expect(result.run.stages[0].change).toEqual({ kind: "none" });
    // A no-change execute stage is removed immediately; no commit is made.
    expect(invokeCalls("workspace_git_worktree_commit")).toHaveLength(0);
  });

  it("keeps the worktree when commit fails and records the reason (FR-014)", async () => {
    harness.overrides.set("workspace_git_worktree_commit", () => {
      throw new Error("模拟提交失败");
    });
    const template: CollaborationTemplate = {
      id: "worktree-commit-fail",
      name: "Worktree commit fail",
      isolation: "worktree",
      stages: [{ role: "execute", backendId: "alpha", prompt: "do {task}" }],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "commit fail task",
      backendIds: ["alpha"],
      isolation: "worktree",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(1), WAIT);
    alpha.answer("edited files", 0);
    const result = await runPromise;
    expect(result.error).toBeUndefined();
    // Commit failed → the worktree is NOT removed (现场保留), and the stage
    // change now carries an unavailable reason instead of the captured stats.
    expect(invokeCalls("workspace_git_worktree_commit")).toHaveLength(1);
    expect(invokeCalls("workspace_git_worktree_remove")).toHaveLength(0);
    const change = result.run.stages[0].change;
    expect(change?.kind).toBe("unavailable");
  });

  it("removes the stage worktree after failure and ignores remove errors", async () => {
    harness.overrides.set("workspace_git_worktree_remove", () => {
      throw new Error("remove failed");
    });
    const failureTemplate: CollaborationTemplate = {
      id: "worktree-fail",
      name: "Worktree fail",
      isolation: "worktree",
      stages: [{ role: "plan", backendId: "alpha", prompt: "do {task}" }],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const failedRun = store.getState().runCollaborationTemplate({
      template: failureTemplate,
      task: "fail worktree",
      backendIds: ["alpha"],
      isolation: "worktree",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(1), WAIT);
    alpha.fail("worktree stage failed", 0);
    const failed = await failedRun;
    expect(failed.error).toContain("worktree stage failed");
    expect(failed.run.stages[0].status).toBe("failed");
    expect(invokeCalls("workspace_git_worktree_remove")).toHaveLength(1);
    expect(store.getState().workspace).toBe("C:\\work");

    const successTemplate: CollaborationTemplate = {
      id: "worktree-remove-failure",
      name: "Worktree remove failure",
      isolation: "worktree",
      stages: [{ role: "plan", backendId: "alpha", prompt: "do {task}" }],
    };
    const successRun = store.getState().runCollaborationTemplate({
      template: successTemplate,
      task: "survive remove failure",
      backendIds: ["alpha"],
      isolation: "worktree",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(2), WAIT);
    alpha.answer("still completed", 1);
    const succeeded = await successRun;
    expect(succeeded.error).toBeUndefined();
    expect(succeeded.run.stages[0].status).toBe("completed");
    expect(succeeded.run.stages[0].output).toBe("still completed");
    expect(invokeCalls("workspace_git_worktree_remove")).toHaveLength(2);
  });

  it("does not remove worktrees in shared workspace mode", async () => {
    const template: CollaborationTemplate = {
      id: "shared-one",
      name: "Shared",
      isolation: "shared",
      stages: [{ role: "plan", backendId: "alpha", prompt: "do {task}" }],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "shared task",
      backendIds: ["alpha"],
      isolation: "shared",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(1), WAIT);
    alpha.answer("shared done", 0);
    const result = await runPromise;
    expect(result.run.stages[0].status).toBe("completed");
    expect(invokeCalls("workspace_git_worktree_create")).toHaveLength(0);
    expect(invokeCalls("workspace_git_worktree_remove")).toHaveLength(0);
  });

  it("cancels immediately, preserves the record against a late send, and allows a new run", async () => {
    const template: CollaborationTemplate = {
      id: "cancel-three",
      name: "Cancel",
      isolation: "worktree",
      stages: [
        { role: "plan", backendId: "alpha", prompt: "plan {task}" },
        { role: "execute", backendId: "alpha", prompt: "execute {task}" },
        { role: "review", backendId: "alpha", prompt: "review {task}" },
      ],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "cancel me",
      backendIds: ["alpha", "alpha", "alpha"],
      isolation: "worktree",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(1), WAIT);
    const runId = loadCollaborationRuns()[0].id;
    let resolved = false;
    void runPromise.then(() => {
      resolved = true;
    });

    store.getState().cancelCollaboration();
    const immediate = loadCollaborationRuns().find((run) => run.id === runId);
    expect(immediate?.stages.map((stage) => stage.status)).toEqual([
      "cancelled",
      "cancelled",
      "cancelled",
    ]);
    const finishedAt = immediate?.stages[0].finishedAt;
    expect(typeof finishedAt).toBe("number");
    expect(alpha.prompts[0].settled).toBe(false);
    expect(alpha.cancelledSessions.length).toBeGreaterThanOrEqual(1);
    expect(invokeCalls("workspace_git_worktree_remove")).toHaveLength(0);
    await vi.waitFor(() => {
      expect(invokeCalls("orchestration_collaboration_cancel")).toEqual([
        { taskId: `${runId}-0` },
      ]);
    }, WAIT);
    expect(resolved).toBe(false);

    alpha.answer("too late", 0);
    const result = await runPromise;
    expect(result.run.stages.map((stage) => stage.status)).toEqual([
      "cancelled",
      "cancelled",
      "cancelled",
    ]);
    expect(result.run.stages[0].finishedAt).toBe(finishedAt);
    expect(alpha.prompts).toHaveLength(1);
    expect(invokeCalls("orchestration_collaboration_start")).toHaveLength(1);
    expect(invokeCalls("orchestration_collaboration_finish")).toHaveLength(0);
    expect(invokeCalls("workspace_git_worktree_remove")).toHaveLength(1);
    const stored = loadCollaborationRuns().find((run) => run.id === runId);
    expect(stored?.stages.map((stage) => stage.status)).toEqual([
      "cancelled",
      "cancelled",
      "cancelled",
    ]);
    expect(stored?.stages[0].finishedAt).toBe(finishedAt);
    expect(store.getState().workspace).toBe("C:\\work");

    const nextTemplate: CollaborationTemplate = {
      id: "after-cancel",
      name: "After cancel",
      isolation: "shared",
      stages: [{ role: "plan", backendId: "alpha", prompt: "again {task}" }],
    };
    const nextRun = store.getState().runCollaborationTemplate({
      template: nextTemplate,
      task: "restart",
      backendIds: ["alpha"],
      isolation: "shared",
    });
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(2), WAIT);
    alpha.answer("restarted", 1);
    const next = await nextRun;
    expect(next.error).toBeUndefined();
    expect(next.run.stages[0].status).toBe("completed");
    expect(next.run.stages[0].output).toBe("restarted");
  });

  it("restores the original backend and workspace after the run", async () => {
    const template: CollaborationTemplate = {
      id: "beta-stage",
      name: "Beta",
      isolation: "shared",
      stages: [{ role: "execute", backendId: "beta", prompt: "go {task}" }],
    };
    const store = makeStore();
    await store.getState().init();
    const originalReset = store.getState().resetBackend;
    const resetSpy = vi.fn(() => originalReset());
    store.setState({ resetBackend: resetSpy });
    const beta = connectionFor("beta");
    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "switch backend",
      backendIds: ["beta"],
      isolation: "shared",
    });
    await vi.waitFor(() => expect(beta.prompts.length).toBe(1), WAIT);
    expect(harness.activeId).toBe("beta");
    beta.answer("beta done", 0);
    const result = await runPromise;
    expect(result.error).toBeUndefined();
    expect(harness.activeId).toBe("alpha");
    expect(store.getState().workspace).toBe("C:\\work");
    const selects = invokeCalls("backend_select").map((args) => args.id);
    expect(selects).toContain("beta");
    expect(selects.at(-1)).toBe("alpha");
    expect(resetSpy.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it("cancels a single stage while keeping the other stages running (AC-004)", async () => {
    const template: CollaborationTemplate = {
      id: "cancel-one",
      name: "Cancel one",
      isolation: "worktree",
      stages: [
        { role: "plan", backendId: "alpha", prompt: "plan {task}" },
        { role: "execute", backendId: "alpha", prompt: "execute {task}" },
        { role: "review", backendId: "alpha", prompt: "review {task}" },
      ],
    };
    const store = makeStore();
    await store.getState().init();
    const alpha = connectionFor("alpha");
    const runPromise = store.getState().runCollaborationTemplate({
      template,
      task: "cancel stage 1",
      backendIds: ["alpha", "alpha", "alpha"],
      isolation: "worktree",
    });
    // Stage 1 (plan) starts and sends its prompt.
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(1), WAIT);
    alpha.answer("plan output", 0);
    // Now stage 2 (execute) starts and sends its prompt.
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(2), WAIT);
    // Cancel the execute stage (index 1) while it is running.
    store.getState().cancelCollaborationStage(1);
    // Answer stage 2's prompt so its send() resolves and the cancel check fires.
    alpha.answer("cancelled execute", 1);
    const runId = loadCollaborationRuns()[0].id;
    const afterCancel = loadCollaborationRuns().find((run) => run.id === runId);
    // Stage 2 is cancelled immediately; stage 3 stays pending.
    expect(afterCancel?.stages[1].status).toBe("cancelled");
    expect(afterCancel?.stages[2].status).toBe("pending");
    // Stage 3 (review) still runs after stage 2 was cancelled.
    await vi.waitFor(() => expect(alpha.prompts.length).toBe(3), WAIT);
    alpha.answer("review output", 2);
    const result = await runPromise;
    expect(result.run.stages.map((s) => s.status)).toEqual([
      "completed",
      "cancelled",
      "completed",
    ]);
  });
});
