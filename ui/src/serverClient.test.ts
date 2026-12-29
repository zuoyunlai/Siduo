import { afterEach, describe, expect, it, vi } from "vitest";

const storedBootstrap = vi.fn();
vi.mock("./bootstrap", () => ({
  storedBootstrap: () => storedBootstrap(),
}));

import { serverRequest } from "./serverClient";

describe("serverRequest errors", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    storedBootstrap.mockReset();
  });

  it("turns a 401 into an actionable expired-token message", async () => {
    storedBootstrap.mockReturnValue({
      acpUrl: "ws://192.168.0.5:8792/acp",
      token: "stale-client-token",
      cwd: "/work",
    });
    const fetchMock = vi.fn(
      async () =>
        new Response(JSON.stringify({ error: "unauthorized" }), {
          status: 401,
          headers: { "Content-Type": "application/json" },
        }),
    );
    vi.stubGlobal("fetch", fetchMock);

    await expect(serverRequest("/api/backends")).rejects.toThrow(
      "访问令牌已失效，请重新打开服务器启动时打印的访问链接",
    );
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("keeps the server error message for other failures", async () => {
    storedBootstrap.mockReturnValue({
      acpUrl: "ws://192.168.0.5:8792/acp",
      token: "client-token",
      cwd: "/work",
    });
    vi.stubGlobal(
      "fetch",
      vi.fn(
        async () =>
          new Response(JSON.stringify({ error: "未知 Git 接口" }), {
            status: 400,
            headers: { "Content-Type": "application/json" },
          }),
      ),
    );

    await expect(
      serverRequest("/api/git/nope", { body: {} }),
    ).rejects.toThrow("未知 Git 接口");
  });
});
