import { describe, expect, it, vi } from "vitest";
import { act, renderHook } from "@testing-library/react";

const confirmDialog = vi.fn();
vi.mock("../components/ConfirmDialog", () => ({
  confirmDialog: (...args: unknown[]) => confirmDialog(...args),
}));

import { useConfirmDelete } from "./useConfirmDelete";

describe("useConfirmDelete", () => {
  it("runs the action when the user confirms", async () => {
    confirmDialog.mockResolvedValue(true);
    const { result } = renderHook(() => useConfirmDelete());
    const action = vi.fn(async () => {});

    let outcome: boolean | undefined;
    await act(async () => {
      outcome = await result.current.confirmDelete(
        { title: "删除 X？", confirmLabel: "删除" },
        action,
      );
    });

    expect(outcome).toBe(true);
    expect(action).toHaveBeenCalledTimes(1);
  });

  it("does not run the action when the user cancels", async () => {
    confirmDialog.mockResolvedValue(false);
    const { result } = renderHook(() => useConfirmDelete());
    const action = vi.fn(async () => {});

    let outcome: boolean | undefined;
    await act(async () => {
      outcome = await result.current.confirmDelete(
        { title: "删除 X？", confirmLabel: "删除" },
        action,
      );
    });

    expect(outcome).toBe(false);
    expect(action).not.toHaveBeenCalled();
  });

  it("marks the confirmation destructive unless the caller says otherwise", async () => {
    confirmDialog.mockResolvedValue(true);
    const { result } = renderHook(() => useConfirmDelete());

    await act(async () => {
      await result.current.confirmDelete({ title: "删除 X？" }, async () => {});
    });

    expect(confirmDialog).toHaveBeenCalledWith(
      expect.objectContaining({ destructive: true }),
    );
  });

  it("lets the caller opt out of the destructive styling", async () => {
    confirmDialog.mockResolvedValue(true);
    const { result } = renderHook(() => useConfirmDelete());

    await act(async () => {
      await result.current.confirmDelete(
        { title: "放弃更改？", destructive: false },
        async () => {},
      );
    });

    expect(confirmDialog).toHaveBeenCalledWith(
      expect.objectContaining({ destructive: false }),
    );
  });

  it("passes the caller's title and label through", async () => {
    confirmDialog.mockResolvedValue(true);
    const { result } = renderHook(() => useConfirmDelete());

    await act(async () => {
      await result.current.confirmDelete(
        { title: "删除模型供应商？", confirmLabel: "删除" },
        async () => {},
      );
    });

    expect(confirmDialog).toHaveBeenCalledWith(
      expect.objectContaining({
        title: "删除模型供应商？",
        confirmLabel: "删除",
      }),
    );
  });

  it("lets a failing action reject so the caller can report it", async () => {
    confirmDialog.mockResolvedValue(true);
    const { result } = renderHook(() => useConfirmDelete());

    await act(async () => {
      await expect(
        result.current.confirmDelete({ title: "删除 X？" }, async () => {
          throw new Error("delete failed");
        }),
      ).rejects.toThrow("delete failed");
    });
  });

  it("runs a synchronous action", async () => {
    confirmDialog.mockResolvedValue(true);
    const { result } = renderHook(() => useConfirmDelete());
    const action = vi.fn();

    await act(async () => {
      await result.current.confirmDelete({ title: "删除 X？" }, action);
    });

    expect(action).toHaveBeenCalledTimes(1);
  });
});
