import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Composer, type ComposerFanout } from "./Composer";

afterEach(cleanup);

function renderFanout(overrides: Partial<ComposerFanout> = {}) {
  const fanout: ComposerFanout = {
    backends: [
      { value: "claude", label: "Claude" },
      { value: "codex", label: "Codex" },
    ],
    selected: ["claude"],
    onChange: vi.fn(),
    sharedWorkspace: false,
    onSharedWorkspaceChange: vi.fn(),
    ...overrides,
  };
  render(
    <Composer
      streaming={false}
      value=""
      onChange={() => {}}
      onSend={() => {}}
      onCancel={() => {}}
      fanout={fanout}
    />,
  );
  return fanout;
}

describe("Composer fan-out selector (P3 T045)", () => {
  it("selects multiple backends and defaults to independent worktrees", () => {
    const fanout = renderFanout();
    fireEvent.click(screen.getByRole("button", { name: "并行扇出后端" }));
    expect(screen.getByLabelText("Claude")).toBeChecked();
    expect(screen.getByLabelText("Codex")).not.toBeChecked();
    expect(screen.getByText("默认每个后端使用独立 worktree。")).toBeTruthy();
    fireEvent.click(screen.getByLabelText("Codex"));
    expect(fanout.onChange).toHaveBeenCalledWith(["claude", "codex"]);
    fireEvent.click(screen.getByLabelText("Claude"));
    expect(fanout.onChange).toHaveBeenCalledWith([]);
  });

  it("warns when sharing the same workspace is explicitly enabled", () => {
    const fanout = renderFanout({ sharedWorkspace: true });
    fireEvent.click(screen.getByRole("button", { name: "并行扇出后端" }));
    expect(screen.getByText("共享工作区会有并发修改风险。")).toBeTruthy();
    fireEvent.click(screen.getByLabelText("共享同一工作区"));
    expect(fanout.onSharedWorkspaceChange).toHaveBeenCalledWith(false);
  });

  it("closes the popover when the pointer leaves (after the grace period) or when clicking outside", async () => {
    renderFanout();
    const trigger = screen.getByRole("button", { name: "并行扇出后端" });
    fireEvent.click(trigger);
    expect(screen.getByLabelText("Claude")).toBeTruthy();

    fireEvent.mouseLeave(trigger.parentElement!);
    // Hover dismissal rides a 250 ms grace period so the pointer can travel
    // from the trigger up to the popover without closing it mid-flight.
    await waitFor(
      () => expect(screen.queryByLabelText("Claude")).toBeNull(),
      { timeout: 600 },
    );

    fireEvent.click(trigger);
    expect(screen.getByLabelText("Claude")).toBeTruthy();
    fireEvent.mouseDown(document.body);
    expect(screen.queryByLabelText("Claude")).toBeNull();
  });
});
