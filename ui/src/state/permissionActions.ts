import type {
  RequestPermissionRequest,
  RequestPermissionResponse,
} from "@agentclientprotocol/sdk/unstable";
import { removeAttentionItem, type AttentionItem } from "./attention";
import { recordApproval } from "../metrics";
import { recordApprovalTrace } from "../approvalTrace";
import type { AppState, GetState } from "./store";

export interface PendingPermission {
  attentionId: string;
  sessionId: string;
  backendId: string;
  threadId?: string;
  request: RequestPermissionRequest;
  resolve: (response: RequestPermissionResponse) => void;
}

export type PermissionActions = Pick<
  AppState,
  | "answerPermission"
  | "answerPermissionForSession"
  | "rejectPermission"
  | "answerElicitation"
  | "declineElicitation"
  | "cancelElicitation"
>;

interface PermissionDeps {
  get: GetState;
  getPending: () => PendingPermission[];
  getAttentionItems: () => AttentionItem[];
  setAttentionItems: (items: AttentionItem[]) => void;
  publishAttention: () => void;
  backendScope: () => string;
  syncPermissionState: () => void;
  resolveElicitation: (
    action: "accept" | "decline" | "cancel",
    content?: Record<string, unknown>,
  ) => void;
}

/**
 * Pending permission decisions and elicitation answers. The store still owns
 * the mutable pending arrays and attention list; transitions and approval
 * recording live here.
 */
export function createPermissionActions({
  get,
  getPending,
  getAttentionItems,
  setAttentionItems,
  publishAttention,
  backendScope,
  syncPermissionState,
  resolveElicitation,
}: PermissionDeps): PermissionActions {
  return {
    answerPermission(optionId: string) {
      if (get().readOnly) return;
      const current = get().permission;
      const target = current?.sessionId ?? get().currentId;
      if (!target) return;
      get().answerPermissionForSession(target, optionId, current?.backendId);
      syncPermissionState();
    },

    answerPermissionForSession(sessionId, optionId, backendId) {
      const pending = getPending();
      const index = pending.findIndex(
        (item) =>
          item.sessionId === sessionId &&
          (backendId ? item.backendId === backendId : item.backendId === backendScope()),
      );
      if (index < 0) {
        if (!backendId) return false;
        return false;
      }
      const [first] = pending.splice(index, 1);
      setAttentionItems(removeAttentionItem(getAttentionItems(), first.attentionId));
      publishAttention();
      const chosen = first.request.options.find(
        (option) => option.optionId === optionId,
      );
      const selected = Boolean(chosen);
      const allowed = Boolean(
        chosen && String(chosen.kind ?? optionId).startsWith("allow"),
      );
      recordApproval(allowed);
      recordApprovalTrace({
        sessionId: first.sessionId,
        backendId: first.backendId,
        title: first.request.toolCall?.title ?? "",
        ...(chosen?.kind ? { optionKind: String(chosen.kind) } : {}),
        decision: selected ? (allowed ? "allowed" : "rejected") : "cancelled",
      });
      first.resolve(
        selected
          ? { outcome: { outcome: "selected", optionId } }
          : { outcome: { outcome: "cancelled" } },
      );
      syncPermissionState();
      return true;
    },

    rejectPermission() {
      if (get().readOnly) return;
      const current = get().permission;
      const target = current?.sessionId ?? get().currentId;
      if (!target) return;
      const pending = getPending().find(
        (item) =>
          item.sessionId === target &&
          item.backendId === (current?.backendId ?? backendScope()),
      );
      if (!pending) return;
      const rejectOption = pending.request.options.find(
        (option) =>
          option.kind === "reject_once" || option.kind === "reject_always",
      );
      get().answerPermissionForSession(
        target,
        rejectOption?.optionId ?? "",
        pending.backendId,
      );
      syncPermissionState();
    },

    async answerElicitation(content) {
      resolveElicitation("accept", content);
    },

    async declineElicitation() {
      resolveElicitation("decline");
    },

    async cancelElicitation() {
      resolveElicitation("cancel");
    },
  };
}
