import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const storedBootstrap = vi.fn();
vi.mock("./bootstrap", () => ({
  storedBootstrap: () => storedBootstrap(),
}));
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => false,
  invoke: vi.fn(),
}));

import { gitDiff, gitLog, gitStatus } from "./gitAdmin";

describe("gitAdmin browser transport", () => {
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

  it("reads status, log and diff through the authenticated git routes", async () => {
    const status = { branch: "main", files: [], truncated: false };
    const commits = [
      {
        hash: "abc",
        shortHash: "abc",
        subject: "init",
        author: "Tester",
        date: "1 minute ago",
      },
    ];
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ ok: true, json: async () => status })
      .mockResolvedValueOnce({ ok: true, json: async () => commits })
      .mockResolvedValueOnce({ ok: true, json: async () => "+world" });
    vi.stubGlobal("fetch", fetchMock);

    await expect(gitStatus("/work")).resolves.toEqual(status);
    await expect(gitLog("/work", 10)).resolves.toEqual(commits);
    await expect(gitDiff("/work", "a.txt", true)).resolves.toBe("+world");

    expect(fetchMock).toHaveBeenNthCalledWith(
      1,
      "http://192.168.0.5:8792/api/git/status",
      expect.objectContaining({
        method: "POST",
        headers: expect.objectContaining({
          Authorization: "Bearer client-token",
        }),
        body: "{}",
      }),
    );
    expect(fetchMock).toHaveBeenNthCalledWith(
      2,
      "http://192.168.0.5:8792/api/git/log",
      expect.objectContaining({ body: JSON.stringify({ limit: 10 }) }),
    );
    expect(fetchMock).toHaveBeenNthCalledWith(
      3,
      "http://192.168.0.5:8792/api/git/diff",
      expect.objectContaining({
        body: JSON.stringify({ path: "a.txt", staged: true }),
      }),
    );
  });

  it("surfaces server errors", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue({
        ok: false,
        status: 400,
        json: async () => ({ error: "无效的文件路径" }),
      }),
    );
    await expect(gitDiff("/work", "../x", false)).rejects.toThrow(
      "无效的文件路径",
    );
  });
});
