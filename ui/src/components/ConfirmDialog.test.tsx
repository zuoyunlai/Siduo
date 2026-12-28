import { afterEach, describe, expect, it, vi } from "vitest";
import {
  act,
  cleanup,
  fireEvent,
  render as renderRtl,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { ConfirmDialog, ConfirmHost, confirmDialog } from "./ConfirmDialog";
import { ShortcutProvider } from "../shortcuts/ShortcutProvider";
import { renderWithShortcuts as render } from "../test-utils";

describe("ConfirmDialog", () => {
  afterEach(cleanup);

  it("renders a themed in-app dialog with title, description and actions", () => {
    render(
      <ConfirmDialog
        open
        title="删除工作区"
        description="不会删除磁盘文件"
        confirmLabel="删除"
        destructive
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    );

    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(dialog).toHaveClass("app-dialog");
    expect(dialog.parentElement).toHaveClass("app-overlay");
    expect(dialog).toHaveAccessibleName("删除工作区");
    expect(dialog).toHaveAccessibleDescription("不会删除磁盘文件");
    const confirmButton = screen.getByRole("button", { name: "删除" });
    expect(confirmButton).toHaveClass("bg-destructive");
    expect(screen.getByRole("button", { name: "取消" })).toBeInTheDocument();
  });

  it("uses the primary button style when not destructive", () => {
    render(
      <ConfirmDialog
        open
        title="继续"
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    );

    expect(
      screen.getByRole("button", { name: "确定" }).className,
    ).toContain("bg-primary");
  });

  it("calls onConfirm from the confirm button", () => {
    const onConfirm = vi.fn();
    render(
      <ConfirmDialog
        open
        title="删除工作区"
        confirmLabel="删除"
        onConfirm={onConfirm}
        onCancel={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "删除" }));

    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("calls onCancel from the cancel button", () => {
    const onCancel = vi.fn();
    render(
      <ConfirmDialog
        open
        title="删除工作区"
        onConfirm={vi.fn()}
        onCancel={onCancel}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "取消" }));

    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it("cancels with Escape", () => {
    const onCancel = vi.fn();
    render(
      <ConfirmDialog
        open
        title="删除工作区"
        onConfirm={vi.fn()}
        onCancel={onCancel}
      />,
    );

    expect(
      fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" }),
    ).toBe(false);
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it("focuses cancel on open and restores focus to the opener on close", () => {
    const trigger = document.createElement("button");
    document.body.appendChild(trigger);
    trigger.focus();
    const view = render(
      <ConfirmDialog
        open
        title="删除工作区"
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    );
    expect(screen.getByRole("button", { name: "取消" })).toHaveFocus();
    view.rerender(
      <ConfirmDialog
        open={false}
        title="删除工作区"
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    );
    expect(trigger).toHaveFocus();
    trigger.remove();
  });

  it("traps Tab inside the dialog and wraps in both directions", () => {
    render(
      <ConfirmDialog
        open
        title="删除工作区"
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    );
    const dialog = screen.getByRole("dialog");
    const cancel = screen.getByRole("button", { name: "取消" });
    const confirm = screen.getByRole("button", { name: "确定" });

    expect(cancel).toHaveFocus();
    expect(
      fireEvent.keyDown(cancel, { key: "Tab", shiftKey: true }),
    ).toBe(false);
    expect(confirm).toHaveFocus();
    expect(dialog.contains(document.activeElement)).toBe(true);

    expect(fireEvent.keyDown(confirm, { key: "Tab" })).toBe(false);
    expect(cancel).toHaveFocus();
    expect(dialog.contains(document.activeElement)).toBe(true);
  });

  it("renders nothing when closed", () => {
    render(
      <ConfirmDialog
        open={false}
        title="删除工作区"
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    );

    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });
});

function renderHost() {
  return renderRtl(
    <ShortcutProvider commands={[]}>
      <ConfirmHost />
    </ShortcutProvider>,
  );
}

describe("confirmDialog queue", () => {
  afterEach(cleanup);

  it("resolves true only after the user confirms", async () => {
    renderHost();
    let result: Promise<boolean> | undefined;
    act(() => {
      result = confirmDialog({
        title: "删除？",
        confirmLabel: "删除",
        destructive: true,
      });
    });

    const dialog = await screen.findByRole("dialog", { name: "删除？" });
    expect(
      within(dialog).getByRole("button", { name: "删除" }).className,
    ).toContain("bg-destructive");
    fireEvent.click(within(dialog).getByRole("button", { name: "删除" }));

    await expect(result).resolves.toBe(true);
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
  });

  it("resolves false when cancelled and after Escape", async () => {
    renderHost();
    let cancelled: Promise<boolean> | undefined;
    act(() => {
      cancelled = confirmDialog({ title: "取消测试" });
    });
    let dialog = await screen.findByRole("dialog", { name: "取消测试" });
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    await expect(cancelled).resolves.toBe(false);

    let escaped: Promise<boolean> | undefined;
    act(() => {
      escaped = confirmDialog({ title: "Escape 测试" });
    });
    dialog = await screen.findByRole("dialog", { name: "Escape 测试" });
    fireEvent.keyDown(dialog, { key: "Escape" });
    await expect(escaped).resolves.toBe(false);
  });

  it("cancels a superseded request and shows the newest one", async () => {
    renderHost();
    let first: Promise<boolean> | undefined;
    act(() => {
      first = confirmDialog({ title: "第一问" });
    });
    await screen.findByRole("dialog", { name: "第一问" });

    let second: Promise<boolean> | undefined;
    act(() => {
      second = confirmDialog({ title: "第二问" });
    });
    await expect(first).resolves.toBe(false);
    const dialog = await screen.findByRole("dialog", { name: "第二问" });
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    await expect(second).resolves.toBe(false);
  });
});
