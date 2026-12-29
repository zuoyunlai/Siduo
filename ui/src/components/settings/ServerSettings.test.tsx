import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const storedBootstrap = vi.fn();
vi.mock("../../bootstrap", () => ({
  storedBootstrap: () => storedBootstrap(),
}));

import { ServerSettings } from "./ServerSettings";

function serverConfig(readOnly: boolean) {
  return {
    version: "0.6.1",
    readOnly,
    branding: { name: "司舵" },
    features: {},
    workspace: "/home/user/work",
    capabilities: {
      desktop: false,
      settings: true,
      workspaceFiles: false,
      voice: true,
    },
    server: {
      backend: "goose-acp",
      provider: "openai",
      model: "deepseek-flash",
    },
  };
}

describe("ServerSettings", () => {
  beforeEach(() => {
    storedBootstrap.mockReturnValue({
      acpUrl: "ws://192.168.0.5:8792/acp",
      token: "client-token",
      cwd: "/home/user/work",
    });
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    storedBootstrap.mockReset();
  });

  it("loads server info and saves the read-only switch", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ ok: true, json: async () => serverConfig(false) })
      .mockResolvedValueOnce({ ok: true, json: async () => serverConfig(true) });
    vi.stubGlobal("fetch", fetchMock);

    render(<ServerSettings />);

    expect(await screen.findByText("goose-acp")).toBeInTheDocument();
    expect(screen.getByText("deepseek-flash")).toBeInTheDocument();
    expect(screen.getByText("openai")).toBeInTheDocument();
    expect(screen.getByText("/home/user/work")).toBeInTheDocument();
    expect(screen.getByText("服务端能力")).toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledWith(
      "http://192.168.0.5:8792/config.json",
      expect.objectContaining({
        headers: { Authorization: "Bearer client-token" },
        cache: "no-store",
      }),
    );

    const checkbox = screen.getByRole("checkbox");
    expect(checkbox).not.toBeChecked();
    fireEvent.click(checkbox);

    expect(
      await screen.findByText("已保存；刷新页面后生效"),
    ).toBeInTheDocument();
    expect(fetchMock).toHaveBeenLastCalledWith(
      "http://192.168.0.5:8792/api/settings",
      expect.objectContaining({
        method: "POST",
        headers: {
          Authorization: "Bearer client-token",
          "Content-Type": "application/json",
        },
        body: JSON.stringify({ readOnly: true }),
      }),
    );
    expect(screen.getByRole("checkbox")).toBeChecked();
  });

  it("surfaces a rejected save without flipping the switch", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ ok: true, json: async () => serverConfig(false) })
      .mockResolvedValueOnce({
        ok: false,
        status: 401,
        json: async () => ({ error: "unauthorized" }),
      });
    vi.stubGlobal("fetch", fetchMock);

    render(<ServerSettings />);
    await screen.findByText("goose-acp");
    fireEvent.click(screen.getByRole("checkbox"));

    expect(
      await screen.findByText("保存服务器设置失败：unauthorized"),
    ).toBeInTheDocument();
    expect(screen.getByRole("checkbox")).not.toBeChecked();
  });

  it("reports a missing connection when no bootstrap is stored", async () => {
    storedBootstrap.mockReturnValue(null);
    render(<ServerSettings />);

    expect(
      await screen.findByText("未找到服务器连接信息，请重新打开访问链接"),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.queryByText("读取中…")).not.toBeInTheDocument(),
    );
  });
});
