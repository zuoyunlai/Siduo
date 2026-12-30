import type { AcpConnection } from "../../acp/connection";
import type { TranscriptItem } from "../../acp/transcript";
import { errorMessage } from "../../errors";
import type { AppState, GetState, SetState } from "../store";

export interface SessionLoaderHost {
  get: GetState;
  set: SetState;
  currentEpoch: () => number;
  scopedKey: (sessionId: string, backendId?: string) => string;
  hiddenSessionIds: Set<string>;
  syncThreadIndex: () => Promise<void> | void;
}

/**
 * Owns session-loading bookkeeping (audit C4): the session list fetch with
 * epoch staleness, the in-flight `openSession` registry, replay capture maps
 * used while loading a session and the restored-view marker set.
 */
export class SessionLoader {
  readonly loadingSessions = new Map<string, Promise<void>>();
  readonly openReplayCaptures = new Map<string, TranscriptItem[]>();
  readonly replayCaptures = new Map<string, TranscriptItem[]>();
  readonly resumedLoads = new Set<string>();

  constructor(private readonly host: SessionLoaderHost) {}

  inFlight(key: string): Promise<void> | undefined {
    return this.loadingSessions.get(key);
  }

  /**
   * Registers an open in progress. `release` resolves the shared promise and
   * removes the entry, but only when it is still the one registered here.
   */
  begin(key: string): { done: Promise<void>; release: () => void } {
    let release!: () => void;
    const done = new Promise<void>((resolve) => {
      release = resolve;
    });
    this.loadingSessions.set(key, done);
    return {
      done,
      release: () => {
        if (this.loadingSessions.get(key) === done) {
          this.loadingSessions.delete(key);
        }
        release();
      },
    };
  }

  /** Loads the session list for a connection; writes are epoch-guarded. */
  async loadList(conn: AcpConnection, epoch: number): Promise<void> {
    const stale = () => epoch !== this.host.currentEpoch();
    const hidden = (sessions: AppState["sessions"]) =>
      (sessions ?? []).filter(
        (session) =>
          !this.host.hiddenSessionIds.has(
            this.host.scopedKey(session.sessionId),
          ),
      );
    try {
      // A backend whose handshake explicitly advertises sessionCapabilities
      // without `list` would answer -32601; treat it as "no sessions" instead of
      // surfacing a global error banner. An absent sessionCapabilities block
      // stays "unknown" and keeps the historical list attempt (compatibility).
      const caps = this.host.get().backendInfo?.agentCapabilities as
        | { sessionCapabilities?: { list?: unknown } | null }
        | null
        | undefined;
      if (
        caps?.sessionCapabilities &&
        caps.sessionCapabilities.list == null
      ) {
        if (!stale()) {
          this.host.set({ sessions: [] });
          void this.host.syncThreadIndex();
        }
        return;
      }
      if (conn.listAllSessions) {
        const result = await conn.listAllSessions();
        if (stale()) return;
        this.host.set({ sessions: hidden(result.sessions) });
      } else {
        const result = await conn.listSessions(this.host.get().workspace);
        if (stale()) return;
        this.host.set({ sessions: hidden(result.sessions) });
      }
    } catch (error) {
      if (stale()) return;
      this.host.set({ error: errorMessage(error) });
    }
    if (!stale()) void this.host.syncThreadIndex();
  }

  /** How an existing session is restored for the active backend. */
  restoreMethod(): "load" | "resume" {
    const caps = this.host.get().backendInfo?.agentCapabilities;
    if (!caps) return "load";
    if (caps.loadSession) return "load";
    return caps.sessionCapabilities?.resume != null ? "resume" : "load";
  }

  cwdFor(sessionId: string): string {
    const info = this.host
      .get()
      .sessions.find((session) => session.sessionId === sessionId);
    return info?.cwd || this.host.get().workspace;
  }

  captureReplay(key: string): TranscriptItem[] {
    const items: TranscriptItem[] = [];
    this.replayCaptures.set(key, items);
    return items;
  }

  takeReplay(key: string, fallback: TranscriptItem[]): TranscriptItem[] {
    return this.replayCaptures.get(key) ?? fallback;
  }

  endReplay(key: string): void {
    this.replayCaptures.delete(key);
  }

  beginCapture(key: string): TranscriptItem[] {
    const items: TranscriptItem[] = [];
    this.openReplayCaptures.set(key, items);
    return items;
  }

  takeOpenCapture(key: string, fallback: TranscriptItem[]): TranscriptItem[] {
    return this.openReplayCaptures.get(key) ?? fallback;
  }

  dropOpenCapture(key: string): void {
    this.openReplayCaptures.delete(key);
  }

  markResumed(key: string): void {
    this.resumedLoads.add(key);
  }

  isResumed(key: string): boolean {
    return this.resumedLoads.has(key);
  }

  clearResumed(key: string): boolean {
    return this.resumedLoads.delete(key);
  }
}
