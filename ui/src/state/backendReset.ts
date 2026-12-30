import { isTauri } from "@tauri-apps/api/core";
import type { RequestPermissionResponse } from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import type { Bootstrap } from "../bootstrap";
import { isFeatureEnabled } from "../features";
import { saveQueued, type QueuedMessage } from "../queued";
import { BUNDLED_BACKEND_ID, loadWorkspace, setActiveWorkspace } from "../workspace";
import { warmSnapshots } from "../snapshots";
import type { AppState, GetState, SetState } from "./store";

type WorkspaceTrustDecision = import("../workspaceTrust").WorkspaceTrust | "cancelled";

export type BackendResetActions = Pick<AppState, "resetBackend">;

interface BackendResetDeps {
  get: GetState;
  set: SetState;
  backendScope: () => string;
  bootstrapProvider: () => Promise<Bootstrap>;
  cancelReconnect: () => void;
  activeConnection: () => AcpConnection | null;
  discardConnection: (conn: AcpConnection) => void;
  cancelBackendRequests: (backendId: string) => void;
  cancelPendingElicitations: (sessionId?: string, backendId?: string) => void;
  resolveAllPermissions: (response: RequestPermissionResponse) => void;
  resolvePermissionsForSession: (
    sessionId: string,
    response: RequestPermissionResponse,
    backendId?: string,
  ) => void;
  rememberSideSession: (id: string | null) => void;
  rememberBackendScope: (resolved: Bootstrap) => void;
  rememberBackendKind: (backendId: string, kind?: string) => void;
  scopedKey: (sessionId: string, backendId?: string) => string;
  getTrustResolver: () => ((decision: WorkspaceTrustDecision) => void) | null;
  setTrustResolver: (value: ((decision: WorkspaceTrustDecision) => void) | null) => void;
  getSideChatEpoch: () => number;
  setSideChatEpoch: (value: number) => void;
  clearProtocolStateForBackend: (backendId: string) => void;
  getConnectEpoch: () => number;
  setConnectEpoch: (value: number) => void;
  setBootstrap: (value: Bootstrap | null) => void;
  setConnecting: (value: Promise<AcpConnection> | null) => void;
  setClosedSignal: (value: Promise<never> | null) => void;
  connections: Map<string, AcpConnection>;
  connectingByBackend: Map<string, Promise<AcpConnection>>;
  activeRunBySession: Map<string, string>;
  runningSessions: Set<string>;
  pendingSteerMessages: Set<string>;
  hiddenSessionIds: Set<string>;
  queuedBySession: Map<string, QueuedMessage[]>;
  clearBackendRunningSessions: (backendId: string) => void;
  syncRunning: () => void;
  saveLeavingSnapshot: (targetId: string) => void;
  rememberRuntimeKey: (boot: Bootstrap) => void;
  rememberRuntimeKeyFromPool: () => void;
}

/**
 * Resets the UI/runtime for the current backend: re-bootstrap selection,
 * optional MultiBackend pooled-connection preservation, side-chat/permission/
 * elicitation teardown, scope/workspace reload and store projections.
 */
export function createBackendResetActions({
  get,
  set,
  backendScope,
  bootstrapProvider,
  cancelReconnect,
  activeConnection,
  discardConnection,
  cancelBackendRequests,
  cancelPendingElicitations,
  resolveAllPermissions,
  resolvePermissionsForSession,
  rememberSideSession,
  rememberBackendScope,
  rememberBackendKind,
  scopedKey,
  getTrustResolver,
  setTrustResolver,
  getSideChatEpoch,
  setSideChatEpoch,
  clearProtocolStateForBackend,
  getConnectEpoch,
  setConnectEpoch,
  setBootstrap,
  setConnecting,
  setClosedSignal,
  connections,
  connectingByBackend,
  activeRunBySession,
  runningSessions,
  pendingSteerMessages,
  hiddenSessionIds,
  queuedBySession,
  clearBackendRunningSessions,
  syncRunning,
  saveLeavingSnapshot,
  rememberRuntimeKey,
  rememberRuntimeKeyFromPool,
}: BackendResetDeps): BackendResetActions {
  return {
    async resetBackend() {
      const previousScope = backendScope();
      clearProtocolStateForBackend(previousScope);
      const preservePool = isTauri() && isFeatureEnabled("MultiBackend");
      let nextBootstrap: Bootstrap | null = null;
      if (preservePool) {
        try {
          nextBootstrap = await bootstrapProvider();
        } catch {
          nextBootstrap = null;
        }
      }
      cancelReconnect();
      // Tear the side chat down on the outgoing connection itself. Going
      // through closeSideChat would await ensureConnection, which can sit in
      // the reconnect retry budget and stall the switch on the old backend.
      const old = activeConnection();
      const side = get().sideChat;
      if (side) {
        // Bump first: in-flight side chat work must not write after an await.
        setSideChatEpoch(getSideChatEpoch() + 1);
        resolvePermissionsForSession(
          side.sessionId,
          { outcome: { outcome: "cancelled" } },
          backendScope(),
        );
        cancelPendingElicitations(side.sessionId, previousScope);
        rememberSideSession(null);
        set({ sideChat: null });
        if (old && side.sessionId) {
          try {
            await old.cancel(side.sessionId);
          } catch {
            // The run may already be finished.
          }
          if (old.deleteSession) {
            try {
              await old.deleteSession(side.sessionId);
              hiddenSessionIds.delete(scopedKey(side.sessionId, previousScope));
            } catch {
              // Best effort: the child is being torn down and the stored id is
              // already cleared, so a failed delete is not worth keeping.
            }
          }
        }
      }
      rememberSideSession(null);
      const abandonedTrust = getTrustResolver();
      setTrustResolver(null);
      abandonedTrust?.("cancelled");
      setConnectEpoch(getConnectEpoch() + 1);
      setSideChatEpoch(getSideChatEpoch() + 1);
      if (preservePool && nextBootstrap) {
        // MultiBackend keeps the other runtimes and their connections alive
        // (FR-001). A switch to a different backend keeps every pooled
        // connection; replacing the active backend's runtime drops only that
        // backend's stale connection. Background sessions, approvals and
        // per-backend usage stay intact so other runtimes keep working.
        rememberBackendScope(nextBootstrap);
        rememberRuntimeKey(nextBootstrap);
        const nextScope = nextBootstrap.backendId || BUNDLED_BACKEND_ID;
        rememberBackendKind(nextScope, nextBootstrap.backendKind);
        if (nextScope === previousScope) {
          const stale = connections.get(previousScope);
          if (stale) {
            discardConnection(stale);
            connections.delete(previousScope);
            connectingByBackend.delete(previousScope);
          }
          cancelBackendRequests(previousScope);
          // The replaced connection owned any run still tracked under this
          // scope; leaving those entries behind makes sessions reopen as
          // "streaming" and their queue never drains.
          clearBackendRunningSessions(previousScope);
        }
        setBootstrap(nextBootstrap);
        setConnecting(null);
        setClosedSignal(null);
        const effectiveScope = nextBootstrap.workspaceScope || "local";
        const nextWorkspace = loadWorkspace(
          nextBootstrap.cwd,
          nextScope,
          effectiveScope,
        );
        saveLeavingSnapshot("");
        set({
          status: "connecting",
          backendInfo: null,
          sessions: [],
          workspaceScope: effectiveScope,
          workspace: nextWorkspace,
          workspaceTrust: "unknown",
          workspaceTrustLoaded: false,
          workspaceTrustPrompt: null,
          workspaceTrustError: null,
          currentId: null,
          currentThreadId: null,
          items: [],
          usage: null,
          contextReport: null,
          queued: 0,
          permission: null,
          sideChat: null,
          modes: null,
          configOptions: null,
          error: null,
          notice: null,
          suggestion: null,
          elicitation: null,
        });
        syncRunning();
        void warmSnapshots(nextWorkspace);
        if (isTauri()) {
          await setActiveWorkspace(
            effectiveScope === "local" ? nextWorkspace : null,
          );
          void get().refreshWorkspaceTrust();
        }
        await get().init();
        return;
      }
      resolveAllPermissions({ outcome: { outcome: "cancelled" } });
      cancelPendingElicitations();
      for (const conn of [...connections.values()]) discardConnection(conn);
      connections.clear();
      setConnecting(null);
      setClosedSignal(null);
      activeRunBySession.clear();
      runningSessions.clear();
      pendingSteerMessages.clear();
      hiddenSessionIds.clear();
      queuedBySession.clear();
      saveQueued(queuedBySession);
      saveLeavingSnapshot("");
      set({
        status: "connecting",
        threadErrors: {},
        // The info belongs to the runtime being left behind.
        backendInfo: null,
        sessions: [],
        workspace: "",
        workspaceTrust: "unknown",
        workspaceTrustLoaded: false,
        workspaceTrustPrompt: null,
        workspaceTrustError: null,
        currentId: null,
        currentThreadId: null,
        items: [],
        usage: null,
        usageBySession: {},
        usageByBackend: {},
        contextReport: null,
        queued: 0,
        running: [],
        permission: null,
        sideChat: null,
        modes: null,
        configOptions: null,
        error: null,
        notice: null,
        suggestion: null,
        elicitation: null,
      });
      if (isTauri()) await setActiveWorkspace(null);
      await get().init();
      rememberRuntimeKeyFromPool();
    },
  };
}
