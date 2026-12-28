import { createElement, useRef, type ReactNode } from "react";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useFocusTrap } from "./useFocusTrap";

function Trap({
  id = "trap",
  active = true,
  children,
}: {
  id?: string;
  active?: boolean;
  children?: ReactNode;
}) {
  const ref = useRef<HTMLDivElement | null>(null);
  useFocusTrap(ref, active);
  return createElement(
    "div",
    { ref, "data-testid": id, tabIndex: -1 },
    children,
  );
}

function buttons(prefix: string) {
  return [
    createElement(
      "button",
      { key: `${prefix}-first`, "data-testid": `${prefix}-first` },
      "first",
    ),
    createElement("input", {
      key: `${prefix}-middle`,
      "data-testid": `${prefix}-middle`,
    }),
    createElement(
      "button",
      { key: `${prefix}-last`, "data-testid": `${prefix}-last` },
      "last",
    ),
  ];
}

describe("useFocusTrap", () => {
  afterEach(cleanup);

  it("wraps Tab from the last focusable element to the first", () => {
    const view = render(createElement(Trap, null, buttons("a")));
    const dialog = view.getByTestId("trap");
    const first = view.getByTestId("a-first");
    const last = view.getByTestId("a-last");

    last.focus();
    expect(last).toHaveFocus();

    expect(fireEvent.keyDown(last, { key: "Tab" })).toBe(false);
    expect(first).toHaveFocus();
    expect(dialog.contains(document.activeElement)).toBe(true);
  });

  it("wraps Shift+Tab from the first focusable element to the last", () => {
    const view = render(createElement(Trap, null, buttons("a")));
    const dialog = view.getByTestId("trap");
    const first = view.getByTestId("a-first");
    const last = view.getByTestId("a-last");

    first.focus();
    expect(first).toHaveFocus();

    expect(
      fireEvent.keyDown(first, { key: "Tab", shiftKey: true }),
    ).toBe(false);
    expect(last).toHaveFocus();
    expect(dialog.contains(document.activeElement)).toBe(true);
  });

  it("pulls focus into the dialog when Tab is pressed while focus is outside", () => {
    const outside = document.createElement("button");
    document.body.appendChild(outside);
    const view = render(createElement(Trap, null, buttons("a")));
    const dialog = view.getByTestId("trap");
    const first = view.getByTestId("a-first");

    outside.focus();
    expect(outside).toHaveFocus();
    expect(fireEvent.keyDown(dialog, { key: "Tab" })).toBe(false);
    expect(first).toHaveFocus();
    expect(dialog.contains(document.activeElement)).toBe(true);

    outside.focus();
    expect(
      fireEvent.keyDown(dialog, { key: "Tab", shiftKey: true }),
    ).toBe(false);
    expect(view.getByTestId("a-last")).toHaveFocus();
    outside.remove();
  });

  it("leaves internal Tab presses to the browser default", () => {
    const view = render(createElement(Trap, null, buttons("a")));
    const middle = view.getByTestId("a-middle");

    middle.focus();
    expect(fireEvent.keyDown(middle, { key: "Tab" })).toBe(true);
    expect(middle).toHaveFocus();
    expect(
      fireEvent.keyDown(middle, { key: "Tab", shiftKey: true }),
    ).toBe(true);
    expect(middle).toHaveFocus();
  });

  it("ignores keys other than Tab", () => {
    const view = render(createElement(Trap, null, buttons("a")));
    const last = view.getByTestId("a-last");
    last.focus();
    expect(fireEvent.keyDown(last, { key: "Enter" })).toBe(true);
    expect(last).toHaveFocus();
    expect(fireEvent.keyDown(last, { key: "Escape" })).toBe(true);
    expect(last).toHaveFocus();
  });

  it("keeps focus on the container when there are no focusable elements", () => {
    const view = render(createElement(Trap, null, null));
    const dialog = view.getByTestId("trap");
    dialog.focus();
    expect(dialog).toHaveFocus();

    expect(fireEvent.keyDown(dialog, { key: "Tab" })).toBe(false);
    expect(dialog).toHaveFocus();
    expect(fireEvent.keyDown(dialog, { key: "Tab", shiftKey: true })).toBe(
      false,
    );
    expect(dialog).toHaveFocus();
  });

  it("still prevents Tab and attempts focus on a container without tabIndex", () => {
    function Bare() {
      const ref = useRef<HTMLDivElement | null>(null);
      useFocusTrap(ref);
      return createElement("div", { ref, "data-testid": "bare" });
    }
    const view = render(createElement(Bare));
    const bare = view.getByTestId("bare");
    const focusSpy = vi.spyOn(bare, "focus");
    expect(fireEvent.keyDown(bare, { key: "Tab" })).toBe(false);
    expect(focusSpy).toHaveBeenCalledTimes(1);
    focusSpy.mockRestore();
  });

  it("excludes disabled, aria-hidden, hidden and tabindex=-1 elements", () => {
    const view = render(
      createElement(
        Trap,
        null,
        createElement(
          "button",
          { key: "disabled", disabled: true, "data-testid": "disabled" },
          "disabled",
        ),
        createElement(
          "div",
          { key: "hidden-wrap", "aria-hidden": "true" },
          createElement(
            "button",
            { key: "aria-hidden", "data-testid": "aria-hidden" },
            "aria-hidden",
          ),
        ),
        createElement(
          "button",
          { key: "hidden", hidden: true, "data-testid": "hidden" },
          "hidden",
        ),
        createElement(
          "button",
          { key: "tabneg", tabIndex: -1, "data-testid": "tabneg" },
          "tabneg",
        ),
        createElement(
          "button",
          { key: "real-first", "data-testid": "real-first" },
          "first",
        ),
        createElement(
          "button",
          { key: "real-last", "data-testid": "real-last" },
          "last",
        ),
      ),
    );
    const realFirst = view.getByTestId("real-first");
    const realLast = view.getByTestId("real-last");

    realLast.focus();
    expect(fireEvent.keyDown(realLast, { key: "Tab" })).toBe(false);
    expect(realFirst).toHaveFocus();

    expect(
      fireEvent.keyDown(realFirst, { key: "Tab", shiftKey: true }),
    ).toBe(false);
    expect(realLast).toHaveFocus();
  });

  it("traps independently in each of multiple modals", () => {
    const view = render(
      createElement(
        "div",
        null,
        createElement(Trap, { key: "a", id: "trap-a" }, buttons("a")),
        createElement(Trap, { key: "b", id: "trap-b" }, buttons("b")),
      ),
    );
    const aFirst = view.getByTestId("a-first");
    const aLast = view.getByTestId("a-last");
    const bFirst = view.getByTestId("b-first");
    const bLast = view.getByTestId("b-last");

    aLast.focus();
    expect(fireEvent.keyDown(aLast, { key: "Tab" })).toBe(false);
    expect(aFirst).toHaveFocus();

    bLast.focus();
    expect(fireEvent.keyDown(bLast, { key: "Tab" })).toBe(false);
    expect(bFirst).toHaveFocus();
  });

  it("attaches only while active and detaches on unmount", () => {
    const view = render(createElement(Trap, { active: false }, buttons("a")));
    const last = view.getByTestId("a-last");
    last.focus();
    expect(fireEvent.keyDown(last, { key: "Tab" })).toBe(true);
    expect(last).toHaveFocus();

    view.rerender(createElement(Trap, { active: true }, buttons("a")));
    last.focus();
    expect(fireEvent.keyDown(last, { key: "Tab" })).toBe(false);
    expect(view.getByTestId("a-first")).toHaveFocus();

    const dialog = view.getByTestId("trap");
    const outside = document.createElement("button");
    document.body.appendChild(outside);
    outside.focus();
    view.unmount();
    expect(fireEvent.keyDown(dialog, { key: "Tab" })).toBe(true);
    expect(outside).toHaveFocus();
    outside.remove();
  });
});
