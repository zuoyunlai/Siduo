import { useCallback, useState } from "react";

import { errorText } from "../errors";

/**
 * The connection-test state machine every settings panel writes by hand.
 *
 * Two shapes show up in the panels:
 *
 * - a single connection that is tested on its own (`running` plus an outcome), and
 * - a per-target status table when a list of servers can each be tested
 *   independently.
 *
 * Both are the same machine with a different key, so both live here. The hook
 * owns the bookkeeping; the panel owns what a finished test means for its
 * transport, which is why the outcome is carried as an opaque value.
 */

/** The state of one target that can be tested. */
export type ConnectionTestState<T> =
  | { phase: "idle" }
  | { phase: "running" }
  | { phase: "done"; value: T }
  | { phase: "failed"; message: string }
  /** The panel decided not to run a test for this target. */
  | { phase: "skipped" };

/** Reports a failed test before the hook turns it into a message. */
export type ConnectionTestErrorHandler = (error: unknown) => void;

/** The single-target variant: one connection that is tested on its own. */
export interface ConnectionTest<T> {
  /** The state of the connection under test. */
  state: ConnectionTestState<T>;
  /** Runs the test, tracking the phase and turning a throw into a message. */
  run: (
    test: () => Promise<T>,
    onError?: ConnectionTestErrorHandler,
  ) => Promise<void>;
}

export function useConnectionTest<T>(): ConnectionTest<T> {
  const [state, setState] = useState<ConnectionTestState<T>>({ phase: "idle" });

  const run = useCallback(
    async (test: () => Promise<T>, onError?: ConnectionTestErrorHandler) => {
      setState({ phase: "running" });
      try {
        const value = await test();
        setState({ phase: "done", value });
      } catch (failure) {
        onError?.(failure);
        setState({ phase: "failed", message: errorText(failure) });
      }
    },
    [],
  );

  return { state, run };
}

/**
 * The per-target variant: a list of servers that can each be tested on their
 * own, so the panel keeps one entry per target instead of a single flag.
 */
export interface ConnectionTestTable<T> {
  /** The state of each target, keyed by target id. */
  states: Record<string, ConnectionTestState<T>>;
  /** Runs the test for one target. */
  runTarget: (
    key: string,
    test: () => Promise<T>,
    onError?: ConnectionTestErrorHandler,
  ) => Promise<void>;
  /** Marks a target as not testable, e.g. because it still needs a confirmation. */
  skipTarget: (key: string) => void;
  /** Removes a target's state, e.g. after the target is deleted. */
  forgetTarget: (key: string) => void;
}

export function useConnectionTestTable<T>(): ConnectionTestTable<T> {
  const [states, setStates] = useState<Record<string, ConnectionTestState<T>>>({});

  const runTarget = useCallback(
    async (
      key: string,
      test: () => Promise<T>,
      onError?: ConnectionTestErrorHandler,
    ) => {
      setStates((previous) => ({
        ...previous,
        [key]: { phase: "running" },
      }));
      try {
        const value = await test();
        setStates((previous) => ({
          ...previous,
          [key]: { phase: "done", value },
        }));
      } catch (failure) {
        onError?.(failure);
        setStates((previous) => ({
          ...previous,
          [key]: { phase: "failed", message: errorText(failure) },
        }));
      }
    },
    [],
  );

  const skipTarget = useCallback((key: string) => {
    setStates((previous) => ({
      ...previous,
      [key]: { phase: "skipped" },
    }));
  }, []);

  const forgetTarget = useCallback((key: string) => {
    setStates((previous) => {
      if (!(key in previous)) return previous;
      const next = { ...previous };
      delete next[key];
      return next;
    });
  }, []);

  return { states, runTarget, skipTarget, forgetTarget };
}
