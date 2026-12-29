import { invoke, isTauri } from "@tauri-apps/api/core";
import { serverRequest } from "./serverClient";

export interface HookInfo {
  source: string;
  event: string;
  matcher?: string;
  kind: string;
  detail: string;
  command?: string | null;
}

export function listHooks(workspace: string): Promise<HookInfo[]> {
  return isTauri()
    ? invoke<HookInfo[]>("list_hooks", { workspace })
    : serverRequest<HookInfo[]>("/api/hooks/list", { body: {} });
}

export function addHook(
  workspace: string,
  event: string,
  matcher: string | null,
  command: string,
): Promise<unknown> {
  return isTauri()
    ? invoke("native_hook_add", { workspace, event, matcher, command })
    : serverRequest("/api/hooks/add", { body: { event, matcher, command } });
}

export function deleteHook(
  workspace: string,
  event: string,
  matcher: string | null,
  command: string,
): Promise<unknown> {
  return isTauri()
    ? invoke("native_hook_delete", { workspace, event, matcher, command })
    : serverRequest("/api/hooks/delete", { body: { event, matcher, command } });
}
