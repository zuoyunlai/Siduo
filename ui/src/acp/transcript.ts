import type {
  SessionNotification,
  SessionUpdate,
} from "@agentclientprotocol/sdk/unstable";
import type { WireUsage } from "../usage";
import { translate } from "../i18n";

// Stored as the i18n key; the error bubble translates it at render time so the
// history follows a later language switch.
const INTERRUPTED_ERROR_TEXT = "上一轮回复在完成前中断";

export interface DiffFile {
  path: string;
  oldText?: string;
  newText: string;
}

export type PlanEntryStatus = "pending" | "in_progress" | "completed";
export type PlanEntryPriority = "high" | "medium" | "low";

export interface PlanEntryItem {
  content: string;
  status: PlanEntryStatus;
  priority: PlanEntryPriority;
}

export interface ToolOutcome {
  code: string;
  source?: string;
  retryable?: boolean;
}

export type SubagentTaskStatus =
  | "pending"
  | "running"
  | "completed"
  | "failed";

export interface SubagentTask {
  id: string;
  name: string;
  status: SubagentTaskStatus;
  output?: string;
  error?: string;
  durationSecs?: number;
}

export interface SubagentProgress {
  state: "running" | "complete";
  total: number;
  pending?: number;
  running?: number;
  completed: number;
  failed: number;
  successRate?: number;
  tasks: SubagentTask[];
}

export interface UserAttachment {
  name: string;
  kind: "image" | "text";
  mimeType: string;
  dataUrl?: string;
  text?: string;
}

export type TranscriptItem =
  | {
      kind: "user";
      id: string;
      text: string;
      attachments?: UserAttachment[];
      messageId?: string;
      created?: number;
      /** Optimistic local prompt awaiting the backend's echo of the same message. */
      pendingEcho?: boolean;
      raw?: unknown;
    }
  | {
      kind: "assistant";
      id: string;
      text?: string;
      messageId?: string;
      created?: number;
      usage?: WireUsage;
      raw?: unknown;
    }
  | {
      kind: "thought";
      id: string;
      text?: string;
      messageId?: string;
      created?: number;
      raw?: unknown;
    }
  | {
      kind: "tool";
      id: string;
      toolCallId: string;
      title: string;
      status: string;
      output?: string;
      diffs?: DiffFile[];
      rawInput?: Record<string, unknown>;
      outcome?: ToolOutcome;
      toolName?: string;
      extensionName?: string;
      toolKind?: string;
      meta?: Record<string, unknown>;
      subagent?: SubagentProgress;
      raw?: unknown;
    }
  | { kind: "error"; id: string; text: string }
  | { kind: "notice"; id: string; text: string }
  | {
      kind: "plan";
      id: string;
      /** Undefined for the legacy single `plan` update; unique per `plan_update`. */
      planId?: string;
      entries: PlanEntryItem[];
      /** Set when the plan arrived as a Markdown plan (`plan_update` type "markdown"). */
      markdown?: string;
      path?: string;
      raw?: unknown;
    };

export function transcriptText(item: TranscriptItem): string {
  switch (item.kind) {
    case "assistant":
    case "thought":
      return item.text ?? "";
    case "tool":
      return item.output ?? "";
    case "plan":
      return item.markdown ?? item.entries.map((entry) => entry.content).join("\n");
    default:
      return item.text;
  }
}

let counter = 0;

function nextId(): string {
    const cryptoApi = globalThis.crypto;
    if (cryptoApi && typeof cryptoApi.randomUUID === "function") {
      return `item-${cryptoApi.randomUUID()}`;
    }
    counter += 1;
    return `item-${Date.now()}-${counter}`;
}

function textFromContent(content: unknown): string {
  if (!content) return "";
  if (Array.isArray(content)) {
    return content.map(textFromContent).join("");
  }
  if (typeof content === "object") {
    const block = content as Record<string, unknown>;
    if (block.type === "text" && typeof block.text === "string") {
      return block.text;
    }
    if (block.type === "content") {
      return textFromContent(block.content);
    }
  }
  return "";
}

function attachmentsFromContent(content: unknown): UserAttachment[] {
  if (!content) return [];
  if (Array.isArray(content)) {
    return content.flatMap(attachmentsFromContent);
  }
  if (typeof content !== "object") return [];

  const block = content as Record<string, unknown>;
  if (
    block.type === "image" &&
    typeof block.data === "string" &&
    typeof block.mimeType === "string"
  ) {
    return [
      {
        name: attachmentName(block.uri, translate("图片")),
        kind: "image",
        mimeType: block.mimeType,
        dataUrl: `data:${block.mimeType};base64,${block.data}`,
      },
    ];
  }
  if (
    block.type === "resource" &&
    block.resource &&
    typeof block.resource === "object"
  ) {
    const resource = block.resource as Record<string, unknown>;
    if (typeof resource.text === "string") {
      return [
        {
          name: attachmentName(resource.uri, translate("附件")),
          kind: "text",
          mimeType:
            typeof resource.mimeType === "string"
              ? resource.mimeType
              : "text/plain",
          text: resource.text,
        },
      ];
    }
  }
  if (block.type === "content") {
    return attachmentsFromContent(block.content);
  }
  return [];
}

function attachmentName(uri: unknown, fallback: string): string {
  if (typeof uri !== "string" || !uri) return fallback;
  const segment = uri.split("/").pop() ?? "";
  try {
    return decodeURIComponent(segment) || fallback;
  } catch {
    return segment || fallback;
  }
}

function replayResourceAttachment(text: string): UserAttachment | null {
  const match = /^--- Resource: (.+) ---\r?\n([\s\S]*?)\r?\n---\r?\n$/.exec(text);
  if (!match) return null;
  return {
    name: attachmentName(match[1], translate("附件")),
    kind: "text",
    mimeType: "text/plain",
    text: match[2].replace(/\r\n/g, "\n"),
  };
}

function mergeAttachments(
  existing: UserAttachment[] | undefined,
  incoming: UserAttachment[],
): UserAttachment[] | undefined {
  if (incoming.length === 0) return existing;
  const merged = [...(existing ?? [])];
  for (const attachment of incoming) {
    const duplicate = merged.some(
      (item) =>
        item.name === attachment.name &&
        item.kind === attachment.kind &&
        (item.dataUrl ?? item.text) === (attachment.dataUrl ?? attachment.text),
    );
    if (!duplicate) merged.push(attachment);
  }
  return merged.length > 0 ? merged : undefined;
}

function diffsFromContent(content: unknown): DiffFile[] {
  if (!Array.isArray(content)) return [];
  const diffs: DiffFile[] = [];
  for (const item of content) {
    if (!item || typeof item !== "object") continue;
    const block = item as Record<string, unknown>;
    if (
      block.type === "diff" &&
      typeof block.path === "string" &&
      typeof block.newText === "string"
    ) {
      diffs.push({
        path: block.path,
        oldText: typeof block.oldText === "string" ? block.oldText : undefined,
        newText: block.newText,
      });
    }
  }
  return diffs;
}

export function gooseMessageMeta(update: {
  _meta?: { [key: string]: unknown } | null;
}): { messageId?: string; created?: number } {
  const goose = update._meta?.goose;
  if (!goose || typeof goose !== "object") return {};
  const raw = goose as Record<string, unknown>;
  return {
    messageId:
      typeof raw.messageId === "string" && raw.messageId
        ? raw.messageId
        : undefined,
    created: typeof raw.created === "number" ? raw.created : undefined,
  };
}

function appendText(
  items: TranscriptItem[],
  kind: "assistant" | "thought",
  text: string,
  meta: { messageId?: string; created?: number },
  raw?: unknown,
): TranscriptItem[] {
  const lastIndex = items.length - 1;
  const last = lastIndex >= 0 ? items[lastIndex] : undefined;
  // Only adjacent chunks of the same message merge. Text emitted after a tool
  // call or another block is a new message and keeps its original position and
  // messageId; searching backwards would move it before the tool card.
  const sameMessage =
    last?.kind === kind &&
    (!last.messageId || !meta.messageId || last.messageId === meta.messageId);
  if (sameMessage && last) {
    const next = items.slice();
    next[lastIndex] = {
      ...last,
      text: (last.text ?? "") + text,
      messageId: last.messageId ?? meta.messageId,
      created: last.created ?? meta.created,
      raw,
    };
    return next;
  }
  return [
    ...items,
    {
      kind,
      id: nextId(),
      text,
      messageId: meta.messageId,
      created: meta.created,
      raw,
    },
  ];
}

export function interruptedMarker(
  items: TranscriptItem[],
): TranscriptItem | null {
  for (let index = items.length - 1; index >= 0; index -= 1) {
    const item = items[index];
    switch (item.kind) {
      case "assistant":
        return transcriptText(item).trim() ? null : interruptedError();
      case "error":
        return null;
      case "user":
        return interruptedError();
      case "tool":
        return item.status === "pending" ||
          item.status === "in_progress" ||
          item.status === "running"
          ? interruptedError()
          : null;
      default:
        continue;
    }
  }
  return null;
}

function interruptedError(): TranscriptItem {
  return {
    kind: "error",
    id: nextId(),
    text: INTERRUPTED_ERROR_TEXT,
  };
}

/**
 * True when the turn started by the given user item ended without any
 * assistant text, while the model still did something visible (thinking or
 * tool calls). That is how a reasoning model that only emits tool requests
 * looks in the transcript; surfacing it keeps a wall of completed cards from
 * reading as a finished answer.
 */
export function turnWithoutTextReply(
  items: TranscriptItem[],
  userId: string,
): boolean {
  const start = items.findIndex(
    (item) => item.kind === "user" && item.id === userId,
  );
  if (start < 0) return false;
  let activity = false;
  for (let index = start + 1; index < items.length; index += 1) {
    const item = items[index];
    if (item.kind === "user") break;
    if (item.kind === "assistant" && (item.text ?? "").trim()) return false;
    if (item.kind === "tool" || item.kind === "thought") activity = true;
  }
  return activity;
}

function toolCallMeta(update: {
  _meta?: { [key: string]: unknown } | null;
}): { toolName?: string; extensionName?: string } {
  const goose = update._meta?.goose;
  if (!goose || typeof goose !== "object") return {};
  const toolCall = (goose as Record<string, unknown>).toolCall;
  if (!toolCall || typeof toolCall !== "object") return {};
  const raw = toolCall as Record<string, unknown>;
  return {
    toolName:
      typeof raw.toolName === "string" && raw.toolName
        ? raw.toolName
        : undefined,
    extensionName:
      typeof raw.extensionName === "string" && raw.extensionName
        ? raw.extensionName
        : undefined,
  };
}

function numberValue(value: unknown, fallback = 0): number {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
}

function normalizeTaskStatus(value: unknown): SubagentTaskStatus {
  const status = typeof value === "string" ? value.toLowerCase() : "";
  return status === "running" ||
    status === "completed" ||
    status === "failed"
    ? status
    : "pending";
}

function taskName(source: Record<string, unknown>): string {
  const name = source.task_name ?? source.name;
  if (typeof name === "string" && name) return name;
  return typeof source.id === "string" ? source.id : "";
}

export type SubagentEvent =
  | { kind: "progress"; progress: SubagentProgress }
  | { kind: "line"; taskId: string; output: string };

export function subagentEvent(update: {
  _meta?: { [key: string]: unknown } | null;
}): SubagentEvent | undefined {
  const notification = update._meta?.toolNotification;
  if (!notification || typeof notification !== "object") return undefined;
  const event = notification as Record<string, unknown>;
  if (event.type !== "message") return undefined;
  const params = event.params;
  if (!params || typeof params !== "object") return undefined;
  return subagentEventFromPayload((params as Record<string, unknown>).data);
}

export function subagentEventFromPayload(
  value: unknown,
): SubagentEvent | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    return undefined;
  }
  const payload = value as Record<string, unknown>;
  if (payload.type !== "task_execution") return undefined;

  if (payload.subtype === "tasks_update") {
    const stats =
      payload.stats && typeof payload.stats === "object"
        ? (payload.stats as Record<string, unknown>)
        : {};
    const tasks = Array.isArray(payload.tasks) ? payload.tasks : [];
    return {
      kind: "progress",
      progress: {
        state: "running",
        total: numberValue(stats.total),
        pending: numberValue(stats.pending),
        running: numberValue(stats.running),
        completed: numberValue(stats.completed),
        failed: numberValue(stats.failed),
        tasks: tasks.map((entry) => {
          const task =
            entry && typeof entry === "object"
              ? (entry as Record<string, unknown>)
              : {};
          return {
            id: typeof task.id === "string" ? task.id : "",
            name: taskName(task),
            status: normalizeTaskStatus(task.status),
            output:
              typeof task.current_output === "string" && task.current_output
                ? task.current_output
                : undefined,
            error:
              typeof task.error === "string" && task.error
                ? task.error
                : undefined,
            durationSecs:
              typeof task.duration_secs === "number"
                ? task.duration_secs
                : undefined,
          };
        }),
      },
    };
  }

  if (payload.subtype === "tasks_complete") {
    const stats =
      payload.stats && typeof payload.stats === "object"
        ? (payload.stats as Record<string, unknown>)
        : {};
    const failed = Array.isArray(payload.failed_tasks)
      ? payload.failed_tasks
      : [];
    return {
      kind: "progress",
      progress: {
        state: "complete",
        total: numberValue(stats.total),
        completed: numberValue(stats.completed),
        failed: numberValue(stats.failed),
        successRate:
          typeof stats.success_rate === "number"
            ? stats.success_rate
            : undefined,
        tasks: failed.map((entry) => {
          const task =
            entry && typeof entry === "object"
              ? (entry as Record<string, unknown>)
              : {};
          return {
            id: typeof task.id === "string" ? task.id : "",
            name: taskName(task),
            status: "failed" as const,
            error:
              typeof task.error === "string" && task.error
                ? task.error
                : undefined,
          };
        }),
      },
    };
  }

  if (payload.subtype === "line_output") {
    const taskId = typeof payload.task_id === "string" ? payload.task_id : "";
    const output = typeof payload.output === "string" ? payload.output : "";
    if (!taskId || !output) return undefined;
    return { kind: "line", taskId, output: output.replace(/\r?\n$/, "") };
  }

  return undefined;
}

const MAX_TASK_OUTPUT = 4000;

function appendLine(
  progress: SubagentProgress,
  taskId: string,
  line: string,
): SubagentProgress {
  const existing = progress.tasks.find((task) => task.id === taskId);
  const tasks = existing
    ? progress.tasks.map((task) =>
        task.id === taskId
          ? {
              ...task,
              status:
                task.status === "pending" ? ("running" as const) : task.status,
              output: task.output
                ? `${task.output}\n${line}`.slice(-MAX_TASK_OUTPUT)
                : line,
            }
          : task,
      )
    : [
        ...progress.tasks,
        {
          id: taskId,
          name: taskId,
          status: "running" as const,
          output: line,
        },
      ];
  return {
    ...progress,
    tasks,
    total: Math.max(progress.total, tasks.length),
  };
}

function mergeSubagent(
  previous: SubagentProgress | undefined,
  next: SubagentProgress,
): SubagentProgress {
  if (!previous || next.state !== "complete") return next;
  const failedById = new Map(next.tasks.map((task) => [task.id, task]));
  const tasks = previous.tasks.map((task) => {
    const failed = failedById.get(task.id);
    if (failed) return failed;
    if (task.status === "pending" || task.status === "running") {
      return { ...task, status: "completed" as const };
    }
    return task;
  });
  for (const task of next.tasks) {
    if (!tasks.some((existing) => existing.id === task.id)) tasks.push(task);
  }
  return { ...next, tasks };
}

export function applySubagentEvent(
  previous: SubagentProgress | undefined,
  event: SubagentEvent | undefined,
): SubagentProgress | undefined {
  if (!event) return previous;
  if (event.kind === "progress") {
    return mergeSubagent(previous, event.progress);
  }
  const base: SubagentProgress = previous ?? {
    state: "running",
    total: 1,
    completed: 0,
    failed: 0,
    tasks: [],
  };
  return appendLine(base, event.taskId, event.output);
}

export function applyNativeSubagent(
  items: TranscriptItem[],
  toolCallId: string,
  event: SubagentEvent,
): TranscriptItem[] {
  const index = items.findIndex(
    (item) => item.kind === "tool" && item.toolCallId === toolCallId,
  );
  if (index < 0) {
    return [
      ...items,
      {
        kind: "tool",
        id: nextId(),
        toolCallId,
        title: toolCallId,
        status: "in_progress",
        subagent: applySubagentEvent(undefined, event),
      },
    ];
  }
  const existing = items[index];
  if (existing.kind !== "tool") return items;
  const next = items.slice();
  next[index] = {
    ...existing,
    subagent: applySubagentEvent(existing.subagent, event),
  };
  return next;
}

function rawInputOf(update: {
  rawInput?: unknown;
}): Record<string, unknown> | undefined {
  const raw = update.rawInput;
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return undefined;
  return raw as Record<string, unknown>;
}

function upsertTool(
  items: TranscriptItem[],
  update: Extract<
    SessionUpdate,
    { sessionUpdate: "tool_call" | "tool_call_update" }
  >,
): TranscriptItem[] {
  const existingIndex = items.findIndex(
    (item) => item.kind === "tool" && item.toolCallId === update.toolCallId,
  );
  const output = textFromContent(update.content);
  const diffs = diffsFromContent(update.content);
  const outcome = toolOutcome(update);
  const toolMeta = toolCallMeta(update);
  const subagent = subagentEvent(update);
  const rawInput = rawInputOf(update);
  const toolKind =
    typeof update.kind === "string" && update.kind ? update.kind : undefined;

  if (existingIndex >= 0) {
    const existing = items[existingIndex];
    if (existing.kind === "tool") {
      const next = items.slice();
      next[existingIndex] = {
        ...existing,
        title: update.title ?? existing.title,
        status: update.status ?? existing.status,
        output: output || existing.output,
        diffs: diffs.length > 0 ? diffs : existing.diffs,
        rawInput: rawInput ?? existing.rawInput,
        outcome: outcome ?? existing.outcome,
        toolName: existing.toolName ?? toolMeta.toolName,
        extensionName: existing.extensionName ?? toolMeta.extensionName,
        toolKind: toolKind ?? existing.toolKind,
        meta: update._meta ?? existing.meta,
        subagent: applySubagentEvent(existing.subagent, subagent),
        raw: update,
      };
      return next;
    }
  }

  return [
    ...items,
    {
      kind: "tool",
      id: nextId(),
      toolCallId: update.toolCallId,
      title: update.title ?? translate("工具调用"),
      status: update.status ?? "pending",
      output: output || undefined,
      diffs: diffs.length > 0 ? diffs : undefined,
      rawInput,
      outcome,
      toolName: toolMeta.toolName,
      extensionName: toolMeta.extensionName,
      toolKind,
      meta: update._meta ?? undefined,
      subagent: applySubagentEvent(undefined, subagent),
      raw: update,
    },
  ];
}

function normalizePlanEntries(entries: unknown): PlanEntryItem[] {
  if (!Array.isArray(entries)) return [];
  const normalized: PlanEntryItem[] = [];
  for (const entry of entries) {
    if (!entry || typeof entry !== "object") continue;
    const raw = entry as Record<string, unknown>;
    if (typeof raw.content !== "string") continue;
    normalized.push({
      content: raw.content,
      status:
        raw.status === "in_progress" || raw.status === "completed"
          ? raw.status
          : "pending",
      priority:
        raw.priority === "high" || raw.priority === "low"
          ? raw.priority
          : "medium",
    });
  }
  return normalized;
}

function replacePlanItem(
  items: TranscriptItem[],
  planId: string | undefined,
  next: {
    entries: PlanEntryItem[];
    markdown?: string;
    path?: string;
    raw?: unknown;
  },
): TranscriptItem[] {
  const hasContent =
    next.entries.length > 0 ||
    (typeof next.markdown === "string" && next.markdown.trim().length > 0);
  const index = items.findIndex(
    (item) => item.kind === "plan" && item.planId === planId,
  );
  if (!hasContent) {
    if (index < 0) return items;
    return [...items.slice(0, index), ...items.slice(index + 1)];
  }
  if (index >= 0) {
    const existing = items[index];
    if (existing.kind !== "plan") return items;
    const replaced: TranscriptItem = {
      ...existing,
      entries: next.entries,
      markdown: next.markdown,
      path: next.path,
      raw: next.raw,
    };
    const copy = items.slice();
    copy[index] = replaced;
    return copy;
  }
  return [
    ...items,
    {
      kind: "plan",
      id: nextId(),
      planId,
      entries: next.entries,
      markdown: next.markdown,
      path: next.path,
      raw: next.raw,
    },
  ];
}

function removePlanItem(
  items: TranscriptItem[],
  planId: unknown,
): TranscriptItem[] {
  if (typeof planId !== "string") return items;
  const index = items.findIndex(
    (item) => item.kind === "plan" && item.planId === planId,
  );
  if (index < 0) return items;
  return [...items.slice(0, index), ...items.slice(index + 1)];
}

function toolOutcome(update: {
  _meta?: { [key: string]: unknown } | null;
}): ToolOutcome | undefined {
  const goose = update._meta?.goose;
  if (!goose || typeof goose !== "object") return undefined;
  const outcome = (goose as Record<string, unknown>).outcome;
  if (!outcome || typeof outcome !== "object") return undefined;
  const raw = outcome as Record<string, unknown>;
  if (typeof raw.code !== "string" || !raw.code) return undefined;
  return {
    code: raw.code,
    source: typeof raw.source === "string" ? raw.source : undefined,
    retryable:
      typeof raw.retryable === "boolean" ? raw.retryable : undefined,
  };
}

export function applyUpdate(
  items: TranscriptItem[],
  notification: SessionNotification,
  options?: { forceNewUserMessage?: boolean; replay?: boolean },
): TranscriptItem[] {
  const update = notification.update;
  const meta = gooseMessageMeta(update);

  switch (update.sessionUpdate) {
    case "user_message_chunk": {
      const rawText = textFromContent(update.content);
      const replayed = replayResourceAttachment(rawText);
      const text = replayed ? "" : rawText;
      const attachments = replayed
        ? [replayed]
        : attachmentsFromContent(update.content);
      const messageId =
        typeof update.messageId === "string" ? update.messageId : undefined;
      const itemMessageId = messageId ?? meta.messageId;
      const last = items[items.length - 1];
      if (last?.kind === "user" && !options?.forceNewUserMessage) {
        if (last.pendingEcho) {
          // The optimistic item already carries the full user text; the
          // backend echo only confirms its message identity (and may add
          // attachments). Appending its text would duplicate the message.
          const sameMessage =
            !itemMessageId ||
            !last.messageId ||
            last.messageId === itemMessageId;
          if (sameMessage) {
            return [
              ...items.slice(0, -1),
              {
                ...last,
                attachments: mergeAttachments(last.attachments, attachments),
                messageId: last.messageId ?? itemMessageId,
                created: last.created ?? meta.created,
                raw: update,
              },
            ];
          }
        } else {
          const sameMessage = options?.replay
            ? Boolean(itemMessageId) &&
              Boolean(last.messageId) &&
              last.messageId === itemMessageId
            : !itemMessageId ||
              !last.messageId ||
              last.messageId === itemMessageId;
          if (sameMessage) {
            return [
              ...items.slice(0, -1),
              {
                ...last,
                text: last.text + text,
                attachments: mergeAttachments(last.attachments, attachments),
                messageId: last.messageId ?? itemMessageId,
                created: last.created ?? meta.created,
                raw: update,
              },
            ];
          }
        }
      }
      if (!text && attachments.length === 0) return items;
      return [
        ...items,
        {
          kind: "user",
          id: nextId(),
          text,
          attachments:
            attachments.length > 0 ? attachments : undefined,
          messageId: itemMessageId,
          created: meta.created,
          raw: update,
        },
      ];
    }
    case "agent_message_chunk":
      return appendText(
        items,
        "assistant",
        textFromContent(update.content),
        meta,
        update,
      );
    case "agent_thought_chunk":
      return appendText(
        items,
        "thought",
        textFromContent(update.content),
        meta,
        update,
      );
    case "tool_call":
    case "tool_call_update":
      return upsertTool(items, update);
    case "plan":
      return replacePlanItem(items, undefined, {
        entries: normalizePlanEntries(
          (update as { entries?: unknown }).entries,
        ),
        raw: update,
      });
    case "plan_update": {
      const plan = (update as {
        plan?: {
          type?: unknown;
          planId?: unknown;
          entries?: unknown;
          content?: unknown;
          path?: unknown;
        };
      }).plan;
      if (!plan || typeof plan.planId !== "string") return items;
      if (plan.type === "markdown") {
        return replacePlanItem(items, plan.planId, {
          entries: [],
          markdown: typeof plan.content === "string" ? plan.content : "",
          path: typeof plan.path === "string" ? plan.path : undefined,
          raw: update,
        });
      }
      if (plan.type === "items") {
        return replacePlanItem(items, plan.planId, {
          entries: normalizePlanEntries(plan.entries),
          raw: update,
        });
      }
      return items;
    }
    case "plan_removed":
      return removePlanItem(
        items,
        (update as { planId?: unknown }).planId,
      );
    // Live session state updates: known by the protocol/client, but they do
    // not change the transcript. Return the same array untouched.
    case "current_mode_update":
    case "session_info_update":
    case "usage_update":
    case "config_option_update":
    case "notice":
    case "available_commands_update":
      return items;
    default:
      return items;
  }
}
