import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, screen } from "@testing-library/react";

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => false,
  invoke: vi.fn(),
}));

import { SettingsDialog } from "./SettingsDialog";
import {
  configurePlatformCapabilities,
  resetPlatformCapabilities,
} from "../platform/policy";
import { renderWithShortcuts as render } from "../test-utils";

describe("SettingsDialog in server mode", () => {
  beforeEach(() => {
    window.localStorage.clear();
    resetPlatformCapabilities();
    configurePlatformCapabilities({ desktop: false, settings: true });
  });

  afterEach(() => {
    cleanup();
    resetPlatformCapabilities();
    window.localStorage.clear();
  });

  it("shows the server sections plus the shared client-side settings", async () => {
    render(<SettingsDialog open onClose={() => {}} />);

    for (const name of [
      "服务器",
      "后端",
      "通用",
      "主题",
      "快捷键",
      "聊天",
      "功能开关",
      "工具权限",
      "工作流",
      "本地指标",
      "配方",
      "技能",
      "扩展",
      "应用",
      "日志",
      "集合包",
      "诊断",
      "提示词",
      "关于",
      "子代理",
      "Agent",
      "MCP 服务器",
      "隐私",
      "Hooks",
    ]) {
      expect(screen.getByRole("button", { name })).toBeInTheDocument();
    }
    // Desktop-host-command sections stay hidden until their server routes exist.
    expect(
      screen.queryByRole("button", { name: "模型" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "远程配对" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "定时计划" }),
    ).not.toBeInTheDocument();
    expect(await screen.findByText("服务器模式")).toBeInTheDocument();
  });
});
