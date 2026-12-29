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
  invokeMock: vi.fn(),
  isTauriMock: vi.fn(() => true),
}));

const { serverRequestMock } = vi.hoisted(() => ({
  serverRequestMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: isTauriMock,
  invoke: invokeMock,
}));
vi.mock("../../serverClient", () => ({
  serverRequest: (...args: unknown[]) => serverRequestMock(...args),
}));

import { PromptSettings } from "./PromptSettings";

const prompts = [
  {
    name: "summarize",
    description: "总结对话",
    content: "a",
    customized: false,
  },
  { name: "review", description: "审查代码", content: "b", customized: true },
  { name: "plan", description: "制定计划", content: "c", customized: false },
];

describe("PromptSettings", () => {
  beforeEach(() => {
    isTauriMock.mockReturnValue(true);
    invokeMock.mockReset();
    invokeMock.mockResolvedValue(prompts);
    serverRequestMock.mockReset();
    serverRequestMock.mockImplementation((path: string) => {
      if (path === "/api/prompts/list") return Promise.resolve(prompts);
      return Promise.resolve(undefined);
    });
  });

  afterEach(() => {
    cleanup();
    isTauriMock.mockReset();
  });

  it("loads prompts through the server in a browser host", async () => {
    isTauriMock.mockReturnValue(false);

    render(<PromptSettings />);

    expect(await screen.findByText("summarize")).toBeInTheDocument();
    expect(screen.getByText("3 个模板")).toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalled();
    expect(serverRequestMock).toHaveBeenCalledWith("/api/prompts/list", {
      body: {},
    });
  });

  it("lists every template with a count", async () => {
    render(<PromptSettings />);

    expect(await screen.findByText("summarize")).toBeInTheDocument();
    expect(screen.getByText("3 个模板")).toBeInTheDocument();
  });

  it("copies a prompt template", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    render(<PromptSettings />);
    await screen.findByText("summarize");

    fireEvent.click(screen.getAllByRole("button", { name: "复制" })[0]);

    await waitFor(() => expect(writeText).toHaveBeenCalledWith("a"));
    expect(
      await screen.findByRole("button", { name: "已复制" }),
    ).toBeInTheDocument();
  });

  it("restores all customized prompts", async () => {
    render(<PromptSettings />);
    await screen.findByText("review");

    fireEvent.click(screen.getByRole("button", { name: "恢复默认" }));
    const dialog = await screen.findByRole("dialog", { name: "恢复默认?" });
    fireEvent.click(within(dialog).getByRole("button", { name: "恢复默认" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("reset_prompt", {
        name: "review",
      }),
    );
    expect(
      await screen.findByText("已恢复内置提示词，重启应用后生效"),
    ).toBeInTheDocument();
  });

  it("filters templates by name or description", async () => {
    render(<PromptSettings />);
    await screen.findByText("summarize");

    fireEvent.change(screen.getByLabelText("搜索提示词"), {
      target: { value: "审查" },
    });

    expect(screen.getByText("review")).toBeInTheDocument();
    expect(screen.queryByText("summarize")).not.toBeInTheDocument();
    expect(screen.getByText("1 个模板")).toBeInTheDocument();
  });

  it("shows only customized templates when toggled", async () => {
    render(<PromptSettings />);
    await screen.findByText("summarize");

    fireEvent.click(screen.getByRole("button", { name: "只看已自定义" }));

    expect(screen.getByText("review")).toBeInTheDocument();
    expect(screen.queryByText("plan")).not.toBeInTheDocument();
    expect(screen.getByText("1 个模板")).toBeInTheDocument();
  });

  it("says so when nothing matches", async () => {
    render(<PromptSettings />);
    await screen.findByText("summarize");

    fireEvent.change(screen.getByLabelText("搜索提示词"), {
      target: { value: "不存在的模板" },
    });

    await waitFor(() =>
      expect(screen.getByText("没有匹配的提示词")).toBeInTheDocument(),
    );
  });
});
