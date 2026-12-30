import { isTauri } from "@tauri-apps/api/core";
import type { RequestPermissionResponse } from "@agentclientprotocol/sdk/unstable";
import type { AcpConnection } from "../acp/connection";
import { errorMessage } from "../errors";
import { saveWorkspace, setActiveWorkspace } from "../workspace";
import { getWorkspaceTrust, type WorkspaceTrust } from "../workspaceTrust";
import { saveQueued, type QueuedMessage } from "../queued";
import type { AppState, GetState, SetState } from "./store";

type WorkspaceTrustDecision = WorkspaceTrust | "cancelled";

export type WorkspaceSwitchActions = Pick<AppState, "setWorkspace" | "enterScope">;

interface WorkspaceSwitchDeps {
  get: GetState;
  set: SetState;
  backendScope: () => string;
  activeConnection: () => AcpConnection | null;
  discardConnection: (conn: AcpConnection) => void;
  cancelReconnect: () => void;
  cancelPendingElicitations: () => void;
  resolveAllPermissions: (response: RequestPermissionResponse) => void;
  resolvePermissionsForSession: (
    sessionId: string,
    response: RequestPermissionResponse,
    backendId?: string,
  ) => void;
  requestWorkspaceTrust: (path: string) => Promise<WorkspaceTrustDecision>;
  rememberSideSession: (id: string | null) => void;
  warmSnapshots: (path: string) => void;
  syncRunning: () => void;
  getRemoteWorkspacePath: () => string | null;
  getTrustResolver: () => ((decision: WorkspaceTrustDecision) => void) | null;
  setTrustResolver: (value: ((decision: WorkspaceTrustDecision) => void) | null) => void;
  getSideChatEpoch: () => number;
  setSideChatEpoch: (value: number) => void;
  getConnectEpoch: () => number;
  setConnectEpoch: (value: number) => void;
  setConnecting: (value: Promise<AcpConnection> | null) => void;
  setClosedSignal: (value: Promise<never> | null) => void;
  connections: Map<string, AcpConnection>;
  activeRunBySession: Map<string, string>;
  runningSessions: Set<string>;
  pendingSteerMessages: Set<string>;
  hiddenSessionIds: Set<string>;
  queuedBySession: Map<string, QueuedMessage[]>;
}

/**
 * Workspace switching and scope handover: local folder trust flow (setWorkspace)
 * and runtime teardown + scope reset (enterScope). Store-owned mutable sets/maps
 * and epoch variables are injected through callbacks so orchestration order is
 * preserved verbatim.
 */
export function createWorkspaceSwitchActions({
  get,
  set,
  backendScope,
  activeConnection,
  discardConnection,
  cancelReconnect,
  cancelPendingElicitations,
  resolveAllPermissions,
  resolvePermissionsForSession,
  requestWorkspaceTrust,
  rememberSideSession,
  warmSnapshots: warmSnapshotsFn,
  syncRunning,
  getRemoteWorkspacePath,
  getTrustResolver,
  setTrustResolver,
  getSideChatEpoch,
  setSideChatEpoch,
  getConnectEpoch,
  setConnectEpoch,
  setConnecting,
  setClosedSignal,
  connections,
  activeRunBySession,
  runningSessions,
  pendingSteerMessages,
  hiddenSessionIds,
  queuedBySession,
}: WorkspaceSwitchDeps): WorkspaceSwitchActions {
  return {
    async setWorkspace(path: string) {
      if (get().status === "streaming") return;
      // Every caller of this hands over a *local* path (folder picker, recent
      // project, new project). Under a live remote session that would leave
      // `workspace` local while the scope stayed "remote", and the panels gate on
      // scope — so a real folder would render read-only and the remote row would
      // name a path it is not serving. FR-011 makes the switch itself the
      // disconnect, in that order: the child has to die before the scope moves.
      // The trigger is `remoteWorkspacePath`, not the scope: `bootstrap()` reports
      // `workspace_scope` from the active backend's kind, so an SSH backend sits
      // in "remote" permanently with `remoteState` still `idle`, and its
      // supervisor — stored by the SSH branch of `apply_external_locked` — occupies the
      // same slot `remote_disconnect` empties. Gating on scope would kill a backend the
      // user never asked to drop. This path is set only by `connectRemote` when
      // `remote_connect` resolves, and cleared by `releaseRemoteScope`.
      let trust: WorkspaceTrust | "unknown" = "unknown";
      if (isTauri()) {
        let status: WorkspaceTrust | null = null;
        try {
          status = await getWorkspaceTrust(path);
        } catch {
          status = null;
        }
        if (status === null) {
          const decision = await requestWorkspaceTrust(path);
          if (decision === "cancelled") return;
          trust = decision;
        } else {
          trust = status;
        }
      }

      if (getRemoteWorkspacePath()) await get().disconnectRemote();
      if (get().sideChat) void get().closeSideChat();
      await setActiveWorkspace(path);
      saveWorkspace(path, backendScope(), get().workspaceScope);
      resolveAllPermissions({ outcome: { outcome: "cancelled" } });
      if (activeConnection()) {
        const activePrefix = `${backendScope()}:`;
        for (const key of [...activeRunBySession.keys()]) {
          if (!key.startsWith(activePrefix)) continue;
          const sessionId = key.slice(activePrefix.length);
          try {
            await activeConnection()!.cancel(sessionId);
          } catch {
            // The run may already have ended.
          }
        }
      }
      queuedBySession.clear();
      saveQueued(queuedBySession);
      activeRunBySession.clear();
      pendingSteerMessages.clear();
      runningSessions.clear();
      syncRunning();
      set({
        workspace: path,
        workspaceTrust: trust,
        workspaceTrustLoaded: true,
        workspaceTrustError: null,
        currentId: null,
        currentThreadId: null,
        items: [],
        usage: null,
        usageBySession: {},

        contextReport: null,
        queued: 0,
        permission: null,
        error: null,
        notice: null,
      });
      void warmSnapshotsFn(path);

      try {
        await get().init();
      } catch (error) {
        set({ status: "error", error: errorMessage(error) });
      }
    },

    async enterScope(scope: "local" | "remote", cwd: string) {
      cancelReconnect();
      // Mirror `resetBackend`'s teardown order: the sessions, the side chat and the
      // pending permission/elicitation promises all belong to the runtime being left
      // behind, so they must not survive into the new scope (AC-011 / AC-009).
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
            } catch {
              // Best effort: the child is being left behind and the stored id is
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
      syncRunning();
      set({
        threadErrors: {},
        workspaceScope: scope,
        workspace: cwd,
        workspaceTrust: "unknown",
        workspaceTrustLoaded: false,
        workspaceTrustPrompt: null,
        workspaceTrustError: null,
        sessions: [],
        currentId: null,
        currentThreadId: null,
        items: [],
        usage: null,
        usageBySession: {},
        contextReport: null,
        queued: 0,
        permission: null,
        sideChat: null,
        elicitation: null,
        error: null,
        notice: null,
      });
      // `siduo.workspace` is keyed by backend id only (`workspace.ts:scopedKey`),
      // so writing the remote path here would overwrite the local workspace in the
      // same slot. On the next boot the scope is `local` again — the ssh child died
      // with the app — and `ensureConnection` would open the remote path as a local
      // directory, with nothing left to recover from (FR-011 / AC-011). The remote
      // path is runtime state; `remoteWorkspacePath` already holds it.
      if (scope === "local") saveWorkspace(cwd, backendScope(), scope);
      await setActiveWorkspace(scope === "local" ? cwd : null);
    },
  };
}
