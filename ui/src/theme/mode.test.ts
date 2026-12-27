import { beforeEach, describe, expect, it, vi } from "vitest";

const { setThemeMock } = vi.hoisted(() => ({
  setThemeMock: vi.fn().mockResolvedValue(undefined),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ setTheme: setThemeMock }),
}));

import {
  applyThemeMode,
  loadThemeMode,
  resolveThemeMode,
  saveThemeMode,
} from "./mode";

describe("theme mode", () => {
  beforeEach(() => {
    localStorage.clear();
    document.documentElement.classList.remove("dark");
    delete (window as unknown as Record<string, unknown>).isTauri;
    setThemeMock.mockClear();
  });

  it("defaults to light and round-trips a mode", () => {
    expect(loadThemeMode()).toBe("light");
    saveThemeMode("dark");
    expect(loadThemeMode()).toBe("dark");
  });

  it("resolves system mode from the media query", () => {
    const matchMedia = vi.fn().mockReturnValue({ matches: true });
    window.matchMedia = matchMedia as unknown as typeof window.matchMedia;

    expect(resolveThemeMode("system")).toBe("dark");
    expect(matchMedia).toHaveBeenCalledWith("(prefers-color-scheme: dark)");
  });

  it("toggles the dark class when no theme is saved", () => {
    applyThemeMode("dark");
    expect(document.documentElement.classList.contains("dark")).toBe(true);

    applyThemeMode("light");
    expect(document.documentElement.classList.contains("dark")).toBe(false);
  });

  it("follows system theme changes in system mode", () => {
    let dark = false;
    const media = {
      get matches() {
        return dark;
      },
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    };
    window.matchMedia = vi
      .fn()
      .mockReturnValue(media) as unknown as typeof window.matchMedia;
    saveThemeMode("system");
    applyThemeMode("system");
    expect(document.documentElement.classList.contains("dark")).toBe(false);

    dark = true;
    const listener = media.addEventListener.mock.calls[0]?.[1] as
      | (() => void)
      | undefined;
    listener?.();

    expect(document.documentElement.classList.contains("dark")).toBe(true);
  });

  it("syncs the native window theme in the desktop runtime", async () => {
    (window as unknown as Record<string, unknown>).isTauri = true;

    applyThemeMode("dark");
    await vi.waitFor(() => expect(setThemeMock).toHaveBeenCalledWith("dark"));
    expect(document.documentElement.classList.contains("dark")).toBe(true);

    applyThemeMode("light");
    await vi.waitFor(() =>
      expect(setThemeMock).toHaveBeenLastCalledWith("light"),
    );
    expect(document.documentElement.classList.contains("dark")).toBe(false);
  });

  it("does not call the native window API in browser mode", async () => {
    applyThemeMode("dark");
    await Promise.resolve();
    await Promise.resolve();

    expect(setThemeMock).not.toHaveBeenCalled();
    expect(document.documentElement.classList.contains("dark")).toBe(true);
  });
});
