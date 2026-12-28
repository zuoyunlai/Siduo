import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock, tauriRef } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  tauriRef: { current: true },
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => tauriRef.current,
}));

import type { GooseApp } from "../apps";
import { createAppStore } from "./store";

function fakeConnection(apps: GooseApp[]) {
  return {
    listApps: vi.fn(async () => apps),
    importApp: vi.fn(async () => ({ name: "rpc-import", message: "ok" })),
    exportApp: vi.fn(async () => "<html>rpc</html>"),
    deleteApp: vi.fn(async () => undefined),
    onSessionUpdate: vi.fn(),
    onPermissionRequest: vi.fn(),
    onClosed: vi.fn(),
  };
}

function storeWith(connection: ReturnType<typeof fakeConnection>) {
  return createAppStore(async () => connection as never, {
    acpUrl: "ws://127.0.0.1:1/acp",
    token: "token",
    cwd: "G:\\work",
  });
}

const hostShared: GooseApp = {
  uri: "ui://apps/shared",
  name: "Shared",
  description: "host copy",
  deletable: true,
};
const hostOnly: GooseApp = {
  uri: "ui://apps/host-only",
  name: "Host Only",
  description: "host only",
  deletable: true,
};
const rpcShared: GooseApp = {
  uri: "ui://apps/shared",
  name: "shared",
  description: "rpc copy",
  deletable: false,
};
const rpcClock: GooseApp = {
  uri: "ui://apps/clock",
  name: "Clock",
  description: "clock",
  deletable: false,
};

describe("app actions with the Host app library", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  afterEach(() => {
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  it("merges Host apps with goose RPC apps and keeps Host entries authoritative", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "native_app_list") return [hostShared, hostOnly];
      return undefined;
    });
    const connection = fakeConnection([rpcShared, rpcClock]);
    const store = storeWith(connection);

    const apps = await store.getState().listApps();

    expect(apps.map((app) => app.name)).toEqual(["Shared", "Host Only", "Clock"]);
    expect(apps[0]).toMatchObject({ hostManaged: true, description: "host copy" });
    expect(apps[1].hostManaged).toBe(true);
    expect(apps[2]).toMatchObject({ name: "Clock", deletable: false });
    expect(apps[2].hostManaged).toBeUndefined();
  });

  it("routes import to Host and falls back to RPC only when Host misses the name", async () => {
    invokeMock.mockImplementation(async (command: string, args?: { name?: string }) => {
      if (command === "native_app_import") {
        return { name: "Imported", message: "ok" };
      }
      if (command === "native_app_export") {
        return args?.name === "Host Only" ? "<html>host</html>" : null;
      }
      if (command === "native_app_delete") return args?.name === "Host Only";
      return undefined;
    });
    const connection = fakeConnection([rpcClock]);
    const store = storeWith(connection);

    await expect(store.getState().importApp("<html>x</html>")).resolves.toBe("Imported");
    expect(connection.importApp).not.toHaveBeenCalled();

    await expect(store.getState().exportApp("Host Only")).resolves.toBe("<html>host</html>");
    expect(connection.exportApp).not.toHaveBeenCalled();

    await expect(store.getState().exportApp("Clock")).resolves.toBe("<html>rpc</html>");
    expect(connection.exportApp).toHaveBeenCalledWith("Clock");

    await store.getState().deleteApp("Host Only");
    expect(connection.deleteApp).not.toHaveBeenCalled();

    await store.getState().deleteApp("Clock");
    expect(connection.deleteApp).toHaveBeenCalledWith("Clock");
  });

  it("keeps the goose RPC path outside Tauri", async () => {
    tauriRef.current = false;
    const connection = fakeConnection([rpcClock]);
    const store = storeWith(connection);

    await expect(store.getState().listApps()).resolves.toEqual([rpcClock]);
    await expect(store.getState().importApp("<html>x</html>")).resolves.toBe("rpc-import");
    await expect(store.getState().exportApp("Clock")).resolves.toBe("<html>rpc</html>");
    await store.getState().deleteApp("Clock");

    expect(connection.listApps).toHaveBeenCalledTimes(1);
    expect(connection.importApp).toHaveBeenCalledTimes(1);
    expect(connection.exportApp).toHaveBeenCalledTimes(1);
    expect(connection.deleteApp).toHaveBeenCalledTimes(1);
    expect(invokeMock).not.toHaveBeenCalledWith("native_app_list", expect.anything());
  });
});
