import { useCallback, useEffect, useRef, type RefObject } from "react";

/**
 * Hover-dismissal for click-toggled chip menus (button + adjacent popover in
 * one wrapper). Moving the pointer out of the wrapper schedules a close after
 * a short grace period; re-entering the wrapper (including the popover, which
 * is a DOM descendant) cancels it. While keyboard focus stays inside the
 * wrapper — typing in a search box, arrowing through options — the dismissal
 * is suppressed, so hover-out never yanks a menu away from keyboard users.
 *
 * The grace period is what makes this usable for popovers anchored above a
 * distant button: crossing the non-menu gap between button and popover counts
 * as leaving only if the pointer dwells outside longer than the grace period.
 */
export function usePopoverHoverDismiss(
  open: boolean,
  close: () => void,
  rootRef: RefObject<HTMLElement | null>,
  graceMs = 250,
): {
  onMouseEnter: () => void;
  onMouseLeave: () => void;
} {
  const timerRef = useRef<number | null>(null);
  const closeRef = useRef(close);
  closeRef.current = close;

  useEffect(() => {
    if (open) return;
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, [open]);

  useEffect(
    () => () => {
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    },
    [],
  );

  const cancel = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const onMouseLeave = useCallback(() => {
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null;
      const active = document.activeElement;
      if (active instanceof Node && rootRef.current?.contains(active)) return;
      closeRef.current();
    }, graceMs);
  }, [graceMs, rootRef]);

  const onMouseEnter = useCallback(() => cancel(), [cancel]);

  return { onMouseEnter, onMouseLeave };
}
