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

  it("shows only the server section on the web host", async () => {
    render(<SettingsDialog open onClose={() => {}} />);

    expect(
      screen.getByRole("button", { name: "服务器" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "模型" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "通用" }),
    ).not.toBeInTheDocument();
    expect(
      await screen.findByText("服务器模式"),
    ).toBeInTheDocument();
  });
});
