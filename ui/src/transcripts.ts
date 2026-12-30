import { invoke, isTauri } from "@tauri-apps/api/core";
import type { TranscriptItem } from "./acp/transcript";
import { logWarn } from "./log";
import { redactText } from "./redaction";

const MAX_STRING_CHARS = 16_000;
const MAX_ITEMS = 2_000;
const MAX_CONTENT_CHARS = 4_000_000;
const MAX_DEPTH = 12;

export interface TranscriptArchiveMeta {
  id: string;
  createdAt: number;
  bytes: number;
}

function safeSlice(value: string, maxChars: number): string {
  let end = maxChars;
  if (end > 0) {
    const code = value.charCodeAt(end - 1);
    // Do not leave the high half of a surrogate pair alone: JSON.stringify
    // would emit an invalid lone escape that serde rejects on the Rust side.
    if (code >= 0xd800 && code <= 0xdbff) end -= 1;
  }
  return value.slice(0, end);
}

function cleanValue(
  value: unknown,
  depth: number,
  markTruncated: () => void,
): unknown {
  if (typeof value === "string") {
    if (value.length > MAX_STRING_CHARS) {
      markTruncated();
      return redactText(`${safeSlice(value, MAX_STRING_CHARS)}…`);
    }
    return redactText(value);
  }
  if (Array.isArray(value)) {
    if (depth >= MAX_DEPTH) {
      markTruncated();
      return [];
    }
    return value.map((entry) => cleanValue(entry, depth + 1, markTruncated));
  }
  if (value && typeof value === "object") {
    if (depth >= MAX_DEPTH) {
      markTruncated();
      return {};
    }
    const result: Record<string, unknown> = {};
    for (const [key, entry] of Object.entries(value)) {
      // `raw` carries the original protocol payload for in-memory debugging
      // only; archives keep the normalized view and stay bounded.
      if (key === "raw") continue;
      if (key === "dataUrl" && typeof entry === "string") {
        markTruncated();
        result.dataUrl = null;
        continue;
      }
      result[key] = cleanValue(entry, depth + 1, markTruncated);
    }
    return result;
  }
  return value;
}

export function transcriptArchiveContent(
  sessionId: string,
  items: TranscriptItem[],
  now = Date.now(),
): string {
  let truncated = false;
  const markTruncated = () => {
    truncated = true;
  };
  let kept = items;
  if (items.length > MAX_ITEMS) {
    truncated = true;
    kept = items.slice(items.length - MAX_ITEMS);
  }
  let content = "";
  while (true) {
    const cleaned = cleanValue(kept, 0, markTruncated);
    content = JSON.stringify({
      version: 1,
      sessionId,
      archivedAt: now,
      itemCount: items.length,
      retainedItems: kept.length,
      truncated,
      items: cleaned,
    });
    if (content.length <= MAX_CONTENT_CHARS || kept.length <= 1) break;
    truncated = true;
    const keepCount = Math.max(1, Math.floor(kept.length / 2));
    kept = kept.slice(kept.length - keepCount);
  }
  return content;
}

export async function writeTranscriptArchive(
  sessionId: string,
  content: string,
  backendId?: string,
): Promise<TranscriptArchiveMeta | null> {
  if (!isTauri() || !sessionId) return null;
  try {
    return await invoke<TranscriptArchiveMeta>("archive_transcript_write", {
      sessionId,
      content,
      backendId: backendId ?? null,
    });
  } catch (error) {
    logWarn("transcripts", error);
    return null;
  }
}

export async function listTranscriptArchives(
  sessionId: string,
  backendId?: string,
): Promise<TranscriptArchiveMeta[]> {
  if (!isTauri() || !sessionId) return [];
  try {
    const archives = await invoke<TranscriptArchiveMeta[]>(
      "archive_transcript_list",
      { sessionId, backendId: backendId ?? null },
    );
    return Array.isArray(archives) ? archives : [];
  } catch (error) {
    logWarn("transcripts", error);
    return [];
  }
}

export async function readTranscriptArchive(
  sessionId: string,
  id: string,
  backendId?: string,
): Promise<string | null> {
  if (!isTauri() || !sessionId || !id) return null;
  try {
    return await invoke<string>("archive_transcript_read", {
      sessionId,
      id,
      backendId: backendId ?? null,
    });
  } catch (error) {
    logWarn("transcripts", error);
    return null;
  }
}

export async function deleteTranscriptArchives(
  sessionId: string,
  backendId?: string,
): Promise<void> {
  if (!isTauri()) return;
  try {
    await invoke("archive_transcript_delete", {
      sessionId,
      backendId: backendId ?? null,
    });
  } catch {
    // Archives are auxiliary; a failed cleanup must not block deletion.
  }
}
