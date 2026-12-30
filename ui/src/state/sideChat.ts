import type { RequestPermissionResponse } from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import { errorMessage } from "../errors";
import { translate } from "../i18n";
import { uniqueId } from "./storeHelpers";
import { clearRetainedUpdates } from "./protocolUpdateRetention";
import type { AppState, GetState, SetState } from "./store";

export type SideChatActions = Pick<
  AppState,
  "openSideChat" | "closeSideChat" | "sendSideMessage" | "cancelSideChat"
>;

interface SideChatDeps {
  get: GetState;
  set: SetState;
  ensureConnection: () => Promise<AcpConnection>;
  cwdForSession: (id: string) => string;
  hiddenSessionIds: Set<string>;
  rememberSideSession: (id: string | null) => void;
  loadSessions: (conn: AcpConnection, epoch: number) => Promise<void>;
  getConnectEpoch: () => number;
  getSideChatEpoch: () => number;
  setSideChatEpoch: (value: number) => void;
  scopedKey: (sessionId: string) => string;
  resolvePermissionsForSession: (
    sessionId: string,
    response: RequestPermissionResponse,
    backendId?: string,
  ) => void;
  cancelPendingElicitations: (
    sessionId?: string,
    backendId?: string,
  ) => void;
  backendScope: () => string;
  promptWithWatchdog: (
    conn: AcpConnection,
    sessionId: string,
    content: Parameters<AcpConnection["prompt"]>[1],
  ) => Promise<unknown>;
}

/**
 * Side-chat lifecycle: fork a hidden session from the active conversation,
 * stream prompts into it, cancel/close it. Store-owned mutable helpers (epochs,
 * hidden-session set, persistence) are injected by the store closure.
 */
export function createSideChatActions({
  get,
  set,
  ensureConnection,
  cwdForSession,
  hiddenSessionIds,
  rememberSideSession,
  loadSessions,
  getConnectEpoch,
  getSideChatEpoch,
  setSideChatEpoch,
  scopedKey,
  resolvePermissionsForSession,
  cancelPendingElicitations,
  backendScope,
  promptWithWatchdog,
}: SideChatDeps): SideChatActions {
  let sideSendSeq = 0;
  return {
    async openSideChat() {
      if (get().readOnly) return;
      if (get().sideChat) return;
      const currentId = get().currentId;
      if (!currentId || !get().workspace) return;
      const epoch = getSideChatEpoch() + 1;
      setSideChatEpoch(epoch);
      const sessionEpoch = getConnectEpoch();
      set({
        sideChat: {
          sessionId: "",
          items: [],
          status: "starting",
          error: null,
          permission: null,
        },
      });
      const stale = () => epoch !== getSideChatEpoch();
      let conn: AcpConnection | null = null;
      let forkedId: string | null = null;
      const discardFork = () => {
        if (forkedId) {
          if (conn?.deleteSession) {
            void conn.deleteSession(forkedId).catch(() => {});
          }
          hiddenSessionIds.delete(scopedKey(forkedId));
          clearRetainedUpdates(scopedKey(forkedId));
        }
        // A newer side-chat generation may already own the persisted pointer
        // (close followed by reopen); never let this stale open clobber it.
        if (!get().sideChat) rememberSideSession(null);
      };
      try {
        conn = await ensureConnection();
        if (stale()) {
          discardFork();
          return;
        }
        if (!conn.forkSession) {
          set({
            sideChat: {
              sessionId: "",
              items: [],
              status: "error",
              error: translate("当前后端不支持分叉会话"),
              permission: null,
            },
          });
          return;
        }
        const forked = await conn.forkSession(currentId, cwdForSession(currentId));
        forkedId = forked.sessionId;
        if (stale()) {
          discardFork();
          return;
        }
        hiddenSessionIds.add(scopedKey(forked.sessionId));
        rememberSideSession(forked.sessionId);
        if (conn.setMode) {
          try {
            await conn.setMode(forked.sessionId, "approve");
          } catch {
            // Keep the inherited mode; approvals still reach the side panel.
          }
        }
        if (stale()) {
          discardFork();
          return;
        }
        await loadSessions(conn, sessionEpoch);
        if (stale()) {
          discardFork();
          return;
        }
        set({
          sideChat: {
            sessionId: forked.sessionId,
            items: [],
            status: "ready",
            error: null,
            permission: null,
          },
        });
      } catch (error) {
        if (stale()) {
          discardFork();
          return;
        }
        set({
          sideChat: {
            sessionId: "",
            items: [],
            status: "error",
            error: errorMessage(error),
            permission: null,
          },
        });
      }
    },

    async closeSideChat() {
      const side = get().sideChat;
      const sessionEpoch = getConnectEpoch();
      const epoch = getSideChatEpoch() + 1;
      setSideChatEpoch(epoch);
      set({ sideChat: null });
      rememberSideSession(null);
      if (!side || !side.sessionId) return;
      const id = side.sessionId;
      const hiddenKey = scopedKey(id);
      clearRetainedUpdates(hiddenKey);
      const stillCurrent = () => epoch === getSideChatEpoch();
      hiddenSessionIds.delete(hiddenKey);
      resolvePermissionsForSession(
        id,
        { outcome: { outcome: "cancelled" } },
        backendScope(),
      );
      cancelPendingElicitations(id, backendScope());
      try {
        const conn = await ensureConnection();
        try {
          await conn.cancel(id);
        } catch {
          // The run may already be finished.
        }
        if (!conn.deleteSession) {
          if (stillCurrent()) {
            hiddenSessionIds.add(hiddenKey);
            rememberSideSession(id);
          }
          return;
        }
        try {
          await conn.deleteSession(id);
          await loadSessions(conn, sessionEpoch);
        } catch {
          if (stillCurrent()) {
            hiddenSessionIds.add(hiddenKey);
            rememberSideSession(id);
          }
        }
      } catch {
        if (stillCurrent()) {
          hiddenSessionIds.add(hiddenKey);
          rememberSideSession(id);
        }
      }
    },

    async sendSideMessage(text) {
      const trimmed = text.trim();
      if (!trimmed) return;
      const side = get().sideChat;
      if (
        !side ||
        !side.sessionId ||
        side.status === "streaming" ||
        side.status === "starting"
      ) {
        return;
      }
      const sessionId = side.sessionId;
      const sendId = ++sideSendSeq;
      const userId = uniqueId("user");
      set((state) =>
        state.sideChat && state.sideChat.sessionId === sessionId
          ? {
              sideChat: {
                ...state.sideChat,
                status: "streaming",
                error: null,
                items: [
                  ...state.sideChat.items,
                  { kind: "user", id: userId, text: trimmed },
                ],
              },
            }
          : {},
      );
      try {
        const conn = await ensureConnection();
        await promptWithWatchdog(conn, sessionId, [
          { type: "text", text: trimmed },
        ]);
      } catch (error) {
        set((state) =>
          state.sideChat &&
          state.sideChat.sessionId === sessionId &&
          sendId === sideSendSeq
            ? {
                sideChat: {
                  ...state.sideChat,
                  status: "error",
                  error: errorMessage(error),
                },
              }
            : {},
        );
      } finally {
        set((state) =>
          state.sideChat &&
          state.sideChat.sessionId === sessionId &&
          sendId === sideSendSeq &&
          state.sideChat.status === "streaming"
            ? { sideChat: { ...state.sideChat, status: "ready" } }
            : {},
        );
      }
    },

    async cancelSideChat() {
      const side = get().sideChat;
      if (!side || !side.sessionId) return;
      sideSendSeq += 1;
      try {
        const conn = await ensureConnection();
        await conn.cancel(side.sessionId);
      } catch {
        // Ignore cancel failures; the turn may already be over.
      }
      set((state) =>
        state.sideChat && state.sideChat.sessionId === side.sessionId
          ? { sideChat: { ...state.sideChat, status: "ready" } }
          : {},
      );
    },
  };
}
