import type { LocalMetrics } from "./metrics";
import { redactText } from "./redaction";

export const MAX_DIAGNOSTIC_EXPORT_BYTES = 512 * 1024;

/** How many conversation entries keep a per-message shape; older ones count only. */
const MAX_SUMMARIZED_MESSAGES = 50;
/** How many argument keys one tool call may name. */
const MAX_LISTED_KEYS = 16;
/** An opaque handle: no whitespace, no separators, no drive letters. */
const IDENTIFIER = /^[A-Za-z0-9][A-Za-z0-9._:@+-]{0,63}$/;

function byteLength(text: string): number {
  return new TextEncoder().encode(text).length;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

/** Total size of every string leaf in a subtree, without keeping any leaf (AC-012). */
function textChars(value: unknown): number {
  if (typeof value === "string") return value.length;
  const children = Array.isArray(value)
    ? value
    : isRecord(value)
      ? Object.values(value)
      : [];
  return children.reduce<number>((sum, child) => sum + textChars(child), 0);
}

/**
 * One content block reduced to its shape. Prompt text, the model's thinking and
 * the whole tool-result body are dropped; a tool call keeps its name and the keys
 * of its arguments, never a value.
 */
function summarizeBlock(block: unknown): Record<string, unknown> {
  const item = isRecord(block) ? block : {};
  const summary: Record<string, unknown> = {
    type: typeof item.type === "string" ? item.type : "unknown",
    chars: textChars(item),
  };
  const call =
    isRecord(item.toolCall) && isRecord(item.toolCall.value)
      ? item.toolCall.value
      : null;
  if (call) {
    if (typeof call.name === "string" && IDENTIFIER.test(call.name)) {
      summary.tool = call.name;
    }
    if (isRecord(call.arguments)) {
      const keys = Object.keys(call.arguments).sort();
      summary.argumentKeys = keys.slice(0, MAX_LISTED_KEYS);
      summary.argumentCount = keys.length;
    }
  }
  const result =
    isRecord(item.toolResult) && isRecord(item.toolResult.value)
      ? item.toolResult.value
      : null;
  if (result) {
    summary.hasResult = true;
    if (typeof result.isError === "boolean") summary.isError = result.isError;
  }
  return summary;
}

function summarizeMessage(message: unknown): Record<string, unknown> {
  const item = isRecord(message) ? message : {};
  const content = Array.isArray(item.content) ? item.content : [];
  return {
    role:
      typeof item.role === "string" && IDENTIFIER.test(item.role)
        ? item.role
        : "unknown",
    chars: textChars(item),
    blocks: content.map(summarizeBlock),
  };
}

/**
 * The conversation becomes counts: messages, roles, text size and per-block
 * shape. This is the surface AC-012 failed on — the prompt, the thinking, every
 * tool argument value and every tool output body used to leave verbatim here.
 *
 * No content hash is added either: a short command is guessable from a 64-bit
 * digest, so a hash would be a reversible copy with extra steps.
 */
function summarizeConversation(value: unknown): Record<string, unknown> {
  const entries = Array.isArray(value) ? value : [];
  const messages = entries.slice(-MAX_SUMMARIZED_MESSAGES).map(summarizeMessage);
  const roles: Record<string, number> = {};
  for (const message of messages) {
    const role = String(message.role);
    roles[role] = (roles[role] ?? 0) + 1;
  }
  return {
    trimmed: true,
    count: entries.length,
    omitted: entries.length - messages.length,
    chars: messages.reduce((sum, message) => sum + Number(message.chars ?? 0), 0),
    roles,
    messages,
  };
}

function summarizeSession(value: unknown): Record<string, unknown> {
  const session = isRecord(value) ? value : {};
  const summary = summarizeConversation(session.conversation);
  // A session id is an opaque handle, not content, and support needs it to line
  // the package up with a report; anything path- or sentence-shaped is dropped.
  if (typeof session.sessionId === "string" && IDENTIFIER.test(session.sessionId)) {
    summary.sessionId = session.sessionId;
  }
  return summary;
}

/**
 * Log bodies are the other place tool output and prompt fragments land, so the
 * default package keeps only how much was logged per surface.
 */
function summarizeLogs(value: unknown): Record<string, unknown> {
  if (!isRecord(value)) return {};
  const summary: Record<string, unknown> = {};
  for (const [name, surface] of Object.entries(value)) {
    if (typeof surface === "number" || typeof surface === "boolean") {
      summary[name] = surface;
    } else if (Array.isArray(surface)) {
      summary[name] = {
        entries: surface.length,
        chars: textChars(surface),
      };
    } else {
      summary[name] = { chars: textChars(surface) };
    }
  }
  return summary;
}

/** Error entries pair a message with the file it came from; the file name is a path and stays out. */
function summarizeErrors(value: unknown): unknown {
  if (!Array.isArray(value)) return value;
  return value.map((entry) => {
    const item = isRecord(entry) ? entry : {};
    const summary: Record<string, unknown> = {};
    if (typeof item.message === "string") summary.message = item.message;
    if (typeof item.path === "string") summary.pathRedacted = true;
    return summary;
  });
}

/** Host runtime events keep their envelope; `detail` is free text and keeps its size only. */
function summarizeBackendDiagnostics(value: unknown): unknown[] {
  if (!Array.isArray(value)) return [];
  return value.map((entry) => {
    const item = isRecord(entry) ? entry : {};
    const summary: Record<string, unknown> = {};
    for (const key of ["at", "backendId", "kind", "event"]) {
      if (typeof item[key] === "number" || typeof item[key] === "string") {
        summary[key] = item[key];
      }
    }
    if (typeof item.detail === "string") summary.detailChars = item.detail.length;
    return summary;
  });
}

/**
 * The default diagnostic package keeps the report's structure and counts but none
 * of its bodies (FR-008, NFR-003, AC-012). Every section that can carry a prompt,
 * a command, a path or tool output has a trimmer here; unknown sections are left
 * alone and still pass through `redactText` over the serialized package. A report
 * that is not even an object is dropped rather than copied: an unexpected shape
 * must fail closed, not ship verbatim.
 */
function sanitizeReport(report: unknown): unknown {
  if (!isRecord(report)) return { trimmed: true };
  const next: Record<string, unknown> = { ...report };
  if ("session" in next) next.session = summarizeSession(next.session);
  if ("logs" in next) next.logs = summarizeLogs(next.logs);
  if ("errors" in next) next.errors = summarizeErrors(next.errors);
  return next;
}

/**
 * Builds the user-triggered diagnostic package (differentiation-visibility
 * FR-008 / R2-4). It contains version, feature flags, local metrics and the
 * structural summary of the diagnostics report, always passed through the
 * existing redaction rules and bounded to `maxBytes`.
 *
 * The default package has no verbatim text: conversation bodies, tool arguments
 * and tool results are replaced by counts (AC-012). There is no "include raw
 * text" variant — the full report is only ever shown on the user's own screen.
 */
export function buildDiagnosticsExport(input: {
  report: unknown;
  metrics: LocalMetrics;
  features: Record<string, boolean>;
  contract?: unknown;
  backendDiagnostics?: unknown;
  now?: Date;
  maxBytes?: number;
}): string {
  const maxBytes = input.maxBytes ?? MAX_DIAGNOSTIC_EXPORT_BYTES;
  const base = {
    version: 1,
    exportedAt: (input.now ?? new Date()).toISOString(),
    metrics: input.metrics,
    features: input.features,
    contract: input.contract ?? null,
    backendDiagnostics: summarizeBackendDiagnostics(input.backendDiagnostics),
    diagnostics: sanitizeReport(input.report),
  };
  const text = redactText(JSON.stringify(base, null, 2));
  if (byteLength(text) <= maxBytes) return text;

  // The summary can still overflow when the host reports many errors or
  // extensions. Metrics and flags are tiny, so the diagnostics body goes first
  // and entirely: a half-truncated package must not read as complete.
  return redactText(
    JSON.stringify(
      {
        ...base,
        diagnostics: { truncated: true },
        truncated: true,
        truncatedAt: "diagnostics",
      },
      null,
      2,
    ),
  );
}

