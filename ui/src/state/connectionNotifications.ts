import type { RequestPermissionResponse, SessionNotification } from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import {
  applyNativeSubagent,
  applyUpdate,
  subagentEvent,
  subagentEventFromPayload,
  type TranscriptItem,
} from "../acp/transcript";
import { localizeEngineNotice } from "../engineNotices";
import { governanceBlockedNotice } from "../governanceBlocked";
import { translate } from "../i18n";
import { publishLocalEvent } from "../localEvents";
import { parseOAuthUrl } from "../mcpAuth";
import { transcriptArchiveContent, writeTranscriptArchive } from "../transcripts";
import { addSessionUsage, mergeBackendUsage, type WireUsage } from "../usage";
import { saveBackendModels } from "../backendModels";
import { subagentAttentionItem, type AttentionItem } from "./attention";
import { retainUnknownUpdate } from "./protocolUpdateRetention";
import { saveSnapshot, takeSnapshot, type SessionSnapshot } from "./sessionSnapshots";
import type {
  ActiveSessionPatch,
  GetState,
  SetState,
} from "./store";

const READ_ONLY_TOOL_KINDS = new Set(["read", "search", "fetch", "think"]);
const SIDE_CHAT_ITEM_UPDATES = new Set([
  "user_message_chunk",
  "agent_message_chunk",
  "agent_thought_chunk",
  "tool_call",
  "tool_call_update",
]);
/**
 * Updates a captured replay leaves to normal handling: they carry live run
 * and context state rather than transcript items.
 */
const OPEN_REPLAY_LIVE_UPDATES = new Set([
  "session_info_update",
  "current_mode_update",
  "usage_update",
  "config_option_update",
  "notice",
]);

/** Update kinds this notification handler or `applyUpdate` knows about. */
const KNOWN_SESSION_UPDATES = new Set([
  "user_message_chunk",
  "agent_message_chunk",
  "agent_thought_chunk",
  "tool_call",
  "tool_call_update",
  "plan",
  "plan_update",
  "plan_removed",
  "available_commands_update",
  "config_option_update",
  "session_info_update",
  "current_mode_update",
  "usage_update",
  "notice",
]);

const BATCH_WINDOW_MS = 16;
const BATCHABLE_TEXT_UPDATES = new Set([
  "user_message_chunk",
  "agent_message_chunk",
  "agent_thought_chunk",
]);

export interface ConnectionNotificationRuntime {
  /** Applies any text chunks still waiting in a batching window. */
  flush(): void;
}

function toolMayWrite(kind: unknown): boolean {
  return typeof kind !== "string" || !READ_ONLY_TOOL_KINDS.has(kind);
}

export interface ConnectionNotificationDeps {
  get: GetState;
  set: SetState;
  uniqueId: (prefix: string) => string;
  openReplayCaptures: Map<string, TranscriptItem[]>;
  replayCaptures: Map<string, TranscriptItem[]>;
  lastActivityBySession: Map<string, number>;
  pendingCheckpoints: Set<string>;
  racedCheckpoints: Set<string>;
  pendingSteerMessages: Set<string>;
  activeRunBySession: Map<string, string>;
  failedSessions: Set<string>;
  runningSessions: Set<string>;
  sessionSnapshots: Map<string, SessionSnapshot>;
  /** Maps an ACP session id to its Siduo thread id for transcript snapshots (P0 T007). */
  threadIdFor?: (sessionId: string, backendId?: string) => string;
  syncRunning: () => void;
  notifyIdle: (sessionId: string, backendId?: string) => void;
  resolvePermissionsForSession: (
    sessionId: string,
    response: RequestPermissionResponse,
    backendId?: string,
  ) => void;
  cancelPendingElicitations?: (
    sessionId?: string,
    backendId?: string,
  ) => void;
  patchActiveSession: (
    sessionId: string | null,
    patch: ActiveSessionPatch,
    backendId?: string,
  ) => void;
  sessionLabel: (sessionId: string, backendId?: string) => string;
  addAttention: (item: AttentionItem) => void;
  /** Notifies orchestration that a session turn ended (FR-014). */
  onTurnEnded?: (sessionId: string, failed: boolean) => void;
  /** Backend that owns this connection, for per-backend usage aggregation. */
  backendId?: string;
  /** Scopes runtime-only maps by backend so equal session ids never collide. */
  runtimeKey?: (sessionId: string) => string;
  /** True while this connection's backend is the one shown in the UI. */
  isActiveBackend?: () => boolean;
  /** False once this connection was discarded or replaced in the pool. */
  isCurrentConnection?: () => boolean;
}

const CONTEXT_COMPACTED_TEXT = "上下文已压缩";

export function registerConnectionNotifications(
  conn: AcpConnection,
  deps: ConnectionNotificationDeps,
): ConnectionNotificationRuntime {
  const {
    get,
    set,
    uniqueId,
    openReplayCaptures,
    replayCaptures,
    lastActivityBySession,
    pendingCheckpoints,
    racedCheckpoints,
    pendingSteerMessages,
    activeRunBySession,
    failedSessions,
    runningSessions,
    sessionSnapshots,
    threadIdFor = (sessionId: string) => sessionId,
    syncRunning,
    notifyIdle,
    resolvePermissionsForSession,
    cancelPendingElicitations,
    patchActiveSession,
    sessionLabel,
    addAttention,
    onTurnEnded,
    backendId: connectionBackendId = "bundled",
    runtimeKey,
    isActiveBackend = () => true,
    isCurrentConnection = () => true,
  } = deps;
  const resolveThreadId = (sessionId: string) =>
    threadIdFor(sessionId, connectionBackendId);
  const sessionKey = (sessionId: string) =>
    runtimeKey ? runtimeKey(sessionId) : `${connectionBackendId}:${sessionId}`;

  const processNotificationNow = (notification: SessionNotification) => {
    if (!isCurrentConnection()) return;
    if (
      !notification ||
      typeof notification.sessionId !== "string" ||
      !notification.update ||
      typeof notification.update !== "object"
    ) {
      return;
    }
    const notificationKey = sessionKey(notification.sessionId);
    if (!KNOWN_SESSION_UPDATES.has(notification.update.sessionUpdate)) {
      retainUnknownUpdate(notificationKey, notification.update);
      return;
    }
    if (notification.update.sessionUpdate === "notice") {
      // Live-only channel: never appended to the transcript, snapshots,
      // replay captures or exports. Background sessions keep their view as-is.
      if (!isActiveBackend() || notification.sessionId !== get().currentId) {
        return;
      }
      const title =
        typeof notification.update.title === "string"
          ? notification.update.title.trim()
          : "";
      const description =
        typeof notification.update.description === "string"
          ? notification.update.description.trim()
          : "";
      if (!title && !description) return;
      set({
        notice: description
          ? translate("{title}：{description}", { title, description })
          : title,
      });
      return;
    }
    if (notification.update.sessionUpdate === "available_commands_update") {
      set((state) => ({
        slashCommandsEpoch: (state.slashCommandsEpoch ?? 0) + 1,
      }));
    }
    if (notification.update.sessionUpdate === "current_mode_update") {
      const modeId = (notification.update as { currentModeId?: unknown })
        .currentModeId;
      // Live state only: update the visible session of the active backend.
      // Background sessions keep their own session state and are not treated
      // as unknown updates.
      if (
        typeof modeId === "string" &&
        modeId &&
        isActiveBackend() &&
        notification.sessionId === get().currentId
      ) {
        set((state) => {
          const current =
            state.modes && typeof state.modes === "object"
              ? (state.modes as Record<string, unknown>)
              : {};
          return { modes: { ...current, currentModeId: modeId } };
        });
      }
      return;
    }
    const openReplay = openReplayCaptures.get(notificationKey);
    if (
      openReplay &&
      !OPEN_REPLAY_LIVE_UPDATES.has(notification.update.sessionUpdate)
    ) {
      openReplayCaptures.set(
        notificationKey,
        applyUpdate(openReplay, notification, {
          forceNewUserMessage: false,
          replay: true,
        }),
      );
      return;
    }
    const capture = replayCaptures.get(notificationKey);
    if (capture) {
      replayCaptures.set(
        notificationKey,
        applyUpdate(capture, notification, {
          forceNewUserMessage: false,
          replay: true,
        }),
      );
      return;
    }
    lastActivityBySession.set(notificationKey, Date.now());
    const activeSideChat = isActiveBackend() ? get().sideChat : null;
    if (
      activeSideChat &&
      notification.sessionId === activeSideChat.sessionId
    ) {
      const update = notification.update;
      if (update.sessionUpdate === "session_info_update") {
        const goose = (
          update._meta as
            | { goose?: Record<string, unknown> }
            | null
            | undefined
        )?.goose;
        if (goose && "activeRunId" in goose) {
          const runId = goose.activeRunId;
          if (typeof runId === "string" && runId) {
            set((state) =>
              state.sideChat
                ? {
                    sideChat: {
                      ...state.sideChat,
                      status: "streaming",
                      error: null,
                    },
                  }
                : {},
            );
          } else {
            set((state) =>
              state.sideChat
                ? { sideChat: { ...state.sideChat, status: "ready" } }
                : {},
            );
            resolvePermissionsForSession(
              notification.sessionId,
              { outcome: { outcome: "cancelled" } },
              connectionBackendId,
            );
          }
        }
        return;
      }
      if (!SIDE_CHAT_ITEM_UPDATES.has(update.sessionUpdate)) return;
      set((state) =>
        state.sideChat
          ? {
              sideChat: {
                ...state.sideChat,
                items: applyUpdate(state.sideChat.items, notification, {
                  forceNewUserMessage: false,
                }),
              },
            }
          : {},
      );
      return;
    }
    if (
      notification.update.sessionUpdate === "tool_call" ||
      notification.update.sessionUpdate === "tool_call_update"
    ) {
      const event = subagentEvent(notification.update);
      if (event?.kind === "progress") {
        const item = subagentAttentionItem(
          notification.sessionId,
          notification.update.toolCallId,
          event.progress,
          sessionLabel(notification.sessionId, connectionBackendId),
          Date.now(),
        );
        if (item) {
          addAttention({
            ...item,
            backendId: connectionBackendId,
            threadId: resolveThreadId(notification.sessionId),
          });
        }
      }
    }
    if (notification.update.sessionUpdate === "tool_call") {
      if (
        pendingCheckpoints.has(notificationKey) &&
        toolMayWrite(notification.update.kind)
      ) {
        racedCheckpoints.add(notificationKey);
      }
      publishLocalEvent("tool.start", notification.sessionId, {
        name: notification.update.title,
        kind: notification.update.kind,
      });
    } else if (
      notification.update.sessionUpdate === "tool_call_update" &&
      (notification.update.status === "completed" ||
        notification.update.status === "failed")
    ) {
      publishLocalEvent("tool.end", notification.sessionId, {
        status: notification.update.status,
      });
    }
    if (notification.update.sessionUpdate === "session_info_update") {
      const info = notification.update as {
        title?: unknown;
        updatedAt?: unknown;
      };
      const title = info.title;
      const updatedAt = info.updatedAt;
      const updatesTitle =
        typeof title === "string" || title === null;
      const updatesTime = typeof updatedAt === "string";
      if (updatesTitle || updatesTime) {
        const sessionId = notification.sessionId;
        set((state) => {
          const sessions = state.sessions;
          if (!Array.isArray(sessions)) return {};
          let changed = false;
          const next = sessions.map((session) => {
            if (session.sessionId !== sessionId) return session;
            const patch: Partial<typeof session> = {};
            if (typeof title === "string") patch.title = title;
            else if (title === null) patch.title = null;
            if (typeof updatedAt === "string") patch.updatedAt = updatedAt;
            if (Object.keys(patch).length === 0) return session;
            changed = true;
            return { ...session, ...patch };
          });
          return changed ? { sessions: next } : {};
        });
      }
      const goose = (
        notification.update._meta as
          | { goose?: Record<string, unknown> }
          | null
          | undefined
      )?.goose;
      if (goose && "activeRunId" in goose) {
        const runId = goose.activeRunId;
        const sessionId = notification.sessionId;
        const key = notificationKey;
        if (typeof runId === "string" && runId) {
          const started = !activeRunBySession.has(key);
          failedSessions.delete(key);
          activeRunBySession.set(key, runId);
          runningSessions.add(key);
          syncRunning();
          if (started) {
            publishLocalEvent("turn.start", sessionId, { runId });
          }
        } else {
          const hadActiveRun = activeRunBySession.has(key);
          const failed = failedSessions.delete(key);
          if (hadActiveRun) {
            publishLocalEvent("turn.end", sessionId, { failed });
            onTurnEnded?.(sessionId, failed);
          }
          activeRunBySession.delete(key);
          runningSessions.delete(key);
          syncRunning();
          notifyIdle(sessionId, connectionBackendId);
          resolvePermissionsForSession(
            sessionId,
            { outcome: { outcome: "cancelled" } },
            connectionBackendId,
          );
          cancelPendingElicitations?.(sessionId, connectionBackendId);
          if (
            hadActiveRun &&
            !failed &&
            (!isActiveBackend() || sessionId !== get().currentId)
          ) {
            addAttention({
              id: uniqueId("attention"),
              sessionId,
              kind: "done",
              title: "",
              summary: sessionLabel(sessionId, connectionBackendId),
              createdAt: Date.now(),
              read: false,
              backendId: connectionBackendId,
              threadId: resolveThreadId(sessionId),
            });
          }
        }
      }
      const queuedSteer = goose?.queuedSteer as
        | { messageId?: unknown }
        | undefined;
      if (
        queuedSteer &&
        typeof queuedSteer.messageId === "string"
      ) {
        pendingSteerMessages.add(queuedSteer.messageId);
      }
      return;
    }
    if (
      !isActiveBackend() ||
      notification.sessionId !== get().currentId
    ) {
      // A background turn keeps streaming into its snapshot, never into
      // the open view.
      const snapshot = takeSnapshot(
        sessionSnapshots,
        resolveThreadId(notification.sessionId),
      );
      const items = applyUpdate(snapshot?.items ?? [], notification, {
        forceNewUserMessage:
          notification.update.sessionUpdate === "user_message_chunk" &&
          typeof notification.update.messageId === "string" &&
          pendingSteerMessages.delete(notification.update.messageId),
      });
      if (snapshot && items === snapshot.items) return;
      if (!snapshot && items.length === 0) return;
      saveSnapshot(sessionSnapshots, resolveThreadId(notification.sessionId), {
        items,
        status: snapshot?.status ?? "ready",
        usage: snapshot?.usage ?? null,
        notice: snapshot?.notice ?? null,
        suggestion: snapshot?.suggestion ?? null,
        permission: snapshot?.permission ?? null,
      });
      return;
    }
    if (
      notification.update.sessionUpdate === "tool_call" ||
      notification.update.sessionUpdate === "tool_call_update"
    ) {
      const content = (
        notification.update as { content?: unknown }
      ).content;
      if (content !== undefined) {
        const oauthUrl = parseOAuthUrl(JSON.stringify(content));
        if (oauthUrl) set({ oauth: { url: oauthUrl } });
      }
    }
    if (notification.update.sessionUpdate === "config_option_update") {
      saveBackendModels(connectionBackendId, notification.update.configOptions);
      set({ configOptions: notification.update.configOptions });
      return;
    }
    if (notification.update.sessionUpdate === "usage_update") {
      const cost = (
        notification.update as {
          cost?: { amount?: unknown; currency?: unknown } | null;
        }
      ).cost;
      const validCost =
        cost &&
        typeof cost === "object" &&
        typeof cost.amount === "number" &&
        Number.isFinite(cost.amount) &&
        typeof cost.currency === "string" &&
        cost.currency
          ? { amount: cost.amount, currency: cost.currency }
          : null;
      const used = notification.update.used;
      const size = notification.update.size;
      set((state) => ({
        usage: {
          used,
          size,
          cost: validCost ?? state.usage?.cost ?? null,
        },
      }));
      return;
    }
    set((state) => ({
      items: applyUpdate(state.items, notification, {
        forceNewUserMessage:
          notification.update.sessionUpdate === "user_message_chunk" &&
          typeof notification.update.messageId === "string" &&
          pendingSteerMessages.delete(notification.update.messageId),
      }),
    }));
  };

  interface ChunkBatch {
    timer: ReturnType<typeof setTimeout> | null;
    queue: SessionNotification[];
  }
  const chunkBatches = new Map<string, ChunkBatch>();

  const flushSession = (key: string) => {
    const batch = chunkBatches.get(key);
    if (!batch) return;
    if (batch.timer !== null) clearTimeout(batch.timer);
    chunkBatches.delete(key);
    if (!isCurrentConnection()) return;
    for (const queued of batch.queue) processNotificationNow(queued);
  };

  const isPlainTextChunk = (update: SessionNotification["update"]): boolean => {
    if ((update as { _meta?: unknown })._meta != null) return false;
    const content = (update as { content?: unknown }).content as
      | { type?: unknown; text?: unknown }
      | undefined;
    return (
      !!content && content.type === "text" && typeof content.text === "string"
    );
  };

  const canMergeChunks = (
    a: SessionNotification,
    b: SessionNotification,
  ): boolean => {
    const left = a.update as {
      sessionUpdate?: unknown;
      messageId?: unknown;
    };
    const right = b.update as {
      sessionUpdate?: unknown;
      messageId?: unknown;
    };
    return (
      a.sessionId === b.sessionId &&
      left.sessionUpdate === right.sessionUpdate &&
      (left.messageId ?? null) === (right.messageId ?? null) &&
      isPlainTextChunk(a.update) &&
      isPlainTextChunk(b.update)
    );
  };

  const mergeChunks = (
    a: SessionNotification,
    b: SessionNotification,
  ): SessionNotification => {
    const left = a.update as { content: { type: "text"; text: string } };
    const right = b.update as { content: { type: "text"; text: string } };
    return {
      ...a,
      update: {
        ...(a.update as unknown as Record<string, unknown>),
        content: { type: "text", text: left.content.text + right.content.text },
      } as unknown as SessionNotification["update"],
    };
  };

  const enqueueChunk = (key: string, notification: SessionNotification) => {
    const batch = chunkBatches.get(key);
    if (!batch) {
      // Leading edge: the first chunk shows immediately; the following window
      // coalesces whatever arrives within it into one merged write.
      processNotificationNow(notification);
      const created: ChunkBatch = { timer: null, queue: [] };
      created.timer = setTimeout(() => flushSession(key), BATCH_WINDOW_MS);
      chunkBatches.set(key, created);
      return;
    }
    const last = batch.queue[batch.queue.length - 1];
    if (last && canMergeChunks(last, notification)) {
      batch.queue[batch.queue.length - 1] = mergeChunks(last, notification);
    } else {
      batch.queue.push(notification);
    }
  };

  conn.onSessionUpdate((notification: SessionNotification) => {
    if (!isCurrentConnection()) return;
    if (
      !notification ||
      typeof notification.sessionId !== "string" ||
      !notification.update ||
      typeof notification.update !== "object"
    ) {
      return;
    }
    const notificationKey = sessionKey(notification.sessionId);
    const updateKind = notification.update.sessionUpdate;
    const isCapture =
      openReplayCaptures.has(notificationKey) ||
      replayCaptures.has(notificationKey);
    if (BATCHABLE_TEXT_UPDATES.has(updateKind) && !isCapture) {
      enqueueChunk(notificationKey, notification);
      return;
    }
    flushSession(notificationKey);
    processNotificationNow(notification);
  });
  conn.onGovernanceBlocked?.((params) => {
    if (!isCurrentConnection()) return;
    set({ notice: governanceBlockedNotice(params) });
  });
  conn.onCustomNotification?.((params) => {
    if (!isCurrentConnection()) return;
    const custom = params as {
      sessionId?: string;
      update?: {
        sessionUpdate?: string;
        status?: { type?: string; message?: string };
        parentToolCallId?: string;
        event?: unknown;
        messageId?: string;
        usage?: WireUsage;
      };
    };
    const update = custom.update;
    if (
      update?.sessionUpdate === "message_usage" &&
      typeof custom.sessionId === "string" &&
      update.usage
    ) {
      const sessionId = custom.sessionId;
      const usage = update.usage;
      const activeBackend = isActiveBackend();
      const messageId =
        typeof update.messageId === "string" ? update.messageId : null;
      const previousCompactions = activeBackend
        ? get().usageBySession[sessionId]?.session.compactions ?? 0
        : 0;
      set((state) => ({
        ...(activeBackend
          ? {
              usageBySession: {
                ...state.usageBySession,
                [sessionId]: addSessionUsage(
                  state.usageBySession[sessionId],
                  usage,
                ),
              },
            }
          : {}),
        usageByBackend: {
          ...state.usageByBackend,
          [connectionBackendId]: mergeBackendUsage(
            state.usageByBackend?.[connectionBackendId],
            usage,
          ),
        },
      }));
      if (messageId) {
        patchActiveSession(
          sessionId,
          (state) => ({
            items: state.items.map((item) =>
              item.kind === "assistant" && item.messageId === messageId
                ? { ...item, usage }
                : item,
            ),
          }),
          connectionBackendId,
        );
      }
      const compactions = activeBackend
        ? get().usageBySession[sessionId]?.session.compactions ?? 0
        : 0;
      if (
        activeBackend &&
        compactions > previousCompactions &&
        sessionId === get().currentId
      ) {
        const items = get().items;
        if (items.length > 0) {
          void writeTranscriptArchive(
            sessionId,
            transcriptArchiveContent(sessionId, items),
            connectionBackendId,
          );
        }
        patchActiveSession(
          sessionId,
          (state) => ({
            items: [
              ...state.items,
              {
                kind: "notice",
                id: uniqueId("notice"),
                text: CONTEXT_COMPACTED_TEXT,
              },
            ],
          }),
          connectionBackendId,
        );
      }
      return;
    }
    if (
      update?.sessionUpdate === "subagent_task" &&
      typeof custom.sessionId === "string"
    ) {
      const toolCallId = update.parentToolCallId;
      const event = subagentEventFromPayload(update.event);
      if (typeof toolCallId === "string" && event) {
        if (event.kind === "progress") {
          const item = subagentAttentionItem(
            custom.sessionId,
            toolCallId,
            event.progress,
            sessionLabel(custom.sessionId, connectionBackendId),
            Date.now(),
          );
          if (item) {
            addAttention({
              ...item,
              backendId: connectionBackendId,
              threadId: resolveThreadId(custom.sessionId),
            });
          }
        }
        if (isActiveBackend() && custom.sessionId === get().currentId) {
          patchActiveSession(
            custom.sessionId,
            (state) => ({
              items: applyNativeSubagent(state.items, toolCallId, event),
            }),
            connectionBackendId,
          );
        } else {
          // A background session keeps streaming into its snapshot so the
          // subagent progress is still there when the user switches back.
          const threadId = resolveThreadId(custom.sessionId);
          const snapshot = takeSnapshot(sessionSnapshots, threadId);
          const items = applyNativeSubagent(
            snapshot?.items ?? [],
            toolCallId,
            event,
          );
          saveSnapshot(sessionSnapshots, threadId, {
            items,
            status: snapshot?.status ?? "ready",
            usage: snapshot?.usage ?? null,
            notice: snapshot?.notice ?? null,
            suggestion: snapshot?.suggestion ?? null,
            permission: snapshot?.permission ?? null,
          });
        }
      }
      return;
    }
    if (
      update?.sessionUpdate === "status_message" &&
      update.status?.message
    ) {
      const message = update.status.message;
      const notice = localizeEngineNotice(message);
      const targetSession =
        typeof custom.sessionId === "string" && custom.sessionId
          ? custom.sessionId
          : null;
      const isForeground =
        isActiveBackend() &&
        (targetSession === null || targetSession === get().currentId);
      if (!isForeground) {
        if (!targetSession) return;
        const threadId = resolveThreadId(targetSession);
        const snapshot = takeSnapshot(sessionSnapshots, threadId);
        saveSnapshot(sessionSnapshots, threadId, {
          items: snapshot?.items ?? [],
          status: snapshot?.status ?? "ready",
          usage: snapshot?.usage ?? null,
          notice,
          suggestion: snapshot?.suggestion ?? null,
          permission: snapshot?.permission ?? null,
        });
        return;
      }
      const oauthUrl = parseOAuthUrl(message);
      set(
        oauthUrl
          ? { notice, oauth: { url: oauthUrl } }
          : { notice },
      );
    }
  });

  return {
    flush: () => {
      for (const key of [...chunkBatches.keys()]) flushSession(key);
    },
  };
}
