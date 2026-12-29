import { invoke, isTauri } from "@tauri-apps/api/core";
import { serverRequest } from "./serverClient";

export interface GitFileStatus {
  path: string;
  indexStatus: string;
  worktreeStatus: string;
  untracked: boolean;
  conflicted: boolean;
}

export interface GitStatus {
  branch: string;
  files: GitFileStatus[];
  truncated: boolean;
}

export interface GitCommit {
  hash: string;
  shortHash: string;
  subject: string;
  author: string;
  date: string;
}

export function gitStatus(workspace: string): Promise<GitStatus> {
  return isTauri()
    ? invoke<GitStatus>("workspace_git_status", { workspace })
    : serverRequest<GitStatus>("/api/git/status", { body: {} });
}

export function gitLog(workspace: string, limit = 30): Promise<GitCommit[]> {
  return isTauri()
    ? invoke<GitCommit[]>("workspace_git_log", { workspace, limit })
    : serverRequest<GitCommit[]>("/api/git/log", { body: { limit } });
}

export function gitDiff(
  workspace: string,
  path: string,
  staged: boolean,
): Promise<string> {
  return isTauri()
    ? invoke<string>("workspace_git_diff", { workspace, path, staged })
    : serverRequest<string>("/api/git/diff", { body: { path, staged } });
}
