import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BackendProfile } from "../backendProfiles";
import type { BackendStatus } from "../state/store";

const { listBackendsMock } = vi.hoisted(() => ({
  listBackendsMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: vi.fn(async () => undefined),
}));

vi.mock("../backendAdmin", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../backendAdmin")>();
  return {
    ...actual,
    listBackends: (...args: unknown[]) => listBackendsMock(...args),
  };
});

import { useAppStore } from "../state/store";
import { useBackendList } from "./useBackendList";

const bundled: BackendProfile = {
  id: "bundled",
  name: "goose",
  transport: { kind: "bundled" },
  builtin: true,
  trusted: true,
};

const claude: BackendProfile = {
  id: "claude-code",
  name: "Claude Code",
  transport: {
    kind: "stdio",
    command: "node",
    args: [],
    cwd: "",
    envNames: [],
  },
  trustedHash: "hash",
  trusted: true,
};

function status(overrides: Partial<BackendStatus> = {}): BackendStatus {
  return {
    state: "ready",
    activeId: "bundled",
    kind: "bundled",
    generation: 1,
    incarnation: 1,
    liveness: "live",
    ...overrides,
  };
}

beforeEach(() => {
  listBackendsMock.mockReset();
  useAppStore.setState({ backendStatus: status() });
});

afterEach(() => {
  cleanup();
  useAppStore.setState({ backendStatus: null });
});

describe("useBackendList", () => {
  it("re-reads the list when backend://changed leaves activeId and generation unchanged (FR-022)", async () => {
    let profiles: BackendProfile[] = [bundled];
    listBackendsMock.mockImplementation(async () => ({
      version: 1,
      activeId: "bundled",
      profiles,
    }));

    const { result } = renderHook(() => useBackendList(true));
    await waitFor(() =>
      expect(result.current[0]?.profiles.map((profile) => profile.id)).toEqual([
        "bundled",
      ]),
    );
    expect(listBackendsMock).toHaveBeenCalledTimes(1);

    // Saving a new profile emits backend://changed with the same runtime
    // identity; applyBackendStatus replaces the snapshot object every time.
    profiles = [bundled, claude];
    act(() => {
      useAppStore.getState().applyBackendStatus(status());
    });

    await waitFor(() =>
      expect(result.current[0]?.profiles.map((profile) => profile.id)).toEqual([
        "bundled",
        "claude-code",
      ]),
    );
    expect(listBackendsMock).toHaveBeenCalledTimes(2);
    expect(useAppStore.getState().backendStatus?.generation).toBe(1);
  });

  it("does not read the list while MultiBackend is off", async () => {
    listBackendsMock.mockResolvedValue({
      version: 1,
      activeId: "bundled",
      profiles: [bundled],
    });

    renderHook(() => useBackendList(false));
    await Promise.resolve();

    expect(listBackendsMock).not.toHaveBeenCalled();
  });
});
