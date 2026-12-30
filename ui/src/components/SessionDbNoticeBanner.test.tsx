import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setLanguage } from "../i18n";

const invokeMock = vi.hoisted(() =>
  vi.fn(async (..._args: unknown[]): Promise<unknown> => null),
);

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: invokeMock,
}));

import { SessionDbNoticeBanner } from "./SessionDbNoticeBanner";

afterEach(() => {
  cleanup();
  invokeMock.mockReset();
  setLanguage("zh");
});

describe("SessionDbNoticeBanner", () => {
  it("shows a quarantine notice with the backup path and can be dismissed", async () => {
    invokeMock.mockResolvedValue({
      kind: "quarantined",
      backup: "C:\\Users\\me\\backup-1",
    });
    render(<SessionDbNoticeBanner />);

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("会话数据库已损坏并被隔离");
    expect(alert.textContent).toContain("C:\\Users\\me\\backup-1");

    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows a repaired notice in English", async () => {
    setLanguage("en");
    invokeMock.mockResolvedValue({
      kind: "repaired",
      backup: "C:\\Users\\me\\backup-2",
    });
    render(<SessionDbNoticeBanner />);

    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain(
        "The session database was repaired",
      ),
    );
  });

  it("renders nothing when no notice was recorded", async () => {
    invokeMock.mockResolvedValue(null);
    render(<SessionDbNoticeBanner />);
    await waitFor(() => expect(invokeMock).toHaveBeenCalled());
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
