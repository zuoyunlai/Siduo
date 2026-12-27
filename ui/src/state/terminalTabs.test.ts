import { describe, expect, it, vi } from "vitest";
import type { AppState, TerminalTab } from "./store";
import {
  addTerminalTabState,
  clearTerminalTabsState,
  createTerminalTabActions,
  removeTerminalTabState,
} from "./terminalTabs";

function tab(id: string): TerminalTab {
  return { id, title: id, workspace: "G:/work" };
}

function state(
  ids: string[],
  activeTerminalId: string | null,
): Pick<AppState, "terminalTabs" | "activeTerminalId"> {
  return { terminalTabs: ids.map(tab), activeTerminalId };
}

describe("terminal tab state transitions", () => {
  it("adds a tab and activates it", () => {
    const next = addTerminalTabState(state(["a"], "a"), tab("b"));
    expect(next.terminalTabs.map((item) => item.id)).toEqual(["a", "b"]);
    expect(next.activeTerminalId).toBe("b");
  });

  it("removes an active tab and selects its previous neighbor", () => {
    expect(removeTerminalTabState(state(["a", "b", "c"], "b"), "b")).toEqual({
      terminalTabs: [tab("a"), tab("c")],
      activeTerminalId: "a",
    });
    expect(removeTerminalTabState(state(["a", "b", "c"], "a"), "a")).toMatchObject({
      activeTerminalId: "b",
    });
  });

  it("removing the last remaining active tab yields null", () => {
    expect(removeTerminalTabState(state(["a"], "a"), "a")).toEqual({
      terminalTabs: [],
      activeTerminalId: null,
    });
  });

  it("removing an inactive tab keeps the active id", () => {
    expect(removeTerminalTabState(state(["a", "b", "c"], "c"), "b")).toEqual({
      terminalTabs: [tab("a"), tab("c")],
      activeTerminalId: "c",
    });
  });

  it("clears all tabs and the active id", () => {
    expect(clearTerminalTabsState()).toEqual({ terminalTabs: [], activeTerminalId: null });
  });

  it("wires the pure transitions through set()", () => {
    let current = state(["a"], "a");
    const set = vi.fn((partial: Partial<AppState> | ((s: AppState) => Partial<AppState>)) => {
      const patch = typeof partial === "function" ? partial({ ...(current as AppState) }) : partial;
      current = { ...current, ...patch };
    });
    const actions = createTerminalTabActions(set as unknown as Parameters<typeof createTerminalTabActions>[0]);
    actions.addTerminalTab(tab("b"));
    expect(current.activeTerminalId).toBe("b");
    actions.removeTerminalTab("b");
    expect(current.terminalTabs.map((item) => item.id)).toEqual(["a"]);
    expect(current.activeTerminalId).toBe("a");
    actions.setActiveTerminalId("a");
    actions.clearTerminalTabs();
    expect(current).toEqual({ terminalTabs: [], activeTerminalId: null });
    expect(set).toHaveBeenCalledTimes(4);
  });
});
