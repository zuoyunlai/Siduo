import { readFileSync } from "node:fs";
import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { describe, expect, it, vi } from "vitest";
import {
  fetchThemeFromUrl,
  isThemeUrl,
  resolveThemeJsonUrl,
  themeFetcher,
} from "./link";
import { ThemeValidationError } from "./validate";

const invokeMock = vi.fn();
const isTauriMock = vi.fn(() => false);

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  isTauri: () => isTauriMock(),
}));

/** Walks up from the test's working directory to the repository root. */
function repoRoot(): string {
  let current = process.cwd();
  for (let depth = 0; depth < 6; depth += 1) {
    if (
      existsSync(
        join(current, "apps", "desktop", "src-tauri", "src", "theme_fetch.rs"),
      )
    ) {
      return current;
    }
    const parent = dirname(current);
    if (parent === current) break;
    current = parent;
  }
  throw new Error("repository root not found from " + process.cwd());
}

const RUST_COMMAND_SOURCE = resolve(
  repoRoot(),
  "apps",
  "desktop",
  "src-tauri",
  "src",
  "theme_fetch.rs",
);

const registryItem = {
  name: "Ocean",
  cssVars: {
    light: { background: "oklch(1 0 0)" },
    dark: { background: "oklch(0.145 0 0)" },
  },
};

describe("isThemeUrl", () => {
  it("recognises http and https links", () => {
    expect(isThemeUrl(" http://localhost:3001/editor/theme/ocean ")).toBe(true);
    expect(isThemeUrl("https://ztheme.example/r/themes/ocean")).toBe(true);
  });

  it("leaves JSON text alone", () => {
    expect(isThemeUrl('{"cssVars":{}}')).toBe(false);
  });
});

describe("resolveThemeJsonUrl", () => {
  it("maps an editor link to the registry endpoint", () => {
    expect(
      resolveThemeJsonUrl("http://localhost:3001/editor/theme/modern-minimal"),
    ).toBe("http://localhost:3001/r/themes/modern-minimal");
  });

  it("maps an editor preset link to the registry endpoint", () => {
    expect(
      resolveThemeJsonUrl(
        "http://localhost:3001/editor/theme?preset=modern-minimal",
      ),
    ).toBe("http://localhost:3001/r/themes/modern-minimal");
  });

  it("maps a public theme page to the registry endpoint", () => {
    expect(resolveThemeJsonUrl("http://localhost:3001/themes/ocean")).toBe(
      "http://localhost:3001/r/themes/ocean",
    );
  });

  it("keeps a direct registry link", () => {
    expect(
      resolveThemeJsonUrl("http://localhost:3001/r/themes/ocean"),
    ).toBe("http://localhost:3001/r/themes/ocean");
  });

  it("rejects links that do not identify a theme", () => {
    expect(() =>
      resolveThemeJsonUrl("http://localhost:3001/editor/theme"),
    ).toThrow(ThemeValidationError);
    expect(() =>
      resolveThemeJsonUrl("http://localhost:3001/r/themes/index.json"),
    ).toThrow(ThemeValidationError);
  });
});

describe("fetchThemeFromUrl", () => {
  it("fetches and normalizes a theme", async () => {
    const fetcher = vi.fn().mockResolvedValue({
      ok: true,
      text: async () => JSON.stringify(registryItem),
    });

    const result = await fetchThemeFromUrl(
      "http://localhost:3001/editor/theme/ocean",
      fetcher as unknown as typeof fetch,
    );

    expect(fetcher).toHaveBeenCalledWith(
      "http://localhost:3001/r/themes/ocean",
      { headers: { Accept: "application/json" } },
    );
    expect(result.theme.cssVars.light?.["--background"]).toBe("oklch(1 0 0)");
  });

  it("reports a failed request", async () => {
    const fetcher = vi.fn().mockResolvedValue({
      ok: false,
      text: async () => "not found",
    });

    await expect(
      fetchThemeFromUrl(
        "http://localhost:3001/r/themes/missing",
        fetcher as unknown as typeof fetch,
      ),
    ).rejects.toThrow(ThemeValidationError);
  });

  it("reports a response that is not JSON", async () => {
    const fetcher = vi.fn().mockResolvedValue({
      ok: true,
      text: async () => "<html>not json</html>",
    });

    await expect(
      fetchThemeFromUrl(
        "http://localhost:3001/r/themes/ocean",
        fetcher as unknown as typeof fetch,
      ),
    ).rejects.toThrow(ThemeValidationError);
  });

  it("keeps the underlying failure reason instead of one generic sentence", async () => {
    const fetcher = vi.fn().mockRejectedValue(new Error("主题链接返回 404"));

    await expect(
      fetchThemeFromUrl(
        "http://localhost:3001/r/themes/missing",
        fetcher as unknown as typeof fetch,
      ),
    ).rejects.toThrow(/主题链接返回 404/);
  });

  it("sends exactly the argument names the desktop command declares", async () => {
    const source = readFileSync(RUST_COMMAND_SOURCE, "utf8");
    const signature = /pub async fn fetch_theme_url\(([^)]*)\)/.exec(source);
    expect(signature).not.toBeNull();
    const rustParams = (signature?.[1] ?? "")
      .split(",")
      .map((part) => part.trim().split(":")[0].trim())
      .filter((name) => name.length > 0 && name !== "state");
    expect(rustParams.length).toBeGreaterThan(0);

    isTauriMock.mockReturnValue(true);
    invokeMock.mockResolvedValue(JSON.stringify(registryItem));
    try {
      const response = await themeFetcher()(
        "https://www.ztheme.com.cn/r/themes/kodama-grove",
      );
      expect(response.ok).toBe(true);
      const [command, payload] = invokeMock.mock.calls[0] as [
        string,
        Record<string, unknown>,
      ];
      expect(command).toBe("fetch_theme_url");
      // Tauri only converts snake_case ↔ camelCase; a different parameter name
      // fails at argument binding, which is exactly the bug this guards.
      expect(Object.keys(payload).sort()).toEqual([...rustParams].sort());
      expect(payload.url).toBe(
        "https://www.ztheme.com.cn/r/themes/kodama-grove",
      );
    } finally {
      isTauriMock.mockReturnValue(false);
      invokeMock.mockReset();
    }
  });
});
