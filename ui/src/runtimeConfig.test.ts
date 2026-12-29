import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { isFeatureEnabled, setFeatureEnabled } from "./features";
import {
  applyRuntimeConfig,
  fetchRuntimeConfig,
  loadAndApplyRuntimeConfig,
  parseRuntimeConfig,
} from "./runtimeConfig";
import {
  configurePlatformCapabilities,
  getPlatformCapabilities,
  resetPlatformCapabilities,
} from "./platform/policy";

describe("runtime config", () => {
  beforeEach(() => {
    localStorage.clear();
    document.title = "Siduo";
  });

  afterEach(() => {
    setFeatureEnabled("Preview", true);
    resetPlatformCapabilities();
    localStorage.clear();
  });

  it("accepts the server payload and ignores unknown features", () => {
    const config = parseRuntimeConfig({
      version: " 0.1.1 ",
      readOnly: true,
      workspace: "C:\\work",
      branding: { name: " Team Siduo " },
      features: { Preview: false, LspDiagnostics: true, Unknown: false },
    });

    expect(config).toEqual({
      version: "0.1.1",
      readOnly: true,
      workspace: "C:\\work",
      branding: { name: "Team Siduo" },
      features: { Preview: false, LspDiagnostics: true },
    });
  });

  it("defaults optional fields and rejects malformed payloads", () => {
    expect(
      parseRuntimeConfig({ version: "0.1.1", features: { Preview: "off" } }),
    ).toBeNull();
    expect(
      parseRuntimeConfig({ version: "", branding: { name: "Siduo" } }),
    ).toBeNull();
    expect(
      parseRuntimeConfig({ version: "0.1.1", branding: { name: "" } }),
    ).toBeNull();

    expect(
      parseRuntimeConfig({ version: "0.1.1", features: { Preview: false } }),
    ).toEqual({
      version: "0.1.1",
      readOnly: false,
      branding: { name: "Siduo" },
      features: { Preview: false },
    });
  });

  it("applies feature overrides and the branding title", () => {
    applyRuntimeConfig({
      version: "0.1.1",
      readOnly: false,
      branding: { name: "Team Siduo" },
      features: { Preview: false },
    });

    expect(isFeatureEnabled("Preview")).toBe(false);
    expect(document.title).toBe("Team Siduo");
  });

  it("parses host-declared capabilities and server details", () => {
    const config = parseRuntimeConfig({
      version: "0.6.1",
      branding: { name: "Siduo" },
      capabilities: {
        desktop: false,
        settings: true,
        workspaceFiles: false,
        voice: true,
        unknownCapability: true,
      },
      server: {
        backend: "goose-acp",
        provider: "openai",
        model: "deepseek-flash",
        extra: "ignored",
      },
    });

    expect(config?.capabilities).toEqual({
      desktop: false,
      settings: true,
      workspaceFiles: false,
      voice: true,
    });
    expect(config?.server).toEqual({
      backend: "goose-acp",
      provider: "openai",
      model: "deepseek-flash",
    });

    expect(
      parseRuntimeConfig({
        version: "0.6.1",
        capabilities: { settings: "yes" },
      }),
    ).toBeNull();
    expect(
      parseRuntimeConfig({ version: "0.6.1", server: { provider: 3 } }),
    ).toBeNull();
  });

  it("applies declared capabilities to the platform policy", () => {
    configurePlatformCapabilities({
      desktop: true,
      settings: true,
      workspaceFiles: true,
    });
    applyRuntimeConfig({
      version: "0.6.1",
      readOnly: false,
      branding: { name: "Siduo" },
      features: {},
      capabilities: { desktop: false, settings: true, workspaceFiles: false },
    });

    expect(getPlatformCapabilities()).toMatchObject({
      desktop: false,
      settings: true,
      workspaceFiles: false,
    });
  });

  it("fetches config with the client token and falls back on failure", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ version: "0.1.1", features: { Preview: false } }),
    });

    const config = await fetchRuntimeConfig({
      baseUrl: "http://192.168.0.5:51789/acp",
      token: "client-token",
      fetchImpl: fetchMock as unknown as typeof fetch,
    });

    expect(fetchMock).toHaveBeenCalledWith(
      "http://192.168.0.5:51789/config.json",
      expect.objectContaining({
        headers: { Authorization: "Bearer client-token" },
        cache: "no-store",
      }),
    );
    expect(config?.features).toEqual({ Preview: false });

    const failed = await fetchRuntimeConfig({
      baseUrl: "http://192.168.0.5:51789/acp",
      fetchImpl: vi.fn().mockRejectedValue(new Error("offline")) as unknown as typeof fetch,
    });
    expect(failed).toBeNull();
  });

  it("applies a fetched config without blocking on invalid JSON", async () => {
    const applied = await loadAndApplyRuntimeConfig(
      "http://192.168.0.5:51789/acp",
      "client-token",
      vi.fn().mockResolvedValue({
        ok: true,
        json: async () => ({
          version: "0.1.1",
          branding: { name: "Team Siduo" },
          features: { Preview: false },
        }),
      }) as unknown as typeof fetch,
    );

    expect(applied?.branding.name).toBe("Team Siduo");
    expect(isFeatureEnabled("Preview")).toBe(false);

    const invalid = await loadAndApplyRuntimeConfig(
      "http://192.168.0.5:51789/acp",
      "client-token",
      vi.fn().mockResolvedValue({
        ok: true,
        json: async () => {
          throw new Error("bad json");
        },
      }) as unknown as typeof fetch,
    );
    expect(invalid).toBeNull();
  });
});
