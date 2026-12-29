import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";

const { invokeMock, isTauriMock } = vi.hoisted(() => ({
  invokeMock: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
  isTauriMock: vi.fn(() => true),
}));

const { serverRequestMock } = vi.hoisted(() => ({
  serverRequestMock: vi.fn<(path: string, init?: unknown) => Promise<unknown>>(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: isTauriMock,
  invoke: invokeMock,
}));
vi.mock("../../serverClient", () => ({
  serverRequest: (path: string, init?: unknown) =>
    serverRequestMock(path, init),
}));

import { LogSettings } from "./LogSettings";

describe("LogSettings", () => {
  beforeEach(() => {
    isTauriMock.mockReturnValue(true);
    invokeMock.mockReset();
    serverRequestMock.mockReset();
    serverRequestMock.mockImplementation((path: string) => {
      if (path === "/api/logs/list") {
        return Promise.resolve([
          { name: "siduo-serve.log", size: 1234, day: 20365 },
        ]);
      }
      if (path === "/api/logs/read") {
        return Promise.resolve("server log content");
      }
      if (path === "/api/logs/clear") {
        return Promise.resolve(1);
      }
      return Promise.resolve(undefined);
    });
    invokeMock.mockImplementation((command: string, args?: unknown) => {
      if (command === "list_logs") {
        return Promise.resolve([
          { name: "siduo-12.log", size: 2048, day: 12 },
          { name: "siduo-10.log", size: 512, day: 10 },
        ]);
      }
      if (command === "read_log") {
        const name = (args as { name: string }).name;
        return Promise.resolve(`content of ${name}`);
      }
      if (command === "clear_logs") {
        return Promise.resolve(2);
      }
      return Promise.resolve(undefined);
    });
  });

  afterEach(() => {
    cleanup();
    isTauriMock.mockReset();
  });

  it("lists and reads server logs in a browser host", async () => {
    isTauriMock.mockReturnValue(false);

    render(<LogSettings />);

    expect(await screen.findByText("siduo-serve.log")).toBeInTheDocument();
    expect(await screen.findByText("server log content")).toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalled();
    expect(serverRequestMock).toHaveBeenCalledWith("/api/logs/list", {
      body: {},
    });
  });

  it("lists logs and previews the newest", async () => {
    render(<LogSettings />);

    expect(await screen.findByText("siduo-12.log")).toBeInTheDocument();
    expect(screen.getByText("siduo-10.log")).toBeInTheDocument();
    expect(
      await screen.findByText("content of siduo-12.log"),
    ).toBeInTheDocument();
  });

  it("switches files and clears logs", async () => {
    render(<LogSettings />);
    await screen.findByText("siduo-12.log");

    fireEvent.click(screen.getByRole("button", { name: "siduo-10.log" }));

    expect(
      await screen.findByText("content of siduo-10.log"),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "清空日志" }));
    const dialog = await screen.findByRole("dialog", {
      name: "清空所有诊断日志？",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "清空日志" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("clear_logs"),
    );
    expect(await screen.findByText("已清空 2 个日志文件")).toBeInTheDocument();
  });
});
