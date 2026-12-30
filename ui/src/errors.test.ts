import { describe, expect, it } from "vitest";
import { errorMessage, errorText } from "./errors";
import { setLanguage } from "./i18n";

describe("errorMessage", () => {
  it("uses the close reason carried by each closed connection error", () => {
    const first = Object.assign(new Error("ACP connection closed"), {
      acpCloseReason: "ticket expired",
    });
    const second = Object.assign(new Error("ACP connection closed"), {
      acpCloseReason: "backend restarted",
    });
    expect(errorMessage(first)).toBe("后端连接已断开：ticket expired");
    expect(errorMessage(second)).toBe("后端连接已断开：backend restarted");
    expect(errorMessage(new Error("ACP connection closed"))).toBe(
      "ACP connection closed",
    );
  });

  it("keeps plain error messages unchanged", () => {
    expect(errorMessage(new Error("boom"))).toBe("boom");
  });

  it("appends JSON-RPC error data so backend reasons stay visible", () => {
    const error = Object.assign(new Error("Invalid params"), {
      data: "Schedule name must use only alphanumeric characters",
    });
    expect(errorMessage(error)).toBe(
      "Invalid params: Schedule name must use only alphanumeric characters",
    );
  });

  it("stringifies non-Error values", () => {
    expect(errorMessage("offline")).toBe("offline");
  });

  it("shows a Chinese hint for credits-exhausted prompt errors", () => {
    const error = Object.assign(
      new Error(
        "Please check your account with your provider to add more credits, then resend your message to continue.",
      ),
      { data: { reason: "credits_exhausted" } },
    );
    expect(errorMessage(error)).toBe(
      "模型服务额度不足，请确认服务商账户余额后重新发送。",
    );
  });

  it("maps credits errors even when only the message matches", () => {
    expect(
      errorMessage(new Error("Insufficient Balance (request_id: 123)")),
    ).toBe("模型服务额度不足，请确认服务商账户余额后重新发送。");
  });

  it("drops the generic turn_failed JSON and keeps the provider message", () => {
    const error = Object.assign(
      new Error("model produced an empty response"),
      { code: -32603, data: { reason: "turn_failed" } },
    );
    expect(errorMessage(error)).toBe("model produced an empty response");
  });

  it("falls back to a Chinese hint for empty failed turns", () => {
    const error = Object.assign(new Error(""), {
      code: -32603,
      data: { reason: "turn_failed" },
    });
    expect(errorMessage(error)).toBe("本轮处理失败，请稍后重试。");
  });

  it("maps authentication-required errors to a Chinese hint", () => {
    const error = Object.assign(new Error("Authentication required"), {
      code: -32000,
      data: { reason: "turn_failed" },
    });
    expect(errorMessage(error)).toBe(
      "需要登录模型服务商，请检查设置中的 API Key 与账户状态后重试。",
    );
  });

  it("keeps other -32000 server errors unchanged", () => {
    const error = Object.assign(new Error("backend exploded"), {
      code: -32000,
    });
    expect(errorMessage(error)).toBe("backend exploded");
  });

  it("maps common provider limit errors", () => {
    expect(
      errorMessage(new Error("Rate limit exceeded, please retry later")),
    ).toBe("模型服务请求过于频繁（被限流），请稍后重试。");
    expect(
      errorMessage(
        new Error("This model's maximum context length is 128000 tokens"),
      ),
    ).toBe("输入超出模型上下文上限，请压缩上下文或减少附件后重试。");
    expect(errorMessage(new Error("Network error: connection refused"))).toBe(
      "网络连接异常，请检查网络后重试。",
    );
  });

  it("localizes skill and library errors for the English UI", () => {
    try {
      setLanguage("en");
      expect(errorText(new Error("同名技能已存在"))).toBe(
        "A skill with the same name already exists",
      );
      expect(
        errorText(new Error("技能附属文件数量超过上限（200 个）")),
      ).toBe("Too many supporting files (limit 200)");
      expect(
        errorText(new Error("技能目录包含符号链接或 junction：references")),
      ).toBe("The skill directory contains a symlink or junction: references");
      expect(
        errorText(new Error("技能附属文件超过 1 MB 上限：scripts/run.ps1")),
      ).toBe("Supporting file exceeds 1 MB: scripts/run.ps1");
      expect(
        errorText(new Error("下载失败：HTTP 404")),
      ).toBe("Download failed: HTTP 404");
      expect(
        errorText(new Error("导入技能包含需要确认的可执行 frontmatter 字段：hooks")),
      ).toBe(
        "The imported skill contains executable frontmatter fields that need confirmation: hooks",
      );
      setLanguage("zh");
      expect(errorText(new Error("同名技能已存在"))).toBe("同名技能已存在");
    } finally {
      setLanguage("zh");
    }
  });

  it("localizes remote workspace guard errors for the English UI", () => {
    try {
      setLanguage("en");
      expect(errorText(new Error("此操作在远程工作区模式下不可用"))).toBe(
        "This operation is unavailable in a remote workspace",
      );
      expect(errorText(new Error("远程文件超过 200 KB"))).toBe(
        "The remote file exceeds 200 KB",
      );
    } finally {
      setLanguage("zh");
    }
  });

  it("localizes common MCP command errors for the English UI", () => {
    try {
      setLanguage("en");
      expect(
        errorMessage(
          new Error("HTTP MCP 地址必须以 http:// 或 https:// 开头"),
        ),
      ).toBe("HTTP MCP address must start with http:// or https://");
      expect(errorMessage(new Error("未授权的 MCP 条目：files"))).toBe(
        "Unauthorized MCP entry: files",
      );
      expect(
        errorMessage(
          new Error("同一 host 下 MCP 服务器名称必须唯一：Files"),
        ),
      ).toBe("MCP server names must be unique on a host: Files");
    } finally {
      setLanguage("zh");
    }
  });
});
