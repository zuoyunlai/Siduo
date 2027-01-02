import { useCallback } from "react";

import {
  confirmDialog,
  type ConfirmOptions,
} from "../components/ConfirmDialog";

/**
 * The delete-confirmation guard every settings panel writes by hand.
 *
 * The repeated shape is a `confirmDialog` call whose options carry the
 * localized title and confirm label, followed by the destructive call. This
 * hook owns the guard itself: it defaults to the destructive styling, runs the
 * action only when the user confirms, and reports whether the action ran.
 *
 * The caller keeps ownership of what "delete X" means and of the messages.
 */
export interface ConfirmDelete {
  /**
   * Asks for confirmation, then runs `action`. Resolves to `false` when the
   * user cancels (the action does not run). An exception thrown by `action`
   * propagates to the caller.
   */
  confirmDelete: (
    options: ConfirmOptions,
    action: () => void | Promise<void>,
  ) => Promise<boolean>;
}

export function useConfirmDelete(): ConfirmDelete {
  const confirmDelete = useCallback(
    async (options: ConfirmOptions, action: () => void | Promise<void>) => {
      const confirmed = await confirmDialog({ destructive: true, ...options });
      if (!confirmed) return false;
      await action();
      return true;
    },
    [],
  );

  return { confirmDelete };
}
