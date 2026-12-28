import { useEffect, type RefObject } from "react";

const FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])';

function collectFocusable(container: HTMLElement): HTMLElement[] {
  return Array.from(
    container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
  ).filter((element) => {
    if (element.hasAttribute("disabled")) return false;
    if (element.getAttribute("tabindex") === "-1") return false;
    const hiddenAncestor = element.closest(
      '[hidden], [aria-hidden="true"]',
    );
    if (hiddenAncestor && container.contains(hiddenAncestor)) return false;
    return true;
  });
}

/**
 * Keeps keyboard focus inside a modal dialog (NFR-004).
 *
 * Listens for `Tab` at document level (capture) so it also sees keys when focus
 * escaped the dialog to the page: from the last focusable element Tab wraps to
 * the first, from the first Shift+Tab wraps to the last, and when focus is
 * outside the container (or on body) Tab pulls it back to the first focusable
 * element. Keys belonging to another open dialog are left alone. With no
 * focusable elements, focus stays on the container. Initial focus and focus
 * restoration on close remain the caller's concern.
 */
export function useFocusTrap<T extends HTMLElement>(
  ref: RefObject<T | null>,
  active = true,
): void {
  useEffect(() => {
    const container = ref.current;
    if (!active || !container) return;
    const dialog: T = container;

    function onKeyDown(event: KeyboardEvent) {
      if (event.key !== "Tab") return;
      const current = document.activeElement;
      const targetInside =
        event.target instanceof Node && dialog.contains(event.target);
      const activeInside = current instanceof Node && dialog.contains(current);
      const escaped = current === null || current === document.body;
      // Another dialog owns the focus: leave its Tab handling to that dialog.
      if (!targetInside && !activeInside && !escaped) return;
      const focusable = collectFocusable(dialog);
      if (focusable.length === 0) {
        event.preventDefault();
        dialog.focus();
        return;
      }
      const first = focusable[0]!;
      const last = focusable[focusable.length - 1]!;
      const inside = activeInside;
      if (event.shiftKey) {
        if (!inside || current === first) {
          event.preventDefault();
          last.focus();
        }
        return;
      }
      if (!inside || current === last) {
        event.preventDefault();
        first.focus();
      }
    }

    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [ref, active]);
}
