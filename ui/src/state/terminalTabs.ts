import type { AppState, SetState, TerminalTab } from "./store";

export type TerminalTabsState = Pick<AppState, "terminalTabs" | "activeTerminalId">;

/** Adds a terminal tab and makes it the active one. */
export function addTerminalTabState(
  state: TerminalTabsState,
  tab: TerminalTab,
): TerminalTabsState {
  return {
    terminalTabs: [...state.terminalTabs, tab],
    activeTerminalId: tab.id,
  };
}

/**
 * Removes a tab. When it was active, the previous tab (or the first remaining
 * tab, or null) becomes active; removing an inactive tab leaves the active id
 * untouched.
 */
export function removeTerminalTabState(
  state: TerminalTabsState,
  id: string,
): TerminalTabsState {
  const index = state.terminalTabs.findIndex((tab) => tab.id === id);
  const terminalTabs = state.terminalTabs.filter((tab) => tab.id !== id);
  const activeTerminalId =
    state.activeTerminalId === id
      ? (terminalTabs[Math.max(0, index - 1)]?.id ?? terminalTabs[0]?.id ?? null)
      : state.activeTerminalId;
  return { terminalTabs, activeTerminalId };
}

export function clearTerminalTabsState(): TerminalTabsState {
  return { terminalTabs: [], activeTerminalId: null };
}

export type TerminalTabActions = Pick<
  AppState,
  "addTerminalTab" | "removeTerminalTab" | "setActiveTerminalId" | "clearTerminalTabs"
>;

/** Store actions for the terminal-tab slice; state transitions stay pure above. */
export function createTerminalTabActions(set: SetState): TerminalTabActions {
  return {
    addTerminalTab(tab) {
      set((state) => addTerminalTabState(state, tab));
    },
    removeTerminalTab(id) {
      set((state) => removeTerminalTabState(state, id));
    },
    setActiveTerminalId(id) {
      set({ activeTerminalId: id });
    },
    clearTerminalTabs() {
      set(clearTerminalTabsState());
    },
  };
}
