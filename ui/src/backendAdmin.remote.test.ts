import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const storedBootstrap = vi.fn();
vi.mock("./bootstrap", () => ({
  storedBootstrap: () => storedBootstrap(),
}));
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => false,
  invoke: vi.fn(),
}));

import {
  backendEnvPresent,
  discoverBackends,
  listBackends,
  saveBackend,
  selectBackend,
  setBackendEnv,
} from "./backendAdmin";
import type { BackendProfile } from "./backendProfiles";

const profile: BackendProfile = {
  id: "ext-a",
  name: "External A",
  transport: {
    kind: "stdio",
    command: "/bin/echo",
    args: ["hi"],
    cwd: "",
    envNames: ["EXT_KEY"],
  },
};

const list = {
  version: 1,
  activeId: "bundled",
  profiles: [
    {
      id: "bundled",
      name: "goose",
      transport: { kind: "bundled" as const },
      builtin: true,
      trusted: true,
    },
  ],
};

describe("backendAdmin browser transport", () => {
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

  it("lists backends through the authenticated server route", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => list,
    });
    vi.stubGlobal("fetch", fetchMock);

    await expect(listBackends()).resolves.toEqual(list);
    expect(fetchMock).toHaveBeenCalledWith(
      "http://192.168.0.5:8792/api/backends",
      expect.objectContaining({
        headers: { Authorization: "Bearer client-token" },
      }),
    );
  });

  it("saves and selects a backend via POST endpoints", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValue({ ok: true, json: async () => list });
    vi.stubGlobal("fetch", fetchMock);

    await saveBackend(profile);
    expect(fetchMock).toHaveBeenNthCalledWith(
      1,
      "http://192.168.0.5:8792/api/backends/save",
      expect.objectContaining({
        method: "POST",
        body: JSON.stringify({ profile }),
      }),
    );

    await selectBackend("ext-a");
    expect(fetchMock).toHaveBeenNthCalledWith(
      2,
      "http://192.168.0.5:8792/api/backends/select",
      expect.objectContaining({
        method: "POST",
        body: JSON.stringify({ id: "ext-a" }),
      }),
    );
  });

  it("writes env values one way and reads back only presence", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ ok: true, json: async () => ({}) })
      .mockResolvedValueOnce({ ok: true, json: async () => true });
    vi.stubGlobal("fetch", fetchMock);

    await setBackendEnv("ext-a", "EXT_KEY", "super-secret-value");
    expect(fetchMock).toHaveBeenNthCalledWith(
      1,
      "http://192.168.0.5:8792/api/backends/env/set",
      expect.objectContaining({
        body: JSON.stringify({
          profileId: "ext-a",
          name: "EXT_KEY",
          value: "super-secret-value",
        }),
      }),
    );
    await expect(backendEnvPresent("ext-a", "EXT_KEY")).resolves.toBe(true);
  });

  it("surfaces server errors and tolerates an empty discovery list", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue({
        ok: false,
        status: 400,
        json: async () => ({ error: "服务器模式当前仅支持内置 goose 与外部 stdio ACP 后端" }),
      }),
    );
    await expect(saveBackend(profile)).rejects.toThrow(
      "服务器模式当前仅支持内置 goose 与外部 stdio ACP 后端",
    );

    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue({ ok: true, json: async () => [] }),
    );
    await expect(discoverBackends()).resolves.toEqual([]);
  });
});
