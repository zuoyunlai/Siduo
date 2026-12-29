import { invoke, isTauri } from "@tauri-apps/api/core";
import { serverRequest } from "./serverClient";

export interface PromptFile {
  name: string;
  description: string;
  content: string;
  customized: boolean;
}

export function listPrompts(): Promise<PromptFile[]> {
  return isTauri()
    ? invoke<PromptFile[]>("list_prompts")
    : serverRequest<PromptFile[]>("/api/prompts/list", { body: {} });
}

export function savePrompt(name: string, content: string): Promise<unknown> {
  return isTauri()
    ? invoke("save_prompt", { name, content })
    : serverRequest("/api/prompts/save", { body: { name, content } });
}

export function resetPrompt(name: string): Promise<unknown> {
  return isTauri()
    ? invoke("reset_prompt", { name })
    : serverRequest("/api/prompts/reset", { body: { name } });
}
