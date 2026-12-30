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
import {
  hostAppsMigrated,
  markHostAppsMigrated,
  resetHostAppsMigration,
} from "../nativeApps";
import { createAppStore } from "./store";

function fakeConnection(apps: GooseApp[]) {
  return {
    listApps: vi.fn(async () => apps),
    importApp: vi.fn(async () => ({ name: "rpc-import", message: "ok" })),
    exportApp: vi.fn(async () => "<html>rpc</html>"),
    deleteApp: vi.fn(async () => undefined),
    initialize: vi.fn(async () => ({ protocolVersion: 1 })),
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
  text: "<!doctype html>\n<html>\n<head><title>Shared</title></head>\n<body>shared</body>\n</html>",
};
const rpcClock: GooseApp = {
  uri: "ui://apps/clock",
  name: "Clock",
  description: "clock",
  deletable: false,
  text: "<!doctype html>\n<html>\n<head><title>Clock</title></head>\n<body>clock</body>\n</html>",
};

interface HostAppsState {
  apps: GooseApp[];
  failImport: boolean;
  imported: string[];
  deleted: string[];
}

/** Simulates the real Host app commands (import parses the JSON-LD name). */
function installHost(apps: GooseApp[]): HostAppsState {
  const state: HostAppsState = { apps: [...apps], failImport: false, imported: [], deleted: [] };
  invokeMock.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (command === "native_app_list") return [...state.apps];
    if (command === "native_app_import") {
      const html = String(args?.html ?? "");
      state.imported.push(html);
      if (state.failImport) throw new Error("library unavailable");
      const metadata = html.match(
        /<script type="application\/ld\+json">\s*([\s\S]*?)\s*<\/script>/,
      );
      if (!metadata) throw new Error("HTML 中没有 GooseApp JSON-LD 元数据");
      const parsed = JSON.parse(metadata[1]) as { name: string; description?: string };
      const existing = new Set(state.apps.map((app) => app.name.toLowerCase()));
      let name = parsed.name;
      let counter = 1;
      while (existing.has(name.toLowerCase())) {
        name = `${parsed.name}_${counter}`;
        counter += 1;
      }
      state.apps.push({
        uri: `ui://apps/${name}`,
        name,
        description: parsed.description,
        deletable: true,
      });
      return { name, message: `imported ${name}` };
    }
    if (command === "native_app_export") {
      const app = state.apps.find((entry) => entry.name === args?.name);
      return app ? `<html>${app.name}</html>` : null;
    }
    if (command === "native_app_delete") {
      const index = state.apps.findIndex((entry) => entry.name === args?.name);
      if (index < 0) return false;
      state.deleted.push(state.apps[index].name);
      state.apps.splice(index, 1);
      return true;
    }
    return undefined;
  });
  return state;
}

describe("app actions with the Host app library", () => {
  beforeEach(() => {
    localStorage.clear();
    resetHostAppsMigration();
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  afterEach(() => {
    localStorage.clear();
    resetHostAppsMigration();
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  it("lists only Host apps once migrated and never resurrects deleted goose entries", async () => {
    markHostAppsMigrated();
    const state = installHost([hostShared, hostOnly]);
    const connection = fakeConnection([rpcShared, rpcClock]);
    const store = storeWith(connection);

    const apps = await store.getState().listApps();
    expect(apps.map((app) => app.name)).toEqual(["Shared", "Host Only"]);
    expect(apps.every((app) => app.hostManaged === true)).toBe(true);
    expect(apps[0].description).toBe("host copy");
    // The canonical Host list never consults goose RPC after migration.
    expect(connection.listApps).not.toHaveBeenCalled();

    await expect(store.getState().exportApp("Host Only")).resolves.toBe(
      "<html>Host Only</html>",
    );
    await expect(store.getState().exportApp("Clock")).rejects.toThrow("不存在");
    expect(connection.exportApp).not.toHaveBeenCalled();

    await store.getState().deleteApp("Host Only");
    expect(invokeMock).toHaveBeenCalledWith("native_app_delete", { name: "Host Only" });
    expect(connection.deleteApp).not.toHaveBeenCalled();
    expect(state.deleted).toEqual(["Host Only"]);

    await expect(store.getState().deleteApp("Clock")).rejects.toThrow("不存在");
    expect(connection.deleteApp).not.toHaveBeenCalled();

    const remaining = await store.getState().listApps();
    expect(remaining.map((app) => app.name)).toEqual(["Shared"]);
    expect(connection.listApps).not.toHaveBeenCalled();
  });

  it("routes import to Host only", async () => {
    markHostAppsMigrated();
    const state = installHost([]);
    const connection = fakeConnection([rpcClock]);
    const store = storeWith(connection);
    const html =
      '<!doctype html><html><head><script type="application/ld+json">{"name":"Notes"}</script></head><body>notes</body></html>';

    await expect(store.getState().importApp(html)).resolves.toBe("Notes");
    expect(connection.importApp).not.toHaveBeenCalled();
    expect(state.imported).toEqual([html]);
  });

  it("migrates goose-only apps on first list and preserves Host copies on conflicts", async () => {
    const state = installHost([hostShared, hostOnly]);
    const connection = fakeConnection([rpcShared, rpcClock]);
    const store = storeWith(connection);

    const apps = await store.getState().listApps();

    expect(apps.map((app) => app.name)).toEqual(["Shared", "Host Only", "Clock"]);
    expect(apps.every((app) => app.hostManaged === true)).toBe(true);
    expect(apps[0].description).toBe("host copy");
    expect(apps[2].description).toBe("clock");
    // Only Clock (goose-only) was imported; case-insensitive Shared conflict kept Host.
    expect(state.imported).toHaveLength(1);
    expect(state.imported[0]).toContain("application/ld+json");
    expect(state.imported[0]).toContain('"name": "Clock"');
    expect(state.imported[0]).toContain("<body>clock</body>");
    expect(hostAppsMigrated()).toBe(true);

    connection.listApps.mockClear();
    const again = await store.getState().listApps();
    expect(again.map((app) => app.name)).toEqual(["Shared", "Host Only", "Clock"]);
    expect(again.every((app) => app.hostManaged === true)).toBe(true);
    expect(connection.listApps).not.toHaveBeenCalled();
  });

  it("does not mark migration when importing a goose app fails and retries on the next call", async () => {
    const state = installHost([]);
    const connection = fakeConnection([rpcClock]);
    const store = storeWith(connection);
    state.failImport = true;

    const first = await store.getState().listApps();
    // Failed migration keeps the goose app visible through the legacy merge.
    expect(first.map((app) => app.name)).toEqual(["Clock"]);
    expect(first[0].hostManaged).toBeUndefined();
    expect(hostAppsMigrated()).toBe(false);

    state.failImport = false;
    connection.listApps.mockClear();
    const second = await store.getState().listApps();
    expect(second.map((app) => app.name)).toEqual(["Clock"]);
    expect(second[0].hostManaged).toBe(true);
    expect(hostAppsMigrated()).toBe(true);
    expect(connection.listApps).toHaveBeenCalledTimes(1);

    connection.listApps.mockClear();
    await store.getState().listApps();
    expect(connection.listApps).not.toHaveBeenCalled();
  });

  it("keeps the Host app list usable and retries when the goose list cannot be read", async () => {
    installHost([hostShared]);
    const connection = fakeConnection([rpcClock]);
    connection.listApps.mockRejectedValue(new Error("backend offline"));
    const store = storeWith(connection);

    const first = await store.getState().listApps();
    expect(first.map((app) => app.name)).toEqual(["Shared"]);
    expect(first[0].hostManaged).toBe(true);
    expect(hostAppsMigrated()).toBe(false);

    connection.listApps.mockResolvedValue([rpcClock]);
    const second = await store.getState().listApps();
    expect(second.map((app) => app.name)).toEqual(["Shared", "Clock"]);
    expect(second.every((app) => app.hostManaged === true)).toBe(true);
    expect(hostAppsMigrated()).toBe(true);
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
    expect(invokeMock).not.toHaveBeenCalled();
    expect(hostAppsMigrated()).toBe(false);
  });
});
