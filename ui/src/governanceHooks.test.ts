import { beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock, isTauriMock } = vi.hoisted(() => ({
  invokeMock: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
  isTauriMock: vi.fn<() => boolean>(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: isTauriMock,
}));

import {
  beginGovernanceTurn,
  endGovernanceTurn,
  governanceTransport,
} from "./governanceHooks";

describe("governance hooks", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockResolvedValue(undefined);
    isTauriMock.mockReset();
    isTauriMock.mockReturnValue(true);
  });

  it("labels each backend transport for the audit stream", () => {
    expect(governanceTransport("bundled")).toBe("sidecar");
    expect(governanceTransport("websocket")).toBe("remote");
    expect(governanceTransport("ssh")).toBe("remote");
    expect(governanceTransport("stdio")).toBe("stdio");
    expect(governanceTransport(null)).toBe("stdio");
  });

  it("rotates the hook ticket at the turn boundary", async () => {
    await beginGovernanceTurn("w", "s", "bundled", "bundled");
    expect(invokeMock).toHaveBeenCalledWith("governance_turn_hooks", {
      workspace: "w",
      backendId: "bundled",
      sessionId: "s",
      transport: "sidecar",
      phase: "begin",
    });
  });

  it("retires the ticket when the turn ends", async () => {
    await endGovernanceTurn("w", "s", "bundled");
    expect(invokeMock).toHaveBeenCalledWith("governance_turn_hooks", {
      workspace: "w",
      backendId: "bundled",
      sessionId: "s",
      phase: "end",
    });
  });

  it("keeps the raw session id so the backend payload still matches", async () => {
    await beginGovernanceTurn("w", "s", "alpha", "stdio");
    expect(invokeMock).toHaveBeenCalledWith(
      "governance_turn_hooks",
      expect.objectContaining({ sessionId: "s" }),
    );
  });

  it("never breaks a turn outside the desktop app or on failure", async () => {
    isTauriMock.mockReturnValue(false);
    await beginGovernanceTurn("w", "s", "bundled", "bundled");
    await endGovernanceTurn("w", "s", "bundled");
    expect(invokeMock).not.toHaveBeenCalled();

    isTauriMock.mockReturnValue(true);
    invokeMock.mockRejectedValueOnce(new Error("boom"));
    await beginGovernanceTurn("w", "s", "bundled", "bundled");
    invokeMock.mockRejectedValueOnce(new Error("boom"));
    await endGovernanceTurn("w", "s", "bundled");
  });
});
