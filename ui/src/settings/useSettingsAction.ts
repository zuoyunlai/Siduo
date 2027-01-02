import { useCallback, useState } from "react";

import { errorText } from "../errors";

/**
 * The save/error state machine every settings panel writes by hand.
 *
 * The repeated shape is:
 *
 * ```ts
 * setSaving(true);
 * setError(null);
 * try {
 *   await doThing();
 *   setMessage(t("已保存"));
 * } catch (failure) {
 *   setError(errorText(failure));
 * } finally {
 *   setSaving(false);
 * }
 * ```
 *
 * `run` does the bookkeeping and leaves the panel's own work to a callback, so
 * the panel still decides what a successful save means.
 */
export interface SettingsAction {
  /** True while an action is in flight. */
  saving: boolean;
  /** The failure of the last action, or null. */
  error: string | null;
  /**
   * Reports a failure the action did not produce, such as a load error that
   * shares the same slot as the save error.
   */
  setError: (error: string | null) => void;
  /** Clears the previous failure before the next action. */
  clearError: () => void;
  /**
   * Runs `action`, tracking the saving flag and turning a thrown value into a
   * readable message.
   */
  run: (action: () => Promise<void>) => Promise<void>;
}

export function useSettingsAction(): SettingsAction {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const clearError = useCallback(() => setError(null), []);

  const run = useCallback(async (action: () => Promise<void>) => {
    setSaving(true);
    setError(null);
    try {
      await action();
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setSaving(false);
    }
  }, []);

  return { saving, error, setError, clearError, run };
}
