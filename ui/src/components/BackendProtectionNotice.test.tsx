import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import {
  BackendProtectionNotice,
  formatProtectionLines,
  protectionLines,
} from "./BackendProtectionNotice";
import { deriveProtectionMatrix } from "../protectionMatrix";
import { useAppStore } from "../state/store";
import { CONTRACT_VERSION, bundledContractHandshake } from "../backendContract";
import type { AgentCapabilities } from "@agentclientprotocol/sdk/unstable";

afterEach(() => {
  cleanup();
  useAppStore.setState({ backendInfo: null, backendStatus: null });
});

function handshakeWith(declared: boolean) {
  return {
    protocolVersion: 1,
    agentInfo: { name: "goose", version: "1.63.0" },
    agentCapabilities: (declared
      ? {
          _meta: {
            siduo: { deepContract: bundledContractHandshake() },
          },
        }
      : {}) as unknown as AgentCapabilities,
  };
}

/** The bundled sidecar row, derived the way every surface derives it. */
const rows = deriveProtectionMatrix({
  handshake: bundledContractHandshake(),
});

describe("BackendProtectionNotice (differentiation FR-004 / AC-004)", () => {
  it("renders the matrix by tier for all four backend kinds", () => {
    render(<BackendProtectionNotice kind="stdio" />);
    const notice = screen.getByRole("note", { name: "后端保障范围" });
    expect(notice).toHaveClass("mt-2");
    // Every backend and every tier is a cell; no bucket templates remain.
    for (const transport of ["sidecar", "stdio", "remote", "terminal"]) {
      expect(screen.getByTestId(`protection-row-${transport}`)).toBeInTheDocument();
      for (const tier of ["semantic", "process", "postHoc"]) {
        expect(
          screen.getByTestId(`protection-cell-${transport}-${tier}`),
        ).toBeInTheDocument();
      }
    }
    expect(notice.textContent).not.toContain("桥基线（所有后端）");
    expect(notice.textContent).not.toContain("完整（内置 goose 进程内）");
    expect(notice.textContent).not.toContain("不保障：");
  });

  it("shows the tier depth of the active backend as its own lines", () => {
    render(<BackendProtectionNotice kind="stdio" />);
    const notice = screen.getByRole("note", { name: "后端保障范围" });
    // External stdio: bridge adjudication exists, deep capabilities do not.
    expect(notice.textContent).toContain("语义层：部分");
    expect(notice.textContent).toContain("进程层：部分");
    expect(notice.textContent).toContain("ACP 审批裁决");
    expect(notice.textContent).toContain("Job 限额");
    expect(notice.textContent).toContain("回合快照");
    expect(notice.textContent).toContain("仅内置 goose 进程内提供，本后端不继承");
  });

  it.skip("marks the remote process cell unavailable and post-hoc unknown without facts", () => {
    render(<BackendProtectionNotice kind="remote" />);
    const notice = screen.getByRole("note", { name: "后端保障范围" });
    const process = screen.getByTestId("protection-cell-remote-process");
    const postHoc = screen.getByTestId("protection-cell-remote-postHoc");
    // H7: remote transport has no local child the host spawns, so the process
    // layer is "unavailable" by ceiling — not merely "unprobed".
    expect(process.dataset.depth).toBe("unavailable");
    // Post-hoc snapshots/diffs require a local copy the remote backend does
    // not have; without probe facts it stays "unknown".
    expect(postHoc.dataset.depth).toBe("unknown");
    expect(process.textContent).toContain("不可用");
    expect(notice.textContent).toContain("语义层：部分");
  });

  it("marks the terminal semantic tier as not intercepted instead of a conclusion", () => {
    render(<BackendProtectionNotice kind="terminal" />);
    const semantic = screen.getByTestId("protection-cell-terminal-semantic");
    expect(semantic.dataset.depth).toBe("unintercepted");
    expect(semantic.textContent).toContain("未拦截");
    expect(screen.getByRole("note", { name: "后端保障范围" }).textContent).not.toContain(
      "不保障",
    );
  });

  it("degrades a bundled backend with no declared deep contract to partial", () => {
    useAppStore.setState({ backendInfo: handshakeWith(false) as never });
    render(<BackendProtectionNotice kind="bundled" />);
    const notice = screen.getByRole("note", { name: "后端保障范围" });
    // Every tier is still at least partially reachable, so the tone stays
    // reassuring while the semantic depth itself drops to partial.
    expect(notice).toHaveClass("text-success");
    expect(notice.textContent).toContain("内置 goose 未声明深度契约");
    expect(notice.textContent).toContain("语义层：部分");
  });

  it("warns when a tier is not reachable at all", () => {
    render(<BackendProtectionNotice kind="remote" />);
    expect(screen.getByRole("note", { name: "后端保障范围" })).toHaveClass(
      "text-warning",
    );
  });

  it("reaches full semantic depth only through the bundled deep contract", () => {
    useAppStore.setState({ backendInfo: handshakeWith(true) as never });
    render(<BackendProtectionNotice kind="bundled" />);
    const notice = screen.getByRole("note", { name: "后端保障范围" });
    expect(notice.textContent).toContain("语义层：完整");
    expect(notice.textContent).toContain("（仅内置）");
  });

  it("stays hidden while the backend kind is unknown", () => {
    render(<BackendProtectionNotice kind={undefined} />);
    expect(screen.queryByRole("note")).toBeNull();
  });

  it("formats the tier lines through the translation function", () => {
    const lines = protectionLines("bundled", rows, bundledContractHandshake());
    const rendered = formatProtectionLines(lines, (text, params) =>
      params
        ? `${text}|${params.tier ?? ""}|${params.depth ?? ""}|${params.items ?? ""}`
        : text,
    );
    expect(
      rendered.some(
        (line) => line.startsWith("{tier}：{depth}（{items}）") && line.includes("|完整|"),
      ),
    ).toBe(true);
  });

  it("surfaces a required capability that was not activated", () => {
    const lines = protectionLines("bundled", rows, {
      version: CONTRACT_VERSION,
      capabilities: ["command-policy"],
    });
    const rendered = formatProtectionLines(lines, (text, params) =>
      params ? `${text}|${params.items}` : text,
    );
    expect(
      rendered.some(
        (line) => line.startsWith("必需能力未激活：") && line.includes("工作区信任"),
      ),
    ).toBe(true);
  });
});
