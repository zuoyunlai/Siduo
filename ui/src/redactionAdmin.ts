import { invoke, isTauri } from "@tauri-apps/api/core";
import { serverRequest } from "./serverClient";
import type { RedactionInfo } from "./privacy";

/** Custom redaction rules: desktop has its Tauri commands, a web host the server routes. */
export function getRedactionRules(): Promise<RedactionInfo> {
  return isTauri()
    ? invoke<RedactionInfo>("get_redaction_rules")
    : serverRequest<RedactionInfo>("/api/redaction/get", { body: {} });
}

export function saveRedactionRules(
  patterns: string[],
): Promise<RedactionInfo> {
  return isTauri()
    ? invoke<RedactionInfo>("save_redaction_rules", { patterns })
    : serverRequest<RedactionInfo>("/api/redaction/save", {
        body: { patterns },
      });
}

export function previewRedaction(
  text: string,
  patterns: string[],
): Promise<string> {
  return isTauri()
    ? invoke<string>("preview_redaction", { text, patterns })
    : serverRequest<string>("/api/redaction/preview", {
        body: { text, patterns },
      });
}
