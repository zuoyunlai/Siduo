import type { PromptAttachment } from "../attachments";
import { translate } from "../i18n";
import { loadQueued, saveQueued, type QueuedMessage } from "../queued";
import type { AppState, GetState, SetState } from "./store";

export type PromptQueueKey = "queued";

interface PromptQueueDeps {
  get: GetState;
  set: SetState;
  backendScope: () => string;
  scopedKey: (sessionId: string, backendId?: string) => string;
  activeRunBySession: Map<string, string>;
  promptNow: (text: string, attachments: PromptAttachment[]) => Promise<void>;
}

export interface PromptQueueController {
  queuedBySession: ReturnType<typeof loadQueued>;
  syncQueued: () => void;
  queuedKey: (sessionId: string, backendId?: string) => string;
  enqueueMessage: (
    sessionId: string,
    text: string,
    attachments: PromptAttachment[],
    backendId?: string,
  ) => void;
  takeQueued: (sessionId: string) => QueuedMessage | null;
  drainQueue: (sessionId: string) => Promise<void>;
}

/**
 * Turn-send prompt queue: per-backend/session keying (including legacy
 * unkeyed entries), persistence, enqueue/take and post-turn drain. The store
 * still owns running state and injects `promptNow`.
 */
export function createPromptQueue({
  get,
  set,
  backendScope,
  scopedKey,
  activeRunBySession,
  promptNow,
}: PromptQueueDeps): PromptQueueController {
  const queuedBySession = loadQueued();

  function queuedKey(
    sessionId: string,
    backendId: string = backendScope(),
  ): string {
    const key = scopedKey(sessionId, backendId);
    if (!queuedBySession.has(key) && queuedBySession.has(sessionId)) {
      const legacy = queuedBySession.get(sessionId);
      queuedBySession.delete(sessionId);
      if (legacy) queuedBySession.set(key, legacy);
    }
    return key;
  }

  function syncQueued() {
    const id = get().currentId;
    set({ queued: id ? (queuedBySession.get(queuedKey(id))?.length ?? 0) : 0 });
    saveQueued(queuedBySession);
  }

  function enqueueMessage(
    sessionId: string,
    text: string,
    attachments: PromptAttachment[],
    backendId: string = backendScope(),
  ) {
    const key = queuedKey(sessionId, backendId);
    const pending = queuedBySession.get(key) ?? [];
    pending.push({ text, attachments });
    queuedBySession.set(key, pending);
    syncQueued();
    set({ notice: translate("已加入队列，本轮结束后发送") });
  }

  function takeQueued(sessionId: string) {
    const key = queuedKey(sessionId);
    const pending = queuedBySession.get(key);
    const next = pending?.shift();
    if (pending && pending.length === 0) {
      queuedBySession.delete(key);
    }
    syncQueued();
    return next ?? null;
  }

  async function drainQueue(sessionId: string) {
    if (get().currentId !== sessionId) return;
    if (get().status === "streaming") return;
    if (activeRunBySession.has(scopedKey(sessionId))) return;
    const next = takeQueued(sessionId);
    if (next) await promptNow(next.text, next.attachments);
  }

  return { queuedBySession, syncQueued, queuedKey, enqueueMessage, takeQueued, drainQueue };
}

export type PromptQueueState = Pick<AppState, PromptQueueKey>;
