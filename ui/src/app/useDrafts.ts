import { useCallback, useEffect, useRef, useState } from "react";
import type { PromptAttachment } from "../attachments";
import {
  hydrateDrafts,
  loadDrafts,
  saveDrafts,
  scheduleRemoteDraftSave,
} from "../drafts";
import { useT } from "../i18n";
import { useAppStore } from "../state/store";
import { BUNDLED_BACKEND_ID } from "../workspace";
import { scopedSessionKey } from "../sessionKeys";

export function useDrafts() {
  const t = useT();
  const [drafts, setDrafts] = useState<Record<string, string>>(loadDrafts);
  const [attachmentsBySession, setAttachmentsBySession] = useState<
    Record<string, PromptAttachment[]>
  >({});
  const draftNotice = useRef<string | null>(null);

  function notifyDraftNotice(message: string) {
    if (draftNotice.current === message) return;
    draftNotice.current = message;
    useAppStore.setState({ notice: message });
  }

  const updateSessionAttachments = useCallback(
    (items: PromptAttachment[]) => {
      const state = useAppStore.getState();
      const sessionId = state.currentId;
      if (!sessionId) return;
      const key = scopedSessionKey(
        sessionId,
        state.backendStatus?.activeId ?? BUNDLED_BACKEND_ID,
      );
      setAttachmentsBySession((previous) => ({
        ...previous,
        [key]: items,
      }));
    },
    [],
  );

  useEffect(() => {
    const { dropped } = saveDrafts(drafts);
    if (dropped > 0) {
      notifyDraftNotice(t("草稿总长度超过上限，较早的草稿未保存"));
    }
    scheduleRemoteDraftSave(
      { drafts, attachments: attachmentsBySession },
      {
        onAdopt: (adopted) => {
          setDrafts((previous) => {
            const next = { ...previous };
            for (const [sessionId, value] of Object.entries(adopted)) {
              next[sessionId] = value.text;
            }
            return next;
          });
          setAttachmentsBySession((previous) => {
            const next = { ...previous };
            for (const [sessionId, value] of Object.entries(adopted)) {
              next[sessionId] = value.attachments;
            }
            return next;
          });
        },
        onError: (message) => {
          notifyDraftNotice(t("草稿保存失败：{message}", { message }));
        },
      },
    );
    // Language changes must not reschedule the debounced save.
  }, [drafts, attachmentsBySession]);

  useEffect(() => {
    let cancelled = false;
    void hydrateDrafts().then((merged) => {
      if (cancelled) return;
      // Merge into the live state so edits made while hydration was in flight
      // are not replaced by the snapshot captured when hydration started.
      setDrafts((previous) => ({ ...merged.drafts, ...previous }));
      setAttachmentsBySession((previous) => ({
        ...merged.attachments,
        ...previous,
      }));
    });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    const onDeleted = (event: Event) => {
      const detail = (event as CustomEvent<{
        sessionId?: string;
        backendId?: string;
      }>).detail;
      if (!detail?.sessionId) return;
      const key = scopedSessionKey(
        detail.sessionId,
        detail.backendId ?? BUNDLED_BACKEND_ID,
      );
      setDrafts((previous) => {
        if (!(key in previous)) return previous;
        const next = { ...previous };
        delete next[key];
        return next;
      });
      setAttachmentsBySession((previous) => {
        if (!(key in previous)) return previous;
        const next = { ...previous };
        delete next[key];
        return next;
      });
    };
    window.addEventListener("siduo:draft-deleted", onDeleted);
    return () => window.removeEventListener("siduo:draft-deleted", onDeleted);
  }, []);

  return { drafts, setDrafts, attachmentsBySession, updateSessionAttachments };
}
