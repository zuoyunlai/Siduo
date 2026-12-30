import { useEffect, useId, useRef, useSyncExternalStore } from "react";
import { useT } from "../i18n";
import { useShortcutScope } from "../shortcuts/ShortcutProvider";
import { useFocusTrap } from "../useFocusTrap";

export interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  destructive?: boolean;
  onConfirm: () => void | Promise<void>;
  onCancel: () => void;
}

/** Options for the imperative {@link confirmDialog} helper (FR-001/FR-002). */
export interface ConfirmOptions {
  /** Localized heading; former `window.confirm` questions go here. */
  title: string;
  description?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  destructive?: boolean;
}

/**
 * In-app confirmation dialog (FR-001/FR-002 of themed-confirm-dialog).
 *
 * Mirrors the existing `app-overlay` / `app-dialog` dialogs so it follows the
 * active theme, unlike WebView2's native `window.confirm`. Focus starts on the
 * safe action (cancel) and returns to the opener when the dialog closes.
 */
export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel,
  cancelLabel,
  destructive = false,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  const t = useT();
  const titleId = useId();
  const descriptionId = useId();
  const cancelRef = useRef<HTMLButtonElement | null>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const dialogRef = useRef<HTMLElement | null>(null);

  useShortcutScope("dialog", {
    onEscape: onCancel,
    isEnabled: () => open,
  });

  useEffect(() => {
    if (!open) return;
    openerRef.current =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    cancelRef.current?.focus();
    return () => {
      const opener = openerRef.current;
      openerRef.current = null;
      opener?.focus?.();
    };
  }, [open]);

  useFocusTrap(dialogRef, open);

  if (!open) return null;

  return (
    <div className="app-overlay fixed inset-0 z-50 flex items-center justify-center p-6">
      <section
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={description ? descriptionId : undefined}
        className="app-dialog w-full max-w-sm rounded-2xl p-6"
      >
        <h2 id={titleId} className="text-lg font-semibold">
          {title}
        </h2>
        {description ? (
          <p
            id={descriptionId}
            className="mt-2 text-sm text-muted-foreground"
          >
            {description}
          </p>
        ) : null}
        <div className="mt-5 flex justify-end gap-2">
          <button
            ref={cancelRef}
            type="button"
            onClick={onCancel}
            className="rounded-md border border-border px-3 py-1.5 text-sm"
          >
            {cancelLabel ?? t("取消")}
          </button>
          <button
            type="button"
            onClick={() => void onConfirm()}
            className={
              destructive
                ? "rounded-md bg-destructive px-3 py-1.5 text-sm text-destructive-foreground"
                : "rounded-md bg-primary px-3 py-1.5 text-sm text-primary-foreground"
            }
          >
            {confirmLabel ?? t("确定")}
          </button>
        </div>
      </section>
    </div>
  );
}

interface PendingConfirm extends ConfirmOptions {
  id: number;
  resolve: (confirmed: boolean) => void;
}

let pendingConfirm: PendingConfirm | null = null;
let nextConfirmId = 1;
const confirmListeners = new Set<() => void>();

function notifyConfirms() {
  for (const listener of confirmListeners) listener();
}

function subscribeConfirms(listener: () => void) {
  confirmListeners.add(listener);
  return () => {
    confirmListeners.delete(listener);
  };
}

function getConfirmSnapshot(): PendingConfirm | null {
  return pendingConfirm;
}

/**
 * Opens the themed {@link ConfirmDialog} and resolves `true` when the user
 * confirms, `false` on cancel / Escape. Replaces synchronous `window.confirm`
 * calls; mount one {@link ConfirmHost} in the app tree.
 */
/** Whether a ConfirmHost is mounted to answer imperative confirmations. */
export function isConfirmHostMounted(): boolean {
  return confirmListeners.size > 0;
}

export function confirmDialog(options: ConfirmOptions): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    const superseded = pendingConfirm;
    pendingConfirm = { ...options, id: nextConfirmId++, resolve };
    if (superseded) superseded.resolve(false);
    notifyConfirms();
  });
}

function settleConfirm(confirmed: boolean) {
  const request = pendingConfirm;
  if (!request) return;
  pendingConfirm = null;
  notifyConfirms();
  request.resolve(confirmed);
}

/**
 * Single mount point for the imperative confirm queue. It renders the dialog
 * only while a request is pending, so the dialog's shortcut scope is pushed
 * last (topmost) even when another dialog opened earlier.
 */
export function ConfirmHost() {
  const request = useSyncExternalStore(
    subscribeConfirms,
    getConfirmSnapshot,
    () => null,
  );
  if (!request) return null;
  return (
    <ConfirmDialog
      key={request.id}
      open
      title={request.title}
      description={request.description}
      confirmLabel={request.confirmLabel}
      cancelLabel={request.cancelLabel}
      destructive={request.destructive}
      onConfirm={() => settleConfirm(true)}
      onCancel={() => settleConfirm(false)}
    />
  );
}
