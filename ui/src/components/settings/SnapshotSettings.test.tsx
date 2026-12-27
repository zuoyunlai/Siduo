import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";

const { invoke, isTauriMock } = vi.hoisted(() => ({
  invoke: vi.fn(),
  isTauriMock: vi.fn(() => true),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invoke(...args),
  isTauri: isTauriMock,
}));

import { SnapshotSettings } from "./SnapshotSettings";

describe("SnapshotSettings", () => {
  beforeEach(() => {
    isTauriMock.mockReturnValue(true);
    invoke.mockReset();
    invoke.mockImplementation((command: string) => {
      if (command === "snapshot_usage") {
        return Promise.resolve({
          root: "C:\\Users\\me\\.siduo\\snapshots",
          workspaces: 2,
          bytes: 2048,
        });
      }
      if (command === "snapshot_prune") {
        return Promise.resolve({ removed: 1, bytes: 1024 });
      }
      return Promise.resolve(undefined);
    });
  });

  afterEach(() => {
    cleanup();
    isTauriMock.mockReset();
    vi.restoreAllMocks();
  });

  it("shows a desktop-only notice outside the desktop runtime", async () => {
    isTauriMock.mockReturnValue(false);

    render(<SnapshotSettings />);

    expect(
      await screen.findByText("文件快照仅在桌面端可用"),
    ).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("shows usage and prunes old snapshots", async () => {
    render(<SnapshotSettings />);

    expect(await screen.findByText(/2\.0 KB/)).toBeInTheDocument();
    expect(screen.getByText(/2 个工作区/)).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "清理 30 天前的快照" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "清理 30 天前的文件快照？此操作不可撤销。",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("snapshot_prune", {
        olderThanDays: 30,
      }),
    );
    expect(
      await screen.findByText(/已清理 1 个工作区快照/),
    ).toBeInTheDocument();
  });

  it("opens the snapshot folder", async () => {
    render(<SnapshotSettings />);
    await screen.findByText(/2\.0 KB/);

    fireEvent.click(
      screen.getByRole("button", { name: "打开快照目录" }),
    );

    expect(invoke).toHaveBeenCalledWith("reveal_path", {
      path: "C:\\Users\\me\\.siduo\\snapshots",
    });
  });
});
