import { afterEach, describe, expect, it, vi } from "vitest";

const { invokeMock, tauriRef } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  tauriRef: { current: true },
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  isTauri: () => tauriRef.current,
}));

import {
  appsPageDisabled,
  deleteNativeApp,
  exportNativeApp,
  hostAppsAvailable,
  importNativeApp,
  listNativeApps,
  mergeHostAndGooseApps,
} from "./nativeApps";

describe("native app host wrappers", () => {
  afterEach(() => {
    invokeMock.mockReset();
    tauriRef.current = true;
  });

  it("reports Host availability from isTauri and gates the page honestly", () => {
    expect(hostAppsAvailable()).toBe(true);
    tauriRef.current = false;
    expect(hostAppsAvailable()).toBe(false);
    expect(appsPageDisabled("off", true)).toBe(false);
    expect(appsPageDisabled("off", false)).toBe(true);
    expect(appsPageDisabled("unknown", false)).toBe(false);
    expect(appsPageDisabled("on", false)).toBe(false);
  });

  it("lists Host apps, marks them hostManaged and forwards mutation commands", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "native_app_list") {
        return [{ uri: "ui://apps/clock", name: "clock", deletable: true }];
      }
      if (command === "native_app_import") {
        return { name: "notes_1", message: "imported" };
      }
      if (command === "native_app_export") return "<html>app</html>";
      if (command === "native_app_delete") return true;
      return undefined;
    });

    await expect(listNativeApps()).resolves.toEqual([
      { uri: "ui://apps/clock", name: "clock", deletable: true, hostManaged: true },
    ]);
    await expect(importNativeApp("<html>app</html>")).resolves.toEqual({
      name: "notes_1",
      message: "imported",
    });
    await expect(exportNativeApp("clock")).resolves.toBe("<html>app</html>");
    await expect(deleteNativeApp("clock")).resolves.toBe(true);
    expect(invokeMock).toHaveBeenCalledWith("native_app_import", {
      html: "<html>app</html>",
    });
    expect(invokeMock).toHaveBeenCalledWith("native_app_export", { name: "clock" });
    expect(invokeMock).toHaveBeenCalledWith("native_app_delete", { name: "clock" });
  });

  it("preserves null/false results so callers can fall back to goose", async () => {
    invokeMock.mockResolvedValueOnce(null).mockResolvedValueOnce(false);
    await expect(exportNativeApp("clock")).resolves.toBeNull();
    await expect(deleteNativeApp("clock")).resolves.toBe(false);
  });

  it("merges Host entries first and lets them win over same-name RPC apps", () => {
    const merged = mergeHostAndGooseApps(
      [
        { uri: "ui://apps/shared", name: "Shared" },
        { uri: "ui://apps/host", name: "Host Only" },
      ],
      [
        { uri: "ui://apps/shared", name: "shared", deletable: false },
        { uri: "ui://apps/clock", name: "CLOCK" },
      ],
    );
    expect(merged.map((app) => app.name)).toEqual(["Shared", "Host Only", "CLOCK"]);
    expect(merged[0].hostManaged).toBe(true);
    expect(merged[1].hostManaged).toBe(true);
    expect(merged[2].hostManaged).toBeUndefined();
    expect(merged[2].deletable).toBeUndefined();
  });
});
