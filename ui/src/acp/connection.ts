import { client, methods } from "@agentclientprotocol/sdk/unstable";
import { isTauri } from "@tauri-apps/api/core";

// @tauri-apps/api assumes window.__TAURI_INTERNALS__ exists; declare it
// optional so the type checker passes in browser/CI environments.
declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

import type {
  ContentBlock,
  CreateElicitationRequest,
  CreateElicitationResponse,
  DeleteSessionResponse,
  ForkSessionResponse,
  InitializeResponse,
  ListSessionsResponse,
  LoadSessionResponse,
  McpServer,
  NewSessionResponse,
  PromptResponse,
  RequestPermissionRequest,
  RequestPermissionResponse,
  ResumeSessionResponse,
  SessionNotification,
  SetSessionConfigOptionResponse,
  SetSessionModeResponse,
} from "@agentclientprotocol/sdk/unstable";
import { createWebSocketStream, type AcpSocket } from "./stream";
import { usableAcpUrl } from "../bootstrap";
import {
  scheduleRecipe,
  type CreateScheduleInput,
  type RunScheduleResult,
  type ScheduledJob,
} from "../schedules";
import {
  getPromptLanguage,
  getToolCallTitlesEnabled,
} from "../preferences";
import { getLanguage, translate } from "../i18n";
import {
  promptLanguageInstruction,
  systemPromptTransport,
} from "../promptLanguage";
import {
  type RecipeDefinition,
  type RecipeEntry,
} from "../recipes";
import type { ExtensionList, GooseExtension } from "../extensions";
import type { SkillEntry, SkillInput } from "../skills";
import type { GooseApp } from "../apps";
import type { SlashCommand } from "../slashCommands";
import { redactText } from "../redaction";

export interface ConnectOptions {
  acpUrl: string;
  token: string;
  WebSocketImpl?: typeof WebSocket;
  retryDelayMs?: number;
  connectTimeoutMs?: number;
  /** Dial attempts for a direct `connectAcp` call (default 20). The store
   * passes 1 so its own retry loop is the single retry budget (FR-004). */
  connectAttempts?: number;
  /** Timeout for control-plane requests; `prompt` is excluded and governed by
   * the prompt activity watchdog instead. Default 30s. */
  requestTimeoutMs?: number;
  /** Cancellation signal for the connection and its pending control requests. */
  signal?: AbortSignal;
}

const DEFAULT_REQUEST_TIMEOUT_MS = 30_000;
const DEFAULT_CONNECT_ATTEMPTS = 20;

function cancelledError(): Error {
  return new Error(translate("连接已取消"));
}

function waitDelay(ms: number, signal?: AbortSignal): Promise<void> {
  if (!signal) return new Promise((resolve) => setTimeout(resolve, ms));
  return new Promise((resolve, reject) => {
    if (signal.aborted) {
      reject(cancelledError());
      return;
    }
    const onAbort = () => {
      clearTimeout(timer);
      reject(cancelledError());
    };
    const timer = setTimeout(() => {
      signal.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    signal.addEventListener("abort", onAbort, { once: true });
  });
}

export type ToolPermissionLevel =
  | "always_allow"
  | "ask_before"
  | "never_allow";

export interface ToolListItem {
  name: string;
  description: string;
  parameters: string[];
  permission?: ToolPermissionLevel;
  inputSchema: unknown;
  outputSchema?: unknown;
}

export interface AgentMention {
  name: string;
  description: string;
  sourceType: string;
  sourcePath?: string;
  mention: string;
}

export type ContextCategory =
  | "system_prompt"
  | "extension_instructions"
  | "additional_instructions"
  | "turn_context"
  | "tool_definitions"
  | "compaction_summary"
  | "messages";

export interface ContextPart {
  label: string;
  source?: string;
  tokenCount: number;
  contentPreview?: string;
}

export interface ContextSegment {
  category: ContextCategory;
  label: string;
  source?: string;
  tokenCount: number;
  contentPreview?: string;
  parts?: ContextPart[];
}

export interface ContextReportModel {
  provider?: string;
  modelName: string;
  contextLimit: number;
}

export interface ContextReport {
  model: ContextReportModel;
  totalTokens: number;
  segments: ContextSegment[];
  providerManagesContext: boolean;
  autoCompactionPending: boolean;
}

/**
 * Empty acknowledgement returned by goose `_goose/unstable/*` mutating
 * requests (`EmptyResponse {}` on the Rust side).
 */
export type EmptyResponse = Record<string, never>;

/** Response from `_goose/unstable/session/steer`. */
export interface SteerSessionResponse {
  runId: string;
  messageId: string;
}

/**
 * Report returned by `_goose/unstable/diagnostics/get`; the backend-defined
 * JSON object is only read defensively by the diagnostics UI.
 */
export type DiagnosticsReport = Record<string, unknown>;

export interface AcpConnection {
  initialize(): Promise<InitializeResponse>;
  listSessions(cwd: string): Promise<ListSessionsResponse>;
  listAllSessions?: () => Promise<ListSessionsResponse>;
  searchSessions?: (query: string) => Promise<ListSessionsResponse>;
  newSession(
    cwd: string,
    mcpServers?: McpServer[],
    recipeId?: string,
    siduoThreadId?: string,
  ): Promise<NewSessionResponse>;
  loadSession(
    sessionId: string,
    cwd: string,
    mcpServers?: McpServer[],
    siduoThreadId?: string,
  ): Promise<LoadSessionResponse>;
  resumeSession?: (
    sessionId: string,
    cwd: string,
    mcpServers?: McpServer[],
    siduoThreadId?: string,
  ) => Promise<ResumeSessionResponse>;
  forkSession?: (
    sessionId: string,
    cwd: string,
    keepThroughMessageId?: string,
  ) => Promise<ForkSessionResponse>;
  prompt(
    sessionId: string,
    prompt: string | ContentBlock[],
  ): Promise<PromptResponse>;
  cancel(sessionId: string): Promise<void>;
  setMode(sessionId: string, modeId: string): Promise<SetSessionModeResponse>;
  applyPromptLanguage?(sessionId: string): Promise<void>;
  setConfigOption(
    sessionId: string,
    configId: string,
    value: string,
  ): Promise<SetSessionConfigOptionResponse>;
  deleteSession?: (sessionId: string) => Promise<DeleteSessionResponse>;
  truncateLastUser?: (sessionId: string) => Promise<EmptyResponse>;
  steer?: (
    sessionId: string,
    prompt: string | ContentBlock[],
    expectedRunId: string,
  ) => Promise<SteerSessionResponse>;
  archiveSession?: (sessionId: string) => Promise<EmptyResponse>;
  unarchiveSession?: (sessionId: string) => Promise<EmptyResponse>;
  renameSession?: (sessionId: string, title: string) => Promise<EmptyResponse>;
  updateSessionWorkingDir?: (
    sessionId: string,
    workingDir: string,
  ) => Promise<EmptyResponse>;
  exportSession?: (
    sessionId: string,
    format: "markdown" | "json",
  ) => Promise<string>;
  suggestQuestion?: (
    sessionId: string,
    context: string,
  ) => Promise<string | null>;
  listTools?: (sessionId: string) => Promise<ToolListItem[]>;
  listAgentMentions?: (options: {
    cwd?: string;
    sessionId?: string;
  }) => Promise<AgentMention[]>;
  setToolPermissions?: (
    entries: Array<{ toolName: string; permission: ToolPermissionLevel }>,
  ) => Promise<EmptyResponse>;
  getContextReport?: (sessionId: string) => Promise<ContextReport>;
  dictationConfig?: () => Promise<{
    providers: Record<
      string,
      {
        configured: boolean;
        description?: string;
        selectedModel?: string;
      }
    >;
  }>;
  transcribeDictation?: (
    audio: string,
    mimeType: string,
    provider: string,
  ) => Promise<string>;
  getDiagnostics?: (
    sessionId: string,
    level: "summary" | "full",
  ) => Promise<DiagnosticsReport>;
  listSchedules?: () => Promise<ScheduledJob[]>;
  createSchedule?: (input: CreateScheduleInput) => Promise<ScheduledJob>;
  updateSchedule?: (scheduleId: string, cron: string) => Promise<ScheduledJob>;
  deleteSchedule?: (scheduleId: string) => Promise<EmptyResponse>;
  pauseSchedule?: (scheduleId: string) => Promise<EmptyResponse>;
  unpauseSchedule?: (scheduleId: string) => Promise<EmptyResponse>;
  runScheduleNow?: (scheduleId: string) => Promise<RunScheduleResult>;
  listScheduleSessions?: (
    scheduleId: string,
    limit: number,
  ) => Promise<ListSessionsResponse>;
  listRecipes?: () => Promise<RecipeEntry[]>;
  saveRecipe?: (recipe: RecipeDefinition, id?: string) => Promise<{ id: string }>;
  decodeRecipe?: (deeplink: string) => Promise<RecipeDefinition>;
  encodeRecipe?: (recipe: RecipeDefinition) => Promise<string>;
  recipeToYaml?: (recipe: RecipeDefinition) => Promise<string>;
  parseRecipe?: (content: string) => Promise<RecipeDefinition>;
  deleteRecipe?: (id: string) => Promise<EmptyResponse>;
  listExtensions?: () => Promise<ExtensionList>;
  setExtensionEnabled?: (
    configKey: string,
    enabled: boolean,
  ) => Promise<EmptyResponse>;
  addExtension?: (
    extension: GooseExtension,
    enabled: boolean,
  ) => Promise<EmptyResponse>;
  removeExtension?: (configKey: string) => Promise<EmptyResponse>;
  listSkills?: (projectDir: string) => Promise<SkillEntry[]>;
  listSkillLayers?: (projectDir: string) => Promise<SkillEntry[]>;
  createSkill?: (input: SkillInput, projectDir: string) => Promise<SkillEntry>;
  updateSkill?: (
    entry: SkillEntry,
    input: Omit<SkillInput, "global">,
  ) => Promise<SkillEntry>;
  deleteSkill?: (entry: SkillEntry) => Promise<EmptyResponse>;
  exportSkill?: (
    entry: SkillEntry,
  ) => Promise<{ json: string; filename: string }>;
  importSkill?: (
    data: string,
    projectDir: string,
    global: boolean,
  ) => Promise<SkillEntry[]>;
  listApps?: () => Promise<GooseApp[]>;
  importApp?: (html: string) => Promise<{ name: string; message: string }>;
  exportApp?: (name: string) => Promise<string>;
  deleteApp?: (name: string) => Promise<{ name: string; message: string }>;
  listSlashCommands?: (
    cwd: string,
    sessionId?: string,
  ) => Promise<SlashCommand[]>;
  onSessionUpdate(handler: (notification: SessionNotification) => void): void;
  /** Slash commands advertised by the backend over the ACP standard update. */
  sessionAvailableCommands?(sessionId?: string): SlashCommand[];
  onCustomNotification?(handler: (params: unknown) => void): void;
  /** A `forbidden` governance decision already answered upstream (FR-008). */
  onGovernanceBlocked?(handler: (params: unknown) => void): void;
  onPermissionRequest(
    handler: (
      request: RequestPermissionRequest,
    ) => Promise<RequestPermissionResponse>,
  ): void;
  onElicitationRequest?(
    handler: (
      request: CreateElicitationRequest,
    ) => Promise<CreateElicitationResponse>,
  ): void;
  onClosed(handler: () => void): void;
  close(): void;
}

/** JSON-RPC error code for "The method does not exist / is not available". */
const METHOD_NOT_FOUND_CODE = -32601;

/**
 * Bridge notification for a `forbidden` decision it already answered upstream
 * (`governance::bridge::BLOCKED_METHOD`). Carries `ruleId`/`reasonKey`/
 * `intentHash`, never the command text.
 */
export const GOVERNANCE_BLOCKED_METHOD = "_siduo/governance/blocked";

export type SafeRequestResult<T> =
  | { supported: true; result: T }
  | { supported: false };

/**
 * Runs a backend call that only some agents implement (FR-007).
 *
 * A rejection whose error carries JSON-RPC `code: -32601` resolves to
 * `{ supported: false }`, so callers can hide the entry point instead of
 * letting the failure bubble up as a global error. Anything else — server
 * errors, cancels (`-32800`), plain throws — is rethrown untouched.
 *
 * `code` is duck-typed rather than checked with `instanceof RequestError`:
 * the SDK class may be duplicated across module copies, and the check must
 * also cover non-`Error` JSON-RPC payloads. A string `"-32601"` does not
 * match. Recording the capability probe stays the caller's job (T016), since
 * only the call site knows which `CapabilityId` the request belongs to.
 */
export async function safeRequest<T>(
  run: () => Promise<T>,
): Promise<SafeRequestResult<T>> {
  try {
    return { supported: true, result: await run() };
  } catch (error) {
    if (
      typeof error === "object" &&
      error !== null &&
      (error as { code?: unknown }).code === METHOD_NOT_FOUND_CODE
    ) {
      return { supported: false };
    }
    throw error;
  }
}

async function openSocket(
  WebSocketCtor: typeof WebSocket,
  url: string,
  protocols: string[] | undefined,
  retryDelayMs: number,
  connectTimeoutMs: number,
  attempts: number = DEFAULT_CONNECT_ATTEMPTS,
  signal?: AbortSignal,
): Promise<AcpSocket> {
  let lastError: unknown = new Error("websocket error");

  for (let attempt = 0; attempt < attempts; attempt += 1) {
    if (signal?.aborted) throw cancelledError();
    let socket: AcpSocket | null = null;
    try {
      socket = new WebSocketCtor(url, protocols) as unknown as AcpSocket;
      await new Promise<void>((resolve, reject) => {
        let settled = false;
        const timer = setTimeout(() => {
          if (settled) return;
          settled = true;
          reject(new Error("websocket handshake timeout"));
        }, connectTimeoutMs);
        const onAbort = () => settle(cancelledError());
        const settle = (error?: Error) => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          signal?.removeEventListener("abort", onAbort);
          if (error) reject(error);
          else resolve();
        };
        if (signal) {
          if (signal.aborted) onAbort();
          else signal.addEventListener("abort", onAbort, { once: true });
        }
        socket?.addEventListener("open", () => {
          settle();
        });
        socket?.addEventListener("error", () => settle(new Error("websocket error")));
        socket?.addEventListener("close", () =>
          settle(new Error("websocket closed before open")),
        );
      });
      return socket;
    } catch (error) {
      lastError = error;
      socket?.close();
      if (signal?.aborted) throw cancelledError();
      if (attempt + 1 < attempts) await waitDelay(retryDelayMs, signal);
    }
  }

  throw new Error(
    translate("无法连接后端 ACP 桥：{reason}", {
      reason:
        lastError instanceof Error ? lastError.message : "websocket error",
    }),
  );
}

/**
 * C1: Determine the client tier from the current environment.
 * - "full": desktop app (Tauri) or web pairing with full write access
 * - "observer": web/server mode in read-only mode (--read-only or Bootstrap.readOnly)
 * - "remote": reserved for future mobile/remote control clients
 */
function getClientTier(): "full" | "observer" | "remote" {
  // If we're running in Tauri, it's the full desktop app.
  if (isTauri()) {
    return "full";
  }
  // Web mode: check if read-only is set in the bootstrap.
  // The bootstrap is loaded at startup; readOnly=true means observer tier.
  const bootstrap = (window as unknown as { siduoBootstrap?: { readOnly?: boolean } })
    .siduoBootstrap;
  if (bootstrap?.readOnly) {
    return "observer";
  }
  // Default: full (web with write access, or future explicit remote clients).
  return "full";
}

export async function connectAcp(options: ConnectOptions): Promise<AcpConnection> {
  // Validated before `new URL`: an empty `acp_url` is a real backend state, and
  // neither this constructor nor the WebSocket below may put its English
  // TypeError on the banner (F-3).
  const acpUrl = usableAcpUrl(options.acpUrl);
  const parsed = new URL(acpUrl);
  const ticketAuth = parsed.hash === "#ticket-auth";
  if (ticketAuth) parsed.hash = "";
  const url = ticketAuth
    ? parsed.toString()
    : `${acpUrl}?token=${encodeURIComponent(options.token)}`;
  const protocols = ticketAuth
    ? [`siduo-ticket.${options.token}`]
    : undefined;
  const WebSocketCtor = options.WebSocketImpl ?? WebSocket;
  const retryDelay = options.retryDelayMs ?? 300;
  const connectTimeout = options.connectTimeoutMs ?? 5_000;
  const socket = await openSocket(
    WebSocketCtor,
    url,
    protocols,
    retryDelay,
    connectTimeout,
    options.connectAttempts ?? DEFAULT_CONNECT_ATTEMPTS,
    options.signal,
  );

  const stream = createWebSocketStream(socket);

let updateHandler = (_notification: SessionNotification) => {};
const sessionCommands = new Map<string, SlashCommand[]>();
  let customNotificationHandler = (_params: unknown) => {};
  let governanceBlockedHandler = (_params: unknown) => {};
  let permissionHandler: (
    request: RequestPermissionRequest,
  ) => Promise<RequestPermissionResponse> = async () => ({
    outcome: { outcome: "cancelled" },
  });
  let elicitationHandler: (
    request: CreateElicitationRequest,
  ) => Promise<CreateElicitationResponse> = async () => ({
    action: "cancel",
  });
  let closedHandler = () => {};
  let notified = false;

  const notifyClosed = () => {
    if (notified) return;
    notified = true;
    closedHandler();
  };

  const conn = client({ name: "Siduo" })
    .onRequest(methods.client.session.requestPermission, ({ params }) =>
      permissionHandler(params),
    )
    .onRequest(methods.client.elicitation.create, ({ params }) =>
      elicitationHandler(params),
    )
    .onNotification(methods.client.session.update, ({ params }) => {
      if (!params || typeof params !== "object") return;
      const update = (
        params as {
          sessionId?: unknown;
          update?: {
            sessionUpdate?: string;
            availableCommands?: Array<{
              name: string;
              description: string;
              input?: { hint?: string } | null;
            }>;
          };
        }
      ).update;
      if (update?.sessionUpdate === "available_commands_update") {
        const sessionId = params.sessionId;
        if (typeof sessionId === "string") {
          sessionCommands.set(
            sessionId,
            (update.availableCommands ?? []).map((command) => ({
              name: command.name,
              description: command.description,
              inputHint: command.input?.hint ?? null,
            })),
          );
        }
      }
      updateHandler(params);
    })
    .onNotification("*", ({ method, params }) => {
      if (method === "_goose/unstable/session/update") {
        customNotificationHandler(params);
      } else if (method === GOVERNANCE_BLOCKED_METHOD) {
        governanceBlockedHandler(params);
      }
    })
    .connect(stream);
  const requestTimeoutMs =
    options.requestTimeoutMs ?? DEFAULT_REQUEST_TIMEOUT_MS;
  const connectionSignal = options.signal;
  const rawAgentRequest = conn.agent.request.bind(conn.agent) as unknown as <
    T = unknown,
    P = unknown,
  >(
    method: string,
    params?: P,
    requestOptions?: {
      cancellationSignal?: AbortSignal;
      stopWaitingOnCancel?: boolean;
    },
  ) => Promise<T>;
  /**
   * Control-plane request (FR-004): every request except `prompt` gets a
   * timeout and honours the connection cancellation signal. Aborting the
   * signal also sends `$/cancel_request` (stopWaitingOnCancel) and stops
   * waiting for the peer's response.
   */
  const controlRequest = <T = Record<string, unknown>, P = unknown>(
    method: string,
    params?: P,
    timeoutMs: number = requestTimeoutMs,
  ): Promise<T> => {
    const controller = new AbortController();
    let timedOut = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const onAbort = () => controller.abort();
    if (connectionSignal) {
      if (connectionSignal.aborted) controller.abort();
      else connectionSignal.addEventListener("abort", onAbort, { once: true });
    }
    if (timeoutMs > 0) {
      timer = setTimeout(() => {
        timedOut = true;
        controller.abort();
      }, timeoutMs);
    }
    const settle = () => {
      if (timer !== null) clearTimeout(timer);
      connectionSignal?.removeEventListener("abort", onAbort);
    };
    return rawAgentRequest<T, P>(method, params, {
      cancellationSignal: controller.signal,
      stopWaitingOnCancel: true,
    }).then(
      (result) => {
        settle();
        return result;
      },
      (error) => {
        settle();
        if (timedOut) {
          const timeoutError = new Error(
            translate("后端请求超时：{method}", { method }),
          ) as Error & { code?: string };
          timeoutError.code = "REQUEST_TIMEOUT";
          throw timeoutError;
        }
        throw error;
      },
    );
  };
  let handshake: InitializeResponse | null = null;

  const promptInstruction = () =>
    promptLanguageInstruction(getPromptLanguage(), getLanguage());
  const promptTransport = () =>
    systemPromptTransport(handshake?.agentCapabilities ?? null);
  const standardSystemPrompt = (text: string) => ({
    mode: "append" as const,
    content: [{ type: "text" as const, text }],
  });
  const setGoosePrompt = (sessionId: string, text: string) =>
    controlRequest<EmptyResponse, Record<string, unknown>>(
      "_goose/unstable/session/system-prompt/set",
      {
        sessionId,
        mode: "append",
        key: "siduo-language",
        text,
      },
    );

  socket.addEventListener("close", notifyClosed);
  void conn.closed.then(notifyClosed).catch(() => {});

  return {
    initialize: async () => {
      handshake = await controlRequest<InitializeResponse>(
        methods.agent.initialize,
        {
        protocolVersion: 1,
        clientCapabilities: {
          fs: { readTextFile: false, writeTextFile: false },
          terminal: false,
          elicitation: { form: {} },
          _meta: {
            goose: {
              customNotifications: true,
              toolCallLabelEnrichment: getToolCallTitlesEnabled(),
              toolCallLabelLanguage: getLanguage(),
            },
            // C1: client tier declaration — full (desktop), observer (read-only web),
            // or remote (mobile/remote control). The backend computes
            // grantedCapabilities from this tier.
            clientTier: getClientTier(),
          },
        },
        clientInfo: { name: "Siduo", version: __APP_VERSION__ },
        },
      );
      return handshake;
    },
    listSessions: (cwd) =>
      controlRequest<ListSessionsResponse>(methods.agent.session.list, { cwd }),
    listAllSessions: () =>
      controlRequest<ListSessionsResponse>(methods.agent.session.list, {}),
    searchSessions: (query) =>
      controlRequest<ListSessionsResponse>(methods.agent.session.list, {
        _meta: { query },
      }),
    newSession: async (cwd, mcpServers = [], recipeId, siduoThreadId) => {
      const instruction = promptInstruction();
      const transport = promptTransport();
      const created = await controlRequest<NewSessionResponse>(
        methods.agent.session.new,
        {
          cwd,
          mcpServers,
          ...(instruction && transport === "standard"
            ? { systemPrompt: standardSystemPrompt(instruction) }
            : {}),
          ...(recipeId || siduoThreadId
            ? {
                _meta: {
                  ...(recipeId ? { recipeId } : {}),
                  ...(siduoThreadId
                    ? { siduo: { threadId: siduoThreadId } }
                    : {}),
                },
              }
            : {}),
        } as never,
      );
      if (instruction && transport === "goose") {
        try {
          await setGoosePrompt(created.sessionId, instruction);
        } catch {
          // Best effort: the language preference never blocks a session.
        }
      }
      return created;
    },
    loadSession: async (
      sessionId,
      cwd,
      mcpServers = [],
      siduoThreadId,
    ) => {
      const instruction = promptInstruction();
      const transport = promptTransport();
      const loaded = await controlRequest<LoadSessionResponse>(
        methods.agent.session.load,
        {
          sessionId,
          cwd,
          mcpServers,
          ...(siduoThreadId
            ? { _meta: { siduo: { threadId: siduoThreadId } } }
            : {}),
          ...(instruction && transport === "standard"
            ? { systemPrompt: standardSystemPrompt(instruction) }
            : {}),
        } as never,
      );
      if (transport === "goose") {
        try {
          // Empty text clears the stored instruction when the preference is off.
          await setGoosePrompt(sessionId, instruction ?? "");
        } catch {
          // Best effort: loading a session must not fail on the preference.
        }
      }
      return loaded;
    },
    resumeSession: async (
      sessionId,
      cwd,
      mcpServers = [],
      siduoThreadId,
    ) => {
      const instruction = promptInstruction();
      const transport = promptTransport();
      const resumed = await controlRequest<ResumeSessionResponse>(
        methods.agent.session.resume,
        {
          sessionId,
          cwd,
          mcpServers,
          ...(siduoThreadId
            ? { _meta: { siduo: { threadId: siduoThreadId } } }
            : {}),
          ...(instruction && transport === "standard"
            ? { systemPrompt: standardSystemPrompt(instruction) }
            : {}),
        },
      );
      if (transport === "goose") {
        try {
          await setGoosePrompt(sessionId, instruction ?? "");
        } catch {
          // Best effort: resuming a session must not fail on the preference.
        }
      }
      return resumed;
    },
    applyPromptLanguage: async (sessionId) => {
      if (promptTransport() !== "goose") return;
      await setGoosePrompt(sessionId, promptInstruction() ?? "");
    },
    forkSession: (sessionId, cwd, keepThroughMessageId) =>
      controlRequest<ForkSessionResponse>(methods.agent.session.fork, {
        sessionId,
        cwd,
        ...(keepThroughMessageId
          ? { _meta: { keepThroughMessageId } }
          : {}),
      }),
    prompt: (sessionId, content) =>
      conn.agent.request(methods.agent.session.prompt, {
        sessionId,
        prompt:
          typeof content === "string"
            ? [{ type: "text", text: content }]
            : content,
      }),
    cancel: async (sessionId) => {
      await conn.agent.notify(methods.agent.session.cancel, { sessionId });
    },
    setMode: (sessionId, modeId) =>
      controlRequest<SetSessionModeResponse>(methods.agent.session.setMode, {
        sessionId,
        modeId,
      }),
    setConfigOption: (sessionId, configId, value) =>
      controlRequest<SetSessionConfigOptionResponse>(
        methods.agent.session.setConfigOption,
        {
          sessionId,
          configId,
          value,
        },
      ),
    deleteSession: (sessionId) =>
      controlRequest<DeleteSessionResponse>(methods.agent.session.delete, {
        sessionId,
      }),
    truncateLastUser: (sessionId) =>
      controlRequest<EmptyResponse>(
        "_goose/unstable/session/conversation/truncate_last_user",
        {
          sessionId,
        },
      ),
    steer: (sessionId, content, expectedRunId) =>
      controlRequest<SteerSessionResponse>("_goose/unstable/session/steer", {
        sessionId,
        prompt:
          typeof content === "string"
            ? [{ type: "text", text: content }]
            : content,
        expectedRunId,
      }),
    archiveSession: (sessionId) =>
      controlRequest<EmptyResponse>("_goose/unstable/session/archive", {
        sessionId,
      }),
    unarchiveSession: (sessionId) =>
      controlRequest<EmptyResponse>("_goose/unstable/session/unarchive", {
        sessionId,
      }),
    renameSession: (sessionId, title) =>
      controlRequest<EmptyResponse>("_goose/unstable/session/rename", {
        sessionId,
        title,
      }),
    updateSessionWorkingDir: (sessionId, workingDir) =>
      controlRequest<EmptyResponse>(
        "_goose/unstable/session/working-dir/update",
        {
          sessionId,
          workingDir,
        },
      ),
    exportSession: async (sessionId, format) => {
      const response = await controlRequest<{ data: string }, Record<string, unknown>>(
        "_goose/unstable/session/export",
        { sessionId, format },
        120_000,
      );
      return redactText(response.data);
    },
    suggestQuestion: async (sessionId, context) => {
      const response = await controlRequest<
        { suggestion?: string | null },
        Record<string, unknown>
      >("_goose/unstable/session/suggest", { sessionId, context });
      const suggestion =
        typeof response.suggestion === "string"
          ? response.suggestion.trim()
          : "";
      return suggestion || null;
    },
    listTools: async (sessionId) => {
      const response = await controlRequest<
        { tools: ToolListItem[] },
        Record<string, unknown>
      >("_goose/unstable/tools/list", { sessionId });
      return response.tools ?? [];
    },
    listAgentMentions: async (options) => {
      const response = await controlRequest<
        { agents: AgentMention[] },
        Record<string, unknown>
      >("_goose/unstable/agent-mentions/list", options);
      return response.agents ?? [];
    },
    setToolPermissions: (entries) =>
      controlRequest<EmptyResponse>("_goose/unstable/tools/permissions/set", {
        toolPermissions: entries,
      }),
    getContextReport: (sessionId) =>
      controlRequest<ContextReport, Record<string, unknown>>(
        "_goose/unstable/context/report",
        { sessionId },
      ),
    dictationConfig: () =>
      controlRequest<
        {
          providers: Record<
            string,
            {
              configured: boolean;
              description?: string;
              selectedModel?: string;
            }
          >;
        },
        Record<string, unknown>
      >("_goose/unstable/dictation/config", {}),
    transcribeDictation: async (audio, mimeType, provider) => {
      const response = await controlRequest<
        { text: string },
        Record<string, unknown>
      >(
        "_goose/unstable/dictation/transcribe",
        { audio, mimeType, provider },
        120_000,
      );
      return response.text;
    },
    getDiagnostics: async (sessionId, level) => {
      const response = await controlRequest<
        { report: DiagnosticsReport },
        Record<string, unknown>
      >("_goose/unstable/diagnostics/get", { sessionId, level });
      return response.report;
    },
    listSchedules: async () => {
      const response = await controlRequest<
        { jobs: ScheduledJob[] },
        Record<string, unknown>
      >("_goose/unstable/schedules/list", {});
      return response.jobs;
    },
    createSchedule: async (input) => {
      const response = await controlRequest<
        { job: ScheduledJob },
        Record<string, unknown>
      >("_goose/unstable/schedules/create", {
        id: input.id,
        cron: input.cron,
        recipe: scheduleRecipe(input),
      });
      return response.job;
    },
    updateSchedule: async (scheduleId, cron) => {
      const response = await controlRequest<
        { job: ScheduledJob },
        Record<string, unknown>
      >("_goose/unstable/schedules/update", { scheduleId, cron });
      return response.job;
    },
    deleteSchedule: (scheduleId) =>
      controlRequest<EmptyResponse>("_goose/unstable/schedules/delete", {
        scheduleId,
      }),
    pauseSchedule: (scheduleId) =>
      controlRequest<EmptyResponse>("_goose/unstable/schedules/pause", {
        scheduleId,
      }),
    unpauseSchedule: (scheduleId) =>
      controlRequest<EmptyResponse>("_goose/unstable/schedules/unpause", {
        scheduleId,
      }),
    runScheduleNow: async (scheduleId) => {
      const response = await controlRequest<
        RunScheduleResult,
        Record<string, unknown>
      >("_goose/unstable/schedules/run-now", { scheduleId });
      return response;
    },
    listScheduleSessions: (scheduleId, limit) =>
      controlRequest<ListSessionsResponse>(
        "_goose/unstable/schedules/sessions/list",
        {
          scheduleId,
          limit,
        },
      ),
    listRecipes: async () => {
      const response = await controlRequest<
        { recipes: RecipeEntry[] },
        Record<string, unknown>
      >("_goose/unstable/recipes/list", {});
      return response.recipes;
    },
    saveRecipe: async (recipe, id) => {
      const response = await controlRequest<
        { id: string },
        Record<string, unknown>
      >("_goose/unstable/recipes/save", {
        recipe,
        ...(id ? { id } : {}),
      });
      return { id: response.id };
    },
    decodeRecipe: async (deeplink) => {
      const response = await controlRequest<
        { recipe: RecipeDefinition },
        Record<string, unknown>
      >("_goose/unstable/recipes/decode", { deeplink });
      return response.recipe;
    },
    encodeRecipe: async (recipe) => {
      const response = await controlRequest<
        { deeplink: string },
        Record<string, unknown>
      >("_goose/unstable/recipes/encode", { recipe });
      return response.deeplink;
    },
    recipeToYaml: async (recipe) => {
      const response = await controlRequest<
        { yaml: string },
        Record<string, unknown>
      >("_goose/unstable/recipes/to-yaml", { recipe });
      return response.yaml;
    },
    parseRecipe: async (content) => {
      const response = await controlRequest<
        { recipe: RecipeDefinition },
        Record<string, unknown>
      >("_goose/unstable/recipes/parse", { content });
      return response.recipe;
    },
    deleteRecipe: (id) =>
      controlRequest<EmptyResponse>("_goose/unstable/recipes/delete", { id }),
    listExtensions: async () => {
      const response = await controlRequest<
        ExtensionList,
        Record<string, unknown>
      >("_goose/unstable/config/extensions/list", {});
      return {
        extensions: response.extensions ?? [],
        available: response.available ?? [],
        warnings: response.warnings ?? [],
      };
    },
    setExtensionEnabled: (configKey, enabled) =>
      controlRequest<EmptyResponse>(
        "_goose/unstable/config/extensions/set-enabled",
        {
          configKey,
          enabled,
        },
      ),
    addExtension: (extension, enabled) =>
      controlRequest<EmptyResponse>("_goose/unstable/config/extensions/add", {
        extension,
        enabled,
      }),
    removeExtension: (configKey) =>
      controlRequest<EmptyResponse>(
        "_goose/unstable/config/extensions/remove",
        { configKey },
      ),
    listSkills: async (projectDir) => {
      const response = await controlRequest<
        { sources: SkillEntry[] },
        Record<string, unknown>
      >("_goose/unstable/sources/list", {
        type: "skill",
        projectDir,
        includeProjectSources: false,
      });
      return response.sources;
    },
    listSkillLayers: async (projectDir) => {
      const response = await controlRequest<
        { sources: SkillEntry[] },
        Record<string, unknown>
      >("_goose/unstable/sources/list", {
        type: "skill",
        projectDir,
        includeProjectSources: false,
        includeShadowed: true,
      });
      return response.sources;
    },
    createSkill: async (input, projectDir) => {
      const response = await controlRequest<
        { source: SkillEntry },
        Record<string, unknown>
      >("_goose/unstable/sources/create", {
        type: "skill",
        name: input.name,
        description: input.description,
        content: input.content,
        target: input.global
          ? { scope: "global" }
          : { scope: "projectDir", projectDir },
      });
      return response.source;
    },
    updateSkill: async (entry, input) => {
      const response = await controlRequest<
        { source: SkillEntry },
        Record<string, unknown>
      >("_goose/unstable/sources/update", {
        type: "skill",
        path: entry.path,
        name: input.name,
        description: input.description,
        content: input.content,
      });
      return response.source;
    },
    deleteSkill: (entry) =>
      controlRequest<EmptyResponse>("_goose/unstable/sources/delete", {
        type: "skill",
        path: entry.path,
      }),
    exportSkill: (entry) =>
      controlRequest<
        { json: string; filename: string },
        Record<string, unknown>
      >("_goose/unstable/sources/export", {
        type: "skill",
        path: entry.path,
      }),
    importSkill: async (data, projectDir, global) => {
      const response = await controlRequest<
        { sources: SkillEntry[] },
        Record<string, unknown>
      >("_goose/unstable/sources/import", {
        data,
        target: global
          ? { scope: "global" }
          : { scope: "projectDir", projectDir },
      });
      return response.sources ?? [];
    },
    listApps: async () => {
      const response = await controlRequest<
        { apps: GooseApp[] },
        Record<string, unknown>
      >("_goose/unstable/apps/list", {});
      return response.apps;
    },
    importApp: (html) =>
      controlRequest<
        { name: string; message: string },
        Record<string, unknown>
      >("_goose/unstable/apps/import", { html }),
    exportApp: async (name) => {
      const response = await controlRequest<
        { html: string },
        Record<string, unknown>
      >("_goose/unstable/apps/export", { name });
      return response.html;
    },
    deleteApp: (name) =>
      controlRequest<
        { name: string; message: string },
        Record<string, unknown>
      >("_goose/unstable/apps/delete", { name }),
    listSlashCommands: async (cwd, sessionId) => {
      const response = await controlRequest<
        {
          availableCommands?: Array<{
            name: string;
            description: string;
            input?: { hint?: string } | null;
          }>;
        },
        Record<string, unknown>
      >("_goose/unstable/slash-commands/list", {
        cwd,
        ...(sessionId ? { sessionId } : {}),
      });
      return (response.availableCommands ?? []).map((command) => ({
        name: command.name,
        description: command.description,
        inputHint: command.input?.hint ?? null,
      }));
    },
    onSessionUpdate: (handler) => {
      updateHandler = handler;
    },
    sessionAvailableCommands: (sessionId) =>
      sessionId
        ? (sessionCommands.get(sessionId) ?? [])
        : [...sessionCommands.values()].flat(),
    onCustomNotification: (handler) => {
      customNotificationHandler = handler;
    },
    onGovernanceBlocked: (handler) => {
      governanceBlockedHandler = handler;
    },
    onPermissionRequest: (handler) => {
      permissionHandler = handler;
    },
    onElicitationRequest: (handler) => {
      elicitationHandler = handler;
    },
    onClosed: (handler) => {
      closedHandler = handler;
    },
    close: () => socket.close(),
  };
}
