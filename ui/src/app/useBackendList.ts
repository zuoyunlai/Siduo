import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import type { BackendListView } from "../backendProfiles";
import { listBackends } from "../backendAdmin";
import { logError } from "../log";
import { getPlatformCapabilities } from "../platform/policy";
import { useAppStore } from "../state/store";

/**
 * Backend profile list read by the composer pickers (FR-022).
 *
 * The list follows every `backend://changed` snapshot, not only a changed
 * `activeId`/`generation`: saving or deleting a profile leaves the running
 * backend untouched, yet the composer must show the new candidates immediately.
 * `applyBackendStatus` replaces the whole object for every event, so the whole
 * snapshot is the dependency; the returned setter lets callers apply a list a
 * command already returned (e.g. `backend_select`).
 */
export function useBackendList(
  enabled: boolean,
): [BackendListView | null, (list: BackendListView) => void] {
  const backendStatus = useAppStore((state) => state.backendStatus);
  const appStatus = useAppStore((state) => state.status);
  const [backendList, setBackendList] = useState<BackendListView | null>(null);

  useEffect(() => {
    if (!enabled) return;
    // Browser hosts need the server to declare the capability; desktop keeps
    // its existing always-on backend list.
    // The browser also has to wait until bootstrap has been stored (status
    // leaves "connecting"), otherwise the authenticated request has no token.
    if (!isTauri()) {
      if (!getPlatformCapabilities().backends) return;
      if (appStatus !== "ready") return;
    }
    let cancelled = false;
    void listBackends()
      .then((list) => {
        if (!cancelled) setBackendList(list);
      })
      .catch((error) => logError("backend-list", error));
    return () => {
      cancelled = true;
    };
  }, [enabled, backendStatus, appStatus]);

  return [backendList, setBackendList];
}
