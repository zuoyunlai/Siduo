import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useRef, useState } from "react";
import {
  usePopoverHoverDismiss,
} from "./usePopoverHoverDismiss";

function Harness({
  focusInside = false,
  graceMs,
}: {
  focusInside?: boolean;
  graceMs?: number;
}) {
  const rootRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(true);
  const hover = usePopoverHoverDismiss(
    open,
    () => setOpen(false),
    rootRef,
    graceMs ?? 250,
  );
  return (
    <div>
      <div ref={rootRef} {...hover}>
        <button type="button" onClick={() => setOpen(true)}>
          open
        </button>
        {open ? (
          <div>
            {focusInside ? (
              <input aria-label="inside-input" autoFocus />
            ) : null}
            <span>menu</span>
          </div>
        ) : null}
      </div>
      <span data-testid="state">{open ? "open" : "closed"}</span>
    </div>
  );
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
  cleanup();
});

describe("usePopoverHoverDismiss", () => {
  it("closes after the grace period once the pointer leaves", () => {
    render(<Harness />);
    fireEvent.mouseLeave(screen.getByText("menu").parentElement!.parentElement!);
    expect(screen.getByTestId("state")).toHaveTextContent("open");
    act(() => {
      vi.advanceTimersByTime(250);
    });
    expect(screen.getByTestId("state")).toHaveTextContent("closed");
  });

  it("keeps the menu open when the pointer comes back within the grace period", () => {
    render(<Harness />);
    const root = screen.getByText("menu").parentElement!.parentElement!;
    fireEvent.mouseLeave(root);
    act(() => {
      vi.advanceTimersByTime(200);
    });
    fireEvent.mouseEnter(root);
    act(() => {
      vi.advanceTimersByTime(400);
    });
    expect(screen.getByTestId("state")).toHaveTextContent("open");
  });

  it("does not close while keyboard focus stays inside the wrapper", () => {
    render(<Harness focusInside />);
    fireEvent.mouseLeave(screen.getByText("menu").parentElement!.parentElement!);
    act(() => {
      vi.advanceTimersByTime(400);
    });
    expect(screen.getByTestId("state")).toHaveTextContent("open");
  });
});
