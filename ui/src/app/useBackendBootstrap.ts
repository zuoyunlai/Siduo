import { useEffect } from "react";
import {
  governanceBlockedNotice,
  governanceBlockedTargetsSession,
} from "../governanceBlocked";
import { listenForGovernanceBlocked } from "../governanceEvents";
import { listenForOAuthUrls } from "../oauthEvents";
import { useAppStore } from "../state/store";

export function useBackendBootstrap(): void {
  const init = useAppStore((state) => state.init);

  useEffect(() => {
    void init();
  }, [init]);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    void listenForOAuthUrls((url) => {
      if (!cancelled) useAppStore.setState({ oauth: { url } });
    }).then((dispose) => {
      if (cancelled) dispose();
      else unlisten = dispose;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    void listenForGovernanceBlocked((payload) => {
      if (cancelled) return;
      // A denied call in a background session must not cover the conversation
      // the user is looking at (FR-017).
      if (
        !governanceBlockedTargetsSession(
          payload,
          useAppStore.getState().currentId,
        )
      ) {
        return;
      }
      useAppStore.setState({ notice: governanceBlockedNotice(payload) });
    }).then((dispose) => {
      if (cancelled) dispose();
      else unlisten = dispose;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
}
