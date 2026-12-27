import { isTauri } from "@tauri-apps/api/core";
import { logError } from "../log";
import {
  cancelRemoteConnect as cancelRemoteDial,
  remoteConnect,
  remoteDisconnect,
} from "../remoteAdmin";
import {
  normalizeRemoteState,
  remoteErrorFrom,
  remoteProfileIdFrom,
} from "../remoteStatus";
import type { AppState, GetState, SetState } from "./store";

export type RemoteConnectionActions = Pick<
  AppState,
  "applyRemoteStatus" | "connectRemote" | "cancelRemoteConnect" | "disconnectRemote"
>;

type ScopeSnapshot = { scope: "local" | "remote"; workspace: string };

interface RemoteConnectionDeps {
  get: GetState;
  set: SetState;
  releaseRemoteScope: () => Promise<void>;
  getRemoteWorkspacePath: () => string | null;
  setRemoteWorkspacePath: (value: string | null) => void;
  getScopeBeforeRemote: () => ScopeSnapshot | null;
  setScopeBeforeRemote: (value: ScopeSnapshot | null) => void;
  getDialCancelRequested: () => boolean;
  setDialCancelRequested: (value: boolean) => void;
}

/**
 * Remote workspace connection lifecycle: status projection, dial/cancel,
 * disconnect and the scope handover around a successful/failed/cancelled dial.
 * Store-owned closure variables (remote path, pre-remote scope snapshot, cancel
 * marker) are injected through getters/setters.
 */
export function createRemoteConnectionActions({
  get,
  set,
  releaseRemoteScope,
  getRemoteWorkspacePath,
  setRemoteWorkspacePath,
  getScopeBeforeRemote,
  setScopeBeforeRemote,
  getDialCancelRequested,
  setDialCancelRequested,
}: RemoteConnectionDeps): RemoteConnectionActions {
  return {
    applyRemoteStatus(view: Parameters<AppState["applyRemoteStatus"]>[0]) {
      const state = normalizeRemoteState(view.state);
      set({
        remoteState: state,
        remoteProfileId: remoteProfileIdFrom(view),
        remoteError: remoteErrorFrom(view),
      });
      if (state === "connected") {
        const remoteWorkspacePath = getRemoteWorkspacePath();
        // The path only comes from the `remote_connect` result, never from the
        // profile: an edited-but-unused `remoteWorkspace` would otherwise be
        // adopted silently. When the promise has not resolved yet, `connectRemote`
        // performs the same call with the path it was handed.
        if (remoteWorkspacePath) {
          void get().enterScope("remote", remoteWorkspacePath);
        }
        return;
      }
      if (state === "idle") {
        void releaseRemoteScope();
      }
    },

    async connectRemote(profileId) {
      if (!isTauri()) return false;
      if (get().remoteState === "connecting") return false;
      // Leaving a remote session for another one, or retrying the same profile:
      // the old ssh child must not outlive the session it was authorised for
      // (FR-011, AC-002). `remote_disconnect` is idempotent, so an idle state
      // costs one no-op round trip. The trigger is a *feature* session, not the
      // scope: `bootstrap()` derives `workspace_scope` from the active backend's kind, so
      // an SSH backend rests in `workspaceScope: "remote"` on its own, and its supervisor
      // sits in the very slot `remote_disconnect` empties (its `take_proxy()` and the
      // `remote_ssh_child` take) — dialling from that state used to kill the backend the
      // user was running.
      if (getRemoteWorkspacePath() || get().remoteState === "connected") {
        await get().disconnectRemote();
      }
      // Snapshot what the UI was on — the scope included — before this session
      // claims it. Taken after the handover above so that a reconnect captures the
      // restored state rather than the previous session's.
      const { workspaceScope, workspace } = get();
      if (!getScopeBeforeRemote()) {
        setScopeBeforeRemote({ scope: workspaceScope, workspace });
      }
      setDialCancelRequested(false);
      set({
        remoteState: "connecting",
        remoteProfileId: profileId,
        remoteError: null,
      });
      try {
        const path = await remoteConnect(profileId);
        setRemoteWorkspacePath(path);
        // FR-005: entering the remote scope is unconditional, even when a local
        // workspace was already open.
        await get().enterScope("remote", path);
        set({
          remoteState: "connected",
          remoteProfileId: profileId,
          remoteError: null,
        });
        return true;
      } catch {
        // Consumed once, so a marker raised by a dial that already ended cannot
        // also excuse the next one's failure.
        const cancelled = getDialCancelRequested();
        setDialCancelRequested(false);
        // Never inspect the rejection here. Post-spawn it is the child's raw
        // stderr, and pre-spawn it is backend validation text — the UI cannot tell
        // them apart, so the store cannot either, and NFR-005 forbids guessing.
        // Every refusal the user is supposed to see is classified on the Rust side
        // and arrives through `remote://changed`; this fallback only fires when no
        // classified error has been applied yet, because `remote_connect` emits
        // `connecting` before it can ever fail.
        if (get().remoteState !== "error") {
          set(
            cancelled
              ? // The user cancelled and this rejection beat the idle event. Settling
                // on `idle` with no error mirrors what Rust itself did — the
                // `is_cancelled` arm runs `set_remote_state(Idle, None)` — so AC-002
                // holds whichever side of the race arrived first. The profile id goes
                // with it: an `idle` that still names a session would leave that row
                // claiming to be the dialling one, which is the same half-written state
                // the event path avoids by `remoteProfileIdFrom` returning null on idle.
                {
                  remoteState: "idle",
                  remoteProfileId: null,
                  remoteError: null,
                }
              : {
                  remoteState: "error",
                  remoteError: { type: "unknown", details: null, reason: null },
                },
          );
        }
        // A dial that got as far as spawning leaves an authorised ssh child behind
        // if only the scope is rolled back. `remoteWorkspacePath` is set exactly
        // when `remote_connect` resolved, so it is the honest signal that there is
        // something to stop.
        if (getRemoteWorkspacePath()) {
          try {
            await remoteDisconnect();
          } catch (disconnectError) {
            logError("remote-disconnect-after-failure", disconnectError);
          }
        }
        await releaseRemoteScope();
        return false;
      }
    },

    async cancelRemoteConnect() {
      if (!isTauri()) return;
      // Only a dial actually in flight has something for this to stop. The Rust slot
      // is single-shot and the probes register in that same slot, so a cancel raised
      // while idle or connected would spend the handle the next run is waiting on.
      //
      // A repeat press is allowed deliberately. `backend_test_cancel` takes the flag out
      // of the slot, so a second press cannot cancel the *same* run twice — and a cancel
      // that arrived *before* `remote_connect` registered its flag (bootstrap.rs) reached
      // nothing at all, so pressing again is the user's only way out of that dial.
      // Refusing the retry on the strength of the first click is what would strand the
      // panel on `connecting` until the connect timeout, the very failure this control
      // exists for. "Only way out" is not the same as "inert", though: the repeat press
      // is harmless only while nothing new registered in between, and the slot holds
      // whichever run registered last, including a stdio probe started from the 后端 tab.
      // Cross-tab exclusion is not implemented — see `TEST_CANCEL` in bootstrap.rs.
      if (get().remoteState !== "connecting") return;
      // Set before the command goes out: `remote_connect` can reject on a later
      // microtask than the one this call resolves on, and the catch above is what
      // turns that rejection into `idle` rather than `error/unknown`.
      setDialCancelRequested(true);
      // Deliberately no optimistic `set` here. Rust owns the connection state; a
      // dial that ignores the cancel because it was past its last check would leave
      // the UI claiming an idle session with a live ssh child (AC-002).
      try {
        await cancelRemoteDial();
      } catch (error) {
        // The command never reached the backend, so nothing was cancelled and the
        // dial's own outcome stands — it must not be excused by a click that failed.
        setDialCancelRequested(false);
        logError("remote-connect-cancel", error);
      }
    },

    async disconnectRemote() {
      // The scope handover runs whether or not the stop succeeded — pinning the UI
      // to a remote directory is the worse failure. What must not be faked is the
      // claim of a clean idle: if `remote_disconnect` failed, the child may still be
      // alive, and an "未连接" banner with no retry button hides that. Reported
      // through the existing error fields rather than new state, because the store
      // has no `t()` and must not own copy (FR-010).
      let stopped = true;
      if (isTauri()) {
        try {
          await remoteDisconnect();
        } catch (error) {
          stopped = false;
          logError("remote-disconnect", error);
        }
      }
      set(
        stopped
          ? { remoteState: "idle", remoteProfileId: null, remoteError: null }
          : {
              remoteState: "error",
              remoteError: { type: "unknown", details: null, reason: null },
            },
      );
      // Ordered on purpose: the child is stopped before the scope is handed back,
      // so no ssh process survives the session that authorised it (AC-002).
      await releaseRemoteScope();
    },
  };
}
