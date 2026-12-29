import { invoke, isTauri } from "@tauri-apps/api/core";
import { serverRequest } from "./serverClient";

export interface ClaudeAgentInfo {
  name: string;
  description: string;
  content: string;
  model?: string | null;
  tools: string[];
  disallowedTools: string[];
  skills: string[];
  memory?: string | null;
  permissionMode?: string | null;
  background: boolean;
  isolation?: string | null;
  color?: string | null;
  global: boolean;
  path: string;
}

export interface NativeAgentInput {
  name: string;
  description: string;
  content: string;
  model?: string | null;
  tools?: string[];
  global: boolean;
}

export function listClaudeAgents(
  workspace: string,
): Promise<ClaudeAgentInfo[]> {
  return isTauri()
    ? invoke<ClaudeAgentInfo[]>("list_claude_agents", { workspace })
    : serverRequest<ClaudeAgentInfo[]>("/api/agents/list", {
        body: { workspace },
      });
}

export function createClaudeAgent(
  workspace: string,
  input: NativeAgentInput,
): Promise<ClaudeAgentInfo> {
  return isTauri()
    ? invoke<ClaudeAgentInfo>("native_agent_create", { workspace, input })
    : serverRequest<ClaudeAgentInfo>("/api/agents/create", {
        body: { input },
      });
}

export function updateClaudeAgent(
  workspace: string,
  path: string,
  global: boolean,
  input: NativeAgentInput,
): Promise<ClaudeAgentInfo> {
  return isTauri()
    ? invoke<ClaudeAgentInfo>("native_agent_update", {
        workspace,
        path,
        global,
        input,
      })
    : serverRequest<ClaudeAgentInfo>("/api/agents/update", {
        body: { path, global, input },
      });
}

export function deleteClaudeAgent(
  workspace: string,
  path: string,
  global: boolean,
): Promise<unknown> {
  return isTauri()
    ? invoke("native_agent_delete", { workspace, path, global })
    : serverRequest("/api/agents/delete", { body: { path, global } });
}
