import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const storedBootstrap = vi.fn();
vi.mock("./bootstrap", () => ({
  storedBootstrap: () => storedBootstrap(),
}));

import { createWorkspace, setActiveWorkspace } from "./workspace";

describe("workspace server transport", () => {
  beforeEach(() => {
    storedBootstrap.mockReturnValue({
      acpUrl: "ws://192.168.0.5:8792/acp",
      token: "client-token",
      cwd: "/work",
    });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    storedBootstrap.mockReset();
  });

  it("creates a workspace through the authenticated server route in a browser", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ path: "/work/new", workspace: "/work/new" }),
    });
    vi.stubGlobal("fetch", fetchMock);

    await expect(createWorkspace("/work/new")).resolves.toBe("/work/new");

    expect(fetchMock).toHaveBeenCalledWith(
      "http://192.168.0.5:8792/api/workspace",
      expect.objectContaining({
        method: "POST",
        headers: {
          Authorization: "Bearer client-token",
          "Content-Type": "application/json",
        },
        body: JSON.stringify({ path: "/work/new" }),
      }),
    );
  });

  it("surfaces the server error when the path is rejected", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue({
        ok: false,
        status: 400,
        json: async () => ({ error: "工作区必须位于 /work 之内" }),
      }),
    );

    await expect(createWorkspace("/etc/other")).rejects.toThrow(
      "工作区必须位于 /work 之内",
    );
  });

  it("switches the active workspace through the server route", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ path: "/work/other", workspace: "/work/other" }),
    });
    vi.stubGlobal("fetch", fetchMock);

    await setActiveWorkspace("/work/other");

    expect(fetchMock).toHaveBeenCalledWith(
      "http://192.168.0.5:8792/api/workspace/active",
      expect.objectContaining({
        method: "POST",
        body: JSON.stringify({ path: "/work/other" }),
      }),
    );
  });

  it("fails clearly when no browser bootstrap is stored", async () => {
    storedBootstrap.mockReturnValue(null);
    await expect(createWorkspace("/work/new")).rejects.toThrow(
      "未找到服务器连接信息，请重新打开访问链接",
    );
  });
});
