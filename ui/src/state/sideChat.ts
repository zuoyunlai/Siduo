import type { RequestPermissionResponse } from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import { errorMessage } from "../errors";
import { uniqueId } from "./storeHelpers";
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
  backendScope,
  promptWithWatchdog,
}: SideChatDeps): SideChatActions {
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
      try {
        const conn = await ensureConnection();
        if (!conn.forkSession) {
          set({
            sideChat: {
              sessionId: "",
              items: [],
              status: "error",
              error: "当前后端不支持分叉会话",
              permission: null,
            },
          });
          return;
        }
        const forked = await conn.forkSession(currentId, cwdForSession(currentId));
        if (epoch !== getSideChatEpoch()) {
          if (conn.deleteSession) {
            void conn.deleteSession(forked.sessionId).catch(() => {});
          }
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
        set({
          sideChat: {
            sessionId: forked.sessionId,
            items: [],
            status: "ready",
            error: null,
            permission: null,
          },
        });
        await loadSessions(conn, sessionEpoch);
      } catch (error) {
        if (epoch !== getSideChatEpoch()) return;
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
      setSideChatEpoch(getSideChatEpoch() + 1);
      set({ sideChat: null });
      if (!side || !side.sessionId) return;
      const id = side.sessionId;
      const hiddenKey = scopedKey(id);
      hiddenSessionIds.delete(hiddenKey);
      rememberSideSession(null);
      resolvePermissionsForSession(
        id,
        { outcome: { outcome: "cancelled" } },
        backendScope(),
      );
      try {
        const conn = await ensureConnection();
        try {
          await conn.cancel(id);
        } catch {
          // The run may already be finished.
        }
        if (!conn.deleteSession) {
          hiddenSessionIds.add(hiddenKey);
          rememberSideSession(id);
          return;
        }
        try {
          await conn.deleteSession(id);
          await loadSessions(conn, sessionEpoch);
        } catch {
          hiddenSessionIds.add(hiddenKey);
          rememberSideSession(id);
        }
      } catch {
        hiddenSessionIds.add(hiddenKey);
        rememberSideSession(id);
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
          state.sideChat && state.sideChat.sessionId === sessionId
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
          state.sideChat.status === "streaming"
            ? { sideChat: { ...state.sideChat, status: "ready" } }
            : {},
        );
      }
    },

    async cancelSideChat() {
      const side = get().sideChat;
      if (!side || !side.sessionId) return;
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
