import { invoke, isTauri } from "@tauri-apps/api/core";
import { serverRequest } from "./serverClient";

/**
 * Goose engine settings (`GOOSE_*` keys in `config.yaml`): desktop goes
 * through the Tauri commands, a paired browser through the server's HTTP
 * routes. The schema (ui/src/settings/engine.json) is shared by both hosts.
 */
export function readEngineSettings(): Promise<Record<string, string>> {
  return isTauri()
    ? invoke<Record<string, string>>("read_engine_settings")
    : serverRequest<Record<string, string>>("/api/engine/read", { body: {} });
}

export function saveEngineSetting(
  key: string,
  value: string,
): Promise<unknown> {
  return isTauri()
    ? invoke("save_engine_setting", { key, value })
    : serverRequest("/api/engine/save", { body: { key, value } });
}
