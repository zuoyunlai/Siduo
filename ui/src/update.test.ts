import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { isTauriMock, invokeMock } = vi.hoisted(() => ({
  isTauriMock: { value: false },
  invokeMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => isTauriMock.value,
  invoke: invokeMock,
}));

vi.mock("@tauri-apps/api/app", () => ({
  getVersion: async () => "0.1.0",
}));

import {
  compareVersions,
  fetchLatestRelease,
  installNativeUpdate,
  isNewerVersion,
  normalizeVersion,
} from "./update";
import { setLanguage } from "./i18n";

beforeEach(() => {
  isTauriMock.value = false;
  invokeMock.mockReset();
  setLanguage("zh");
});

afterEach(() => {
  setLanguage("zh");
  vi.useRealTimers();
});

describe("version helpers", () => {
  it("normalizes v prefixes", () => {
    expect(normalizeVersion("v0.2.0")).toBe("0.2.0");
    expect(normalizeVersion(" 1.0.0 ")).toBe("1.0.0");
  });

  it("compares numeric version segments", () => {
    expect(compareVersions("0.2.0", "0.1.0")).toBeGreaterThan(0);
    expect(compareVersions("0.1.0", "0.1.0")).toBe(0);
    expect(compareVersions("0.1.9", "0.2.0")).toBeLessThan(0);
    expect(compareVersions("1.0", "1.0.1")).toBeLessThan(0);
  });

  it("detects newer releases and ignores prereleases", () => {
    expect(isNewerVersion("v0.2.0", "0.1.0")).toBe(true);
    expect(isNewerVersion("0.1.0", "0.1.0")).toBe(false);
    expect(isNewerVersion("v0.2.0-beta.1", "0.1.0")).toBe(true);
  });
});

describe("fetchLatestRelease", () => {
  it("passes the selected channel to the native updater", async () => {
    isTauriMock.value = true;
    invokeMock.mockResolvedValue({
      version: "0.2.0-beta.1",
      currentVersion: "0.1.0",
      body: "beta notes",
    });

    const release = await fetchLatestRelease(undefined, "preview");

    expect(invokeMock).toHaveBeenCalledWith("check_update", {
      channel: "preview",
    });
    expect(release).toMatchObject({
      version: "0.2.0-beta.1",
      notes: "beta notes",
      installable: true,
    });
  });

  it("passes the channel when installing an update", async () => {
    isTauriMock.value = true;
    invokeMock.mockResolvedValue(undefined);

    await installNativeUpdate("preview");

    expect(invokeMock).toHaveBeenCalledWith("install_update", {
      channel: "preview",
    });
  });

  it("reads the latest GitHub release", async () => {
    const fetcher = vi.fn(async () => ({
      ok: true,
      status: 200,
      json: async () => ({
        tag_name: "v0.2.0",
        html_url: "https://github.com/zuoyunlai/Siduo/releases/tag/v0.2.0",
        name: "Siduo 0.2.0",
        body: "更新内容",
        published_at: "2026-12-06T00:00:00Z",
      }),
    })) as unknown as typeof fetch;

    const release = await fetchLatestRelease(fetcher);

    expect(fetcher).toHaveBeenCalledWith(
      "https://api.github.com/repos/zuoyunlai/Siduo/releases/latest",
      expect.objectContaining({ headers: expect.any(Object) }),
    );
    expect(release).toEqual({
      version: "0.2.0",
      url: "https://github.com/zuoyunlai/Siduo/releases/tag/v0.2.0",
      name: "Siduo 0.2.0",
      notes: "更新内容",
      publishedAt: "2026-12-06T00:00:00Z",
      installable: false,
    });
  });

  it("reports HTTP and malformed responses", async () => {
    const failing = vi.fn(async () => ({
      ok: false,
      status: 403,
      json: async () => ({}),
    })) as unknown as typeof fetch;
    await expect(fetchLatestRelease(failing)).rejects.toThrow("403");

    const malformed = vi.fn(async () => ({
      ok: true,
      status: 200,
      json: async () => ({}),
    })) as unknown as typeof fetch;
    await expect(fetchLatestRelease(malformed)).rejects.toThrow(
      "无效的版本信息",
    );
  });

  it("reports update failures in the interface language", async () => {
    setLanguage("en");

    const failing = vi.fn(async () => ({
      ok: false,
      status: 503,
      json: async () => ({}),
    })) as unknown as typeof fetch;
    await expect(fetchLatestRelease(failing)).rejects.toThrow(
      "Update check failed (HTTP 503)",
    );

    const malformed = vi.fn(async () => ({
      ok: true,
      status: 200,
      json: async () => ({}),
    })) as unknown as typeof fetch;
    await expect(fetchLatestRelease(malformed)).rejects.toThrow(
      "Invalid release information",
    );

    await expect(installNativeUpdate("preview")).rejects.toThrow(
      "Automatic updates are only available in the desktop app",
    );
  });

  it("rejects when the native update check times out", async () => {
    isTauriMock.value = true;
    let rejectNative: ((reason: Error) => void) | undefined;
    invokeMock.mockImplementation(
      () =>
        new Promise((_, reject) => {
          rejectNative = reject;
        }),
    );

    vi.useFakeTimers();
    const unhandled: unknown[] = [];
    const onUnhandled = (reason: unknown) => {
      unhandled.push(reason);
    };
    // `process` is a Node global; the UI tsconfig does not pull in @types/node,
    // so the event emitter is reached through a narrow typed view instead.
    const emitter = (
      globalThis as unknown as {
        process?: {
          on(event: "unhandledRejection", listener: (reason: unknown) => void): void;
          off(event: "unhandledRejection", listener: (reason: unknown) => void): void;
        };
      }
    ).process;
    emitter?.on("unhandledRejection", onUnhandled);
    try {
      const pending = fetchLatestRelease(undefined, "preview");
      const settled = expect(pending).rejects.toThrow("更新检查超时");
      await vi.advanceTimersByTimeAsync(10_000);
      await settled;

      // The native side answers after the timeout already won the race: the
      // late result has to be ignored instead of becoming an unhandled
      // rejection.
      rejectNative?.(new Error("late failure"));
      await Promise.resolve();
      await Promise.resolve();
      expect(unhandled).toEqual([]);
    } finally {
      emitter?.off("unhandledRejection", onUnhandled);
      vi.useRealTimers();
    }
  });

  it("clears the timeout once the native answer arrives", async () => {
    isTauriMock.value = true;
    invokeMock.mockResolvedValue({
      version: "0.2.0",
      currentVersion: "0.1.0",
      body: "notes",
    });

    vi.useFakeTimers();
    try {
      const release = await fetchLatestRelease(undefined, "preview");

      expect(release.version).toBe("0.2.0");
      // The timeout must not outlive the check: it used to fire ten seconds
      // after the answer was already in.
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });
});
