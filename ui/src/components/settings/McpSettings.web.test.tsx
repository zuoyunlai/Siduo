import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, screen } from "@testing-library/react";
import { renderWithShortcuts as render } from "../../test-utils";
import { setFeatureEnabled } from "../../features";

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => false,
  invoke: vi.fn(),
}));

import { McpSettings } from "./McpSettings";

describe("McpSettings in a browser host", () => {
  beforeEach(() => {
    localStorage.clear();
    setFeatureEnabled("SharedLibrary", true);
  });

  afterEach(() => {
    setFeatureEnabled("SharedLibrary", false);
    cleanup();
    localStorage.clear();
  });

  it("hides the desktop shared registry and explains browser-local storage", () => {
    render(<McpSettings />);

    expect(screen.queryByText("MCP 注册与后端授权")).not.toBeInTheDocument();
    expect(
      screen.getByText(
        "网页模式：这里的 MCP 配置保存在当前浏览器中，仅对内置 goose 后端生效。",
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        "共享库未启用：仅 goose（内置）自动继承这里的本地 MCP 配置，外部后端不会收到这些条目。",
      ),
    ).toBeInTheDocument();
  });
});