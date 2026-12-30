import { describe, expect, it, vi } from "vitest";

import { createAppStore } from "./store";

function connection(overrides: Record<string, unknown>) {
  return {
    initialize: vi.fn(async () => ({ protocolVersion: 1 })),
    onSessionUpdate: vi.fn(),
    onPermissionRequest: vi.fn(),
    onClosed: vi.fn(),
    ...overrides,
  };
}

function storeWith(conn: unknown) {
  return createAppStore(async () => conn as never, {
    acpUrl: "ws://127.0.0.1:1/acp",
    token: "token",
    cwd: "G:\\work",
  });
}

describe("ACP slash commands", () => {
  it("uses protocol-advertised commands when the backend has no goose RPC", async () => {
    const conn = connection({
      sessionAvailableCommands: (sessionId?: string) =>
        sessionId === "s1" ? [{ name: "review", description: "Review the diff" }] : [],
    });
    const store = storeWith(conn);
    store.setState({ currentId: "s1" } as never);

    await expect(store.getState().listSlashCommands()).resolves.toEqual([
      { name: "review", description: "Review the diff" },
    ]);
  });

  it("prefers goose RPC commands when both sources have entries", async () => {
    const conn = connection({
      sessionAvailableCommands: () => [{ name: "review", description: "protocol" }],
      listSlashCommands: vi.fn(async () => [{ name: "review", description: "rpc" }]),
    });
    const store = storeWith(conn);
    store.setState({ currentId: "s1" } as never);

    await expect(store.getState().listSlashCommands()).resolves.toEqual([
      { name: "review", description: "rpc" },
    ]);
  });

  it("falls back to protocol commands when goose RPC is empty or unsupported", async () => {
    const conn = connection({
      sessionAvailableCommands: () => [{ name: "init", description: "Init" }],
      listSlashCommands: vi.fn(async () => []),
    });
    const store = storeWith(conn);
    store.setState({ currentId: "s1" } as never);

    await expect(store.getState().listSlashCommands()).resolves.toEqual([
      { name: "init", description: "Init" },
    ]);
  });

  it("returns empty without either source", async () => {
    const store = storeWith(connection({}));
    store.setState({ currentId: "s1" } as never);

    await expect(store.getState().listSlashCommands()).resolves.toEqual([]);
  });
});
