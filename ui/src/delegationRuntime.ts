import type { SiduoThread } from "./threads";
import type {
  DelegationAsk,
  DelegationDispatch,
  DelegationGate,
  DelegationTask,
  DelegationThreadNode,
} from "./delegation";

export interface OrchestrationMessage {
  messageId: string;
  dispatchId?: string;
  taskId?: string;
  kind: string;
  body: string;
  answer?: string;
  answeredBy?: string;
  parentThreadId?: string;
  deliveryState?: string;
  deliveryAttempts?: number;
  deliveredAt?: string;
  revision?: number;
}

export interface OrchestrationFile {
  revision?: number;
  prunedAtRevision?: number;
  tasks: DelegationTask[];
  dispatches: DelegationDispatch[];
  messages: OrchestrationMessage[];
  gates: DelegationGate[];
}

export const DELIVERABLE_MESSAGE_KINDS = [
  "wake",
  "thread_send",
  "thread_interrupt",
] as const;

export function deliverableMessages(
  messages: OrchestrationFile["messages"] | undefined,
) {
  return (messages ?? []).filter((message) =>
    (DELIVERABLE_MESSAGE_KINDS as readonly string[]).includes(message.kind),
  );
}

export function toDelegationNodes(
  threads: SiduoThread[],
  rootThreadId?: string,
): DelegationThreadNode[] {
  return threads.map((thread) => ({
    threadId: thread.threadId,
    backendId: thread.backendId,
    title: thread.title,
    acpSessionId: thread.acpSessionId,
    parentThreadId: thread.parentThreadId,
    readOnly: Boolean(thread.parentThreadId) && thread.threadId !== rootThreadId,
  }));
}

export function childThreadTitles(threads: SiduoThread[]): Record<string, string> {
  const childMap: Record<string, string> = {};
  for (const thread of threads) {
    if (thread.parentThreadId && thread.acpSessionId) {
      childMap[`${thread.backendId}:${thread.acpSessionId}`] = thread.title;
    }
  }
  return childMap;
}

export function mapDelegationAsks(
  messages: OrchestrationFile["messages"] | undefined,
  dispatches: OrchestrationFile["dispatches"] | undefined,
): DelegationAsk[] {
  // Index dispatches by id once so mapping asks stays O(messages + dispatches)
  // instead of O(messages × dispatches) (audit C3). First match wins, same as
  // the previous linear find.
  const byDispatchId = new Map<string, DelegationDispatch>();
  for (const dispatch of dispatches ?? []) {
    if (!byDispatchId.has(dispatch.dispatchId)) {
      byDispatchId.set(dispatch.dispatchId, dispatch);
    }
  }
  return (messages ?? [])
    .filter((message) => message.kind === "ask" && !message.answer)
    .map((message) => {
      const dispatch =
        message.dispatchId === undefined
          ? undefined
          : byDispatchId.get(message.dispatchId);
      return {
        messageId: message.messageId,
        taskId: message.taskId,
        dispatchId: message.dispatchId,
        threadId: dispatch?.threadId,
        body: message.body,
        answer: message.answer,
        answeredBy: message.answeredBy,
      };
    });
}

/** Value equality for the delegated session-title map (FR-031). */
export function sameDelegatedSessions(
  left: Record<string, string> | undefined,
  right: Record<string, string> | undefined,
): boolean {
  const a = left ?? {};
  const b = right ?? {};
  const aKeys = Object.keys(a);
  const bKeys = Object.keys(b);
  if (aKeys.length !== bKeys.length) return false;
  return aKeys.every((key) => Object.prototype.hasOwnProperty.call(b, key) && a[key] === b[key]);
}

/** Value equality for mirrored asks (FR-031). */
export function sameDelegationAsks(
  left: DelegationAsk[] | undefined,
  right: DelegationAsk[] | undefined,
): boolean {
  const a = left ?? [];
  const b = right ?? [];
  if (a.length !== b.length) return false;
  return a.every((item, index) => {
    const other = b[index];
    return (
      item.messageId === other.messageId &&
      item.taskId === other.taskId &&
      item.dispatchId === other.dispatchId &&
      item.threadId === other.threadId &&
      item.body === other.body &&
      item.answer === other.answer &&
      item.answeredBy === other.answeredBy
    );
  });
}

/** Value equality for mirrored gates (FR-031). */
export function sameDelegationGates(
  left: DelegationGate[] | undefined,
  right: DelegationGate[] | undefined,
): boolean {
  const a = left ?? [];
  const b = right ?? [];
  if (a.length !== b.length) return false;
  return a.every((item, index) => {
    const other = b[index];
    return (
      item.gateId === other.gateId &&
      item.taskId === other.taskId &&
      item.question === other.question &&
      item.resolution === other.resolution &&
      item.answeredBy === other.answeredBy &&
      item.revision === other.revision &&
      item.options.length === other.options.length &&
      item.options.every((option, optionIndex) => option === other.options[optionIndex])
    );
  });
}
