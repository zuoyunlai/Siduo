import { invoke, isTauri } from "@tauri-apps/api/core";
import { serverRequest } from "./serverClient";

export interface LogFile {
  name: string;
  size: number;
  day: number;
}

export function listLogs(): Promise<LogFile[]> {
  return isTauri()
    ? invoke<LogFile[]>("list_logs")
    : serverRequest<LogFile[]>("/api/logs/list", { body: {} });
}

export function readLog(name: string, maxBytes = 200_000): Promise<string> {
  return isTauri()
    ? invoke<string>("read_log", { name, maxBytes })
    : serverRequest<string>("/api/logs/read", { body: { name, maxBytes } });
}

export function clearLogs(): Promise<number> {
  return isTauri()
    ? invoke<number>("clear_logs")
    : serverRequest<number>("/api/logs/clear", { body: {} });
}

export function formatLogSize(size: number): string {
  if (size < 1024) return `${size} B`;
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`;
  return `${(size / (1024 * 1024)).toFixed(1)} MB`;
}
