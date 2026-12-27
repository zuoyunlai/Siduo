import { buildHandoffSeed, type HandoffTargetOption } from "../handoffSeed";
import {
  buildContinuationSeed,
  continuationSupport,
  type ContinuationSourceKind,
  type ContinuationTarget,
} from "../continuation";
import type { AppState, GetState, SetState } from "./store";

export type HandoffPreviewActions = Pick<
  AppState,
  | "openHandoffPreview"
  | "setHandoffTarget"
  | "cancelHandoff"
  | "openContinuationPreview"
  | "setContinuationTarget"
  | "cancelContinuation"
>;

interface HandoffPreviewDeps {
  get: GetState;
  set: SetState;
  /** Backend id that currently owns the active conversation. */
  backendScope: () => string;
}

/**
 * Preview/dialog state for cross-backend handoff and continuation. These
 * actions only build seeds and choose target options; the confirm actions
 * (which create sessions) stay in the store.
 */
export function createHandoffPreviewActions({
  get,
  set,
  backendScope,
}: HandoffPreviewDeps): HandoffPreviewActions {
  return {
    openHandoffPreview({ backendId, backendName, budgetChars, targets }) {
      const state = get();
      const source = state.sessions.find(
        (session) => session.sessionId === state.currentId,
      );
      const sourceTitle = source?.title ?? "";
      const sourceBackendId = backendScope();
      const options: HandoffTargetOption[] =
        targets && targets.length > 0
          ? [...targets]
          : [{ backendId: backendId || sourceBackendId, backendName }];
      const preferred =
        options.find((option) => option.backendId === backendId) ??
        options.find((option) => option.backendId !== sourceBackendId) ??
        options[0];
      const seed = buildHandoffSeed(state.items, {
        sourceThreadId: state.currentThreadId ?? undefined,
        sourceTitle,
        budgetChars,
      });
      set({
        handoff: {
          seed,
          sourceThreadId: state.currentThreadId ?? undefined,
          sourceBackendId,
          sourceTitle,
          targetBackendId: preferred.backendId,
          targetBackendName: preferred.backendName,
          targetOptions: options,
        },
      });
    },

    setHandoffTarget(backendId, backendName) {
      const handoff = get().handoff;
      if (!handoff) return;
      const option = handoff.targetOptions.find(
        (target) => target.backendId === backendId,
      );
      if (!option) return;
      set({
        handoff: {
          ...handoff,
          targetBackendId: option.backendId,
          targetBackendName: option.backendName || backendName,
        },
      });
    },

    cancelHandoff() {
      set({ handoff: null });
    },

    openContinuationPreview({
      sourceKind,
      target,
      targets,
      sourceId,
      sourceLabel,
      chatItems,
      terminalRaw,
      budgetChars,
    }: {
      sourceKind: ContinuationSourceKind;
      target: ContinuationTarget;
      targets?: ContinuationTarget[];
      sourceId?: string;
      sourceLabel?: string;
      chatItems?: AppState["items"];
      terminalRaw?: string;
      budgetChars?: number;
    }) {
      const support = continuationSupport(target);
      const label =
        sourceLabel ??
        (sourceKind === "chat"
          ? (get().sessions.find((session) => session.sessionId === get().currentId)
              ?.title ?? "")
          : (sourceId ?? ""));
      const seed = buildContinuationSeed({
        sourceKind,
        sourceId: sourceId ?? get().currentId ?? undefined,
        sourceLabel: label,
        chatItems: chatItems ?? (sourceKind === "chat" ? get().items : []),
        terminalRaw,
        budgetChars,
      });
      const options =
        targets && targets.length > 0 ? [...targets] : [target];
      set({
        continuation: {
          seed,
          sourceLabel: label,
          target,
          targetOptions: options,
          unsupportedReason: support.enabled ? undefined : support.reason,
        },
      });
    },

    setContinuationTarget(target) {
      const continuation = get().continuation;
      if (!continuation) return;
      const option = continuation.targetOptions.find(
        (candidate) =>
          candidate.backendId === target.backendId &&
          candidate.kind === target.kind,
      );
      if (!option) return;
      const support = continuationSupport(option);
      set({
        continuation: {
          ...continuation,
          target: option,
          unsupportedReason: support.enabled ? undefined : support.reason,
        },
      });
    },

    cancelContinuation() {
      set({ continuation: null });
    },
  };
}
