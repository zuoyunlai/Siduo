import { afterEach, describe, expect, it, vi } from "vitest";

const { listenMock, isTauriMock } = vi.hoisted(() => ({
  listenMock: vi.fn(),
  isTauriMock: vi.fn(() => true),
}));

vi.mock("@tauri-apps/api/core", () => ({ isTauri: isTauriMock }));
vi.mock("@tauri-apps/api/event", () => ({ listen: listenMock }));

import {
  GOVERNANCE_BLOCKED_EVENT,
  listenForGovernanceBlocked,
} from "./governanceEvents";

afterEach(() => {
  listenMock.mockReset();
  isTauriMock.mockReturnValue(true);
});

describe("listenForGovernanceBlocked", () => {
  it("forwards the hook refusal payload from the host", async () => {
    const handler = vi.fn();
    const unlisten = vi.fn();
    const payload = {
      sessionId: "s1",
      backendId: "bundled",
      ruleId: "builtin.rm-recursive",
      reasonKey: "governance.reason.rm-recursive",
      matched: "rm -rf",
      intentHash: "abc",
    };
    listenMock.mockImplementation(
      async (_event: string, callback: (event: { payload: unknown }) => void) => {
        callback({ payload });
        return unlisten;
      },
    );

    const dispose = await listenForGovernanceBlocked(handler);

    expect(listenMock).toHaveBeenCalledWith(
      GOVERNANCE_BLOCKED_EVENT,
      expect.any(Function),
    );
    expect(handler).toHaveBeenCalledWith(payload);

    dispose();
    expect(unlisten).toHaveBeenCalled();
  });

  it("does nothing in the browser", async () => {
    isTauriMock.mockReturnValue(false);
    const dispose = await listenForGovernanceBlocked(vi.fn());
    expect(listenMock).not.toHaveBeenCalled();
    dispose();
  });
});
