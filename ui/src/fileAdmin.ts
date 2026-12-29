import { invoke, isTauri } from "@tauri-apps/api/core";
import { serverRequest } from "./serverClient";
import type { DirEntry } from "./workspace";
import type { FileMeta } from "./filePreview/registry";

export function listWorkspaceDir(
  workspace: string,
  relative: string,
): Promise<DirEntry[]> {
  return isTauri()
    ? invoke<DirEntry[]>("list_workspace_dir", { workspace, relative })
    : serverRequest<DirEntry[]>("/api/files/list", { body: { relative } });
}

export function readWorkspaceFile(
  workspace: string,
  relative: string,
): Promise<string> {
  return isTauri()
    ? invoke<string>("read_workspace_file", { workspace, relative })
    : serverRequest<string>("/api/files/read", { body: { relative } });
}

export function readWorkspaceFileMeta(
  workspace: string,
  relative: string,
): Promise<FileMeta> {
  return isTauri()
    ? invoke<FileMeta>("read_workspace_file_meta", { workspace, relative })
    : serverRequest<FileMeta>("/api/files/meta", { body: { relative } });
}

export function searchWorkspaceFiles(
  workspace: string,
  query: string,
): Promise<string[]> {
  return isTauri()
    ? invoke<string[]>("search_workspace_files", { workspace, query })
    : serverRequest<string[]>("/api/files/search", { body: { query } });
}
