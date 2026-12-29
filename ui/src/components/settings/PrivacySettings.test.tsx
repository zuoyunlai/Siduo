import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
} from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";

const { serverRequestMock } = vi.hoisted(() => ({
  serverRequestMock: vi.fn(),
}));

const { invokeMock, isTauriMock } = vi.hoisted(() => ({
  invokeMock: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(),
  isTauriMock: vi.fn(() => true),
}));

vi.mock("../../serverClient", () => ({
  serverRequest: (...args: unknown[]) => serverRequestMock(...args),
}));
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: isTauriMock,
  invoke: invokeMock,
}));

import { PrivacySettings } from "./PrivacySettings";

describe("PrivacySettings", () => {
  beforeEach(() => {
    isTauriMock.mockReturnValue(true);
    serverRequestMock.mockReset();
    serverRequestMock.mockImplementation(async (path: string) => {
      if (path === "/api/redaction/get") {
        return { patterns: ["secret-[0-9]+"], builtin: [], path: "/root/.config/goose/redaction.yaml" };
      }
      return undefined;
    });
    invokeMock.mockReset();
    invokeMock.mockImplementation((command: string) => {
      if (command === "get_redaction_rules") {
        return Promise.resolve({
          patterns: ["secret-[0-9]+"],
          builtin: ["ghp_[A-Za-z0-9]{30,}"],
          path: "C:\\config\\redaction.yaml",
        });
      }
      if (command === "preview_redaction") {
        return Promise.resolve("hello ************");
      }
      if (command === "save_redaction_rules") {
        return Promise.resolve({
          patterns: ["secret-[0-9]+", "internal-[A-Z]+"],
          builtin: [],
          path: "C:\\config\\redaction.yaml",
        });
      }
      return Promise.resolve(undefined);
    });
  });

  afterEach(() => {
    cleanup();
    isTauriMock.mockReset();
  });

  it("edits rules through the server in a browser host", async () => {
    isTauriMock.mockReturnValue(false);

    render(<PrivacySettings />);

    const rules = await screen.findByLabelText("自定义脱敏规则");
    expect(rules).toHaveValue("secret-[0-9]+");
    expect(invokeMock).not.toHaveBeenCalled();
    expect(serverRequestMock).toHaveBeenCalledWith("/api/redaction/get", {
      body: {},
    });
    expect(
      screen.getByText(
        "网页端：自定义规则保存后立即用于服务器日志脱敏；工具输出的脱敏仍以桌面端保护层为准。",
      ),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "重启后端以生效" }),
    ).not.toBeInTheDocument();
  });

  it("loads, previews and saves custom rules", async () => {
    render(<PrivacySettings />);

    const rules = await screen.findByLabelText("自定义脱敏规则");
    expect(rules).toHaveValue("secret-[0-9]+");

    fireEvent.change(rules, {
      target: { value: "secret-[0-9]+\ninternal-[A-Z]+" },
    });
    fireEvent.change(screen.getByLabelText("测试文本"), {
      target: { value: "hello secret-123" },
    });
    fireEvent.click(screen.getByRole("button", { name: "测试脱敏" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("preview_redaction", {
        text: "hello secret-123",
        patterns: ["secret-[0-9]+", "internal-[A-Z]+"],
      }),
    );
    expect(await screen.findByText("hello ************")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "保存规则" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("save_redaction_rules", {
        patterns: ["secret-[0-9]+", "internal-[A-Z]+"],
      }),
    );
    expect(await screen.findByText(/已保存/)).toBeInTheDocument();
  });

  it("shows a validation error from the backend", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "get_redaction_rules") {
        return Promise.resolve({ patterns: [], builtin: [], path: "" });
      }
      if (command === "preview_redaction") {
        return Promise.reject(new Error("第 1 条规则无效：("));
      }
      return Promise.resolve(undefined);
    });

    render(<PrivacySettings />);
    fireEvent.change(await screen.findByLabelText("测试文本"), {
      target: { value: "x" },
    });
    fireEvent.click(screen.getByRole("button", { name: "测试脱敏" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "第 1 条规则无效",
    );
  });
});
