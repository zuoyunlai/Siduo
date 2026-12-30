import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";

const { parseCalls } = vi.hoisted(() => ({ parseCalls: [] as string[] }));

vi.mock("react-markdown", async (importOriginal) => {
  const actual = await importOriginal<typeof import("react-markdown")>();
  const React = await import("react");
  const Actual = actual.default;
  return {
    ...actual,
    default: (props: Parameters<typeof Actual>[0]) => {
      parseCalls.push(String(props.children ?? ""));
      return React.createElement(Actual, props);
    },
  };
});

import {
  MarkdownBlock,
  MarkdownMessage,
  splitMarkdownBlocks,
} from "./MarkdownMessage";
import { MessageBubble } from "./MessageBubble";
import { setLanguage } from "../i18n";

describe("MarkdownMessage", () => {
  beforeEach(() => {
    parseCalls.length = 0;
  });
  afterEach(cleanup);

  it("renders emphasis, lists, and inline code", () => {
    render(<MarkdownMessage text={"**加粗** 和 `code`\n\n- 一\n- 二"} />);

    expect(screen.getByText("加粗").tagName).toBe("STRONG");
    expect(screen.getByText("code").tagName).toBe("CODE");
    expect(screen.getByText("一").closest("li")).not.toBeNull();
  });

  it("renders fenced code blocks with a copy button", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    render(<MarkdownMessage text={"```ts\nconst a = 1;\n```"} />);
    expect(screen.getByText("ts")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "复制代码" }));

    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith("const a = 1;"),
    );
    expect(await screen.findByText("已复制")).toBeInTheDocument();
  });

  it("toggles wrapping for long code lines", () => {
    render(<MarkdownMessage text={"```text\nvery long line\n```"} />);
    const pre = screen.getByText("very long line").closest("pre");

    expect(pre).not.toHaveClass("whitespace-pre-wrap");
    fireEvent.click(screen.getByRole("button", { name: "自动换行" }));
    expect(pre).toHaveClass("whitespace-pre-wrap");
    fireEvent.click(screen.getByRole("button", { name: "自动换行" }));
    expect(pre).not.toHaveClass("whitespace-pre-wrap");
  });

  it("renders local images lazily without a referrer", () => {
    render(<MarkdownMessage text={"![shot](assets/shot.png)"} />);

    const image = screen.getByRole("img", { name: "shot" });
    expect(image).toHaveAttribute("src", "assets/shot.png");
    expect(image).toHaveAttribute("loading", "lazy");
    expect(image).toHaveAttribute("referrerpolicy", "no-referrer");
    expect(image.className).toContain("max-w-full");
  });

  it("does not render remote images", () => {
    render(
      <MarkdownMessage text={"![shot](https://example.com/shot.png)"} />,
    );

    expect(document.querySelector("img")).toBeNull();
  });

  it("renders inline images", () => {
    const inline = "data:image/png;base64,iVBORw0KGgo=";
    render(<MarkdownMessage text={`![inline](${inline})`} />);

    const image = screen.getByRole("img", { name: "inline" });
    expect(image).toHaveAttribute("src", inline);
  });

  it("does not render raw html", () => {
    render(<MarkdownMessage text={"<img src=x onerror=alert(1)>"} />);

    expect(document.querySelector("img")).toBeNull();
  });

  it("keeps safe links and drops javascript urls", () => {
    render(
      <MarkdownMessage
        text={"[docs](https://example.com) [bad](javascript:alert(1))"}
      />,
    );

    const safe = screen.getByRole("link", { name: "docs" });
    expect(safe).toHaveAttribute("href", "https://example.com");
    expect(safe).toHaveAttribute("rel", "noreferrer noopener");
    expect(safe.className).toContain("text-primary");
    expect(screen.queryByRole("link", { name: "bad" })).toBeNull();
    expect(screen.getByText("bad")).toBeInTheDocument();
  });

  it("does not render protocol-relative links", () => {
    render(<MarkdownMessage text={"[evil](//evil.example/path)"} />);
    expect(screen.queryByRole("link", { name: "evil" })).toBeNull();
  });

  it("renders task list checkboxes with the theme accent", () => {
    render(<MarkdownMessage text={"- [x] 已完成\n- [ ] 未完成"} />);

    const boxes = screen.getAllByRole("checkbox");
    expect(boxes).toHaveLength(2);
    expect(boxes[0]).toBeChecked();
    expect(boxes[1]).not.toBeChecked();
    expect(boxes[0].className).toContain("accent-primary");
  });
});

describe("splitMarkdownBlocks", () => {
  it("returns no blocks for empty or whitespace-only text", () => {
    expect(splitMarkdownBlocks("")).toEqual([]);
    expect(splitMarkdownBlocks("   \n\n\t\n")).toEqual([]);
  });

  it("splits paragraphs and headings on blank lines without empty blocks", () => {
    expect(
      splitMarkdownBlocks("\n\n# 标题\n\n第一段\n\n第二段\n\n"),
    ).toEqual(["# 标题", "第一段", "第二段"]);
  });

  it("keeps the existing prefix stable when appending ordinary blocks", () => {
    const before = splitMarkdownBlocks("甲\n\n## 乙\n\n丙");
    const after = splitMarkdownBlocks("甲\n\n## 乙\n\n丙\n\n丁\n\n## 戊");
    expect(after.slice(0, before.length)).toEqual(before);
    expect(after).toEqual(["甲", "## 乙", "丙", "丁", "## 戊"]);
  });

  it("does not split on blank lines inside fenced code blocks", () => {
    expect(splitMarkdownBlocks("前\n\n```ts\nconst a = 1;\n\nconst b = 2;\n```\n\n后")).toEqual([
      "前",
      "```ts\nconst a = 1;\n\nconst b = 2;\n```",
      "后",
    ]);
    expect(splitMarkdownBlocks("~~~\ncode\n\n```\n~~~")).toEqual([
      "~~~\ncode\n\n```\n~~~",
    ]);
    // A shorter fence of the opening character inside a longer fence is content.
    expect(
      splitMarkdownBlocks("````md\nline\n\n```\n\nstill code\n````\n\n后"),
    ).toEqual([
      "````md\nline\n\n```\n\nstill code\n````",
      "后",
    ]);
  });

  it("keeps continuous list items together across blank lines", () => {
    expect(splitMarkdownBlocks("- 一\n\n- 二\n\n1. 三")).toEqual([
      "- 一\n\n- 二\n\n1. 三",
    ]);
    expect(splitMarkdownBlocks("- 一\n\n- 二\n\n段落")).toEqual([
      "- 一\n\n- 二",
      "段落",
    ]);
  });

  it("keeps table rows, blockquotes, and indented code together", () => {
    expect(splitMarkdownBlocks("| a | b |\n| --- | --- |\n\n| c | d |")).toEqual([
      "| a | b |\n| --- | --- |\n\n| c | d |",
    ]);
    expect(splitMarkdownBlocks("> 一\n\n> 二\n\n段落")).toEqual([
      "> 一\n\n> 二",
      "段落",
    ]);
    expect(splitMarkdownBlocks("    代码一\n\n    代码二\n\n段落")).toEqual([
      "    代码一\n\n    代码二",
      "段落",
    ]);
  });
});

const EQUIVALENCE_FIXTURE = [
  "# 标题",
  "",
  "第一段，**加粗** 和 `code`。",
  "",
  "- 无序一",
  "- 无序二",
  "",
  "1. 有序一",
  "2. 有序二",
  "",
  "| 列一 | 列二 |",
  "| --- | --- |",
  "| 甲 | 乙 |",
  "",
  "> 引用第一行",
  "> 引用第二行",
  "",
  "```ts",
  "const a = 1;",
  "",
  "const b = 2;",
  "```",
  "",
  "#### 四级标题",
  "",
  "结尾段落。",
].join("\n");

/**
 * Parsing the whole document leaves formatting whitespace text nodes between
 * top-level elements; per-block parsing has no wrapper and no between-block
 * whitespace. Those text nodes are not rendered and carry no semantics, so
 * drop whitespace only between tags (code/pre text stays untouched).
 */
function normalizeHtml(html: string): string {
  return html.replace(/>\s+</g, "><");
}

describe("MarkdownMessage block rendering", () => {
  beforeEach(() => {
    parseCalls.length = 0;
  });
  afterEach(cleanup);

  it("matches whole-document rendering for mixed top-level blocks", () => {
    expect(splitMarkdownBlocks(EQUIVALENCE_FIXTURE).length).toBeGreaterThan(1);
    const view = render(
      <div>
        <div data-testid="chunked">
          <MarkdownMessage text={EQUIVALENCE_FIXTURE} />
        </div>
        <div data-testid="whole">
          <MarkdownBlock text={EQUIVALENCE_FIXTURE} />
        </div>
      </div>,
    );
    const chunked = view.getByTestId("chunked");
    const whole = view.getByTestId("whole");
    const chunkedBody = chunked.querySelector(".markdown-body");
    expect(chunkedBody).not.toBeNull();
    expect(normalizeHtml(chunkedBody!.innerHTML)).toBe(
      normalizeHtml(whole.innerHTML),
    );

    const chunkedLines = Array.from(
      chunked.querySelectorAll("[data-line]"),
    ).map((element) => element.getAttribute("data-line"));
    const wholeLines = Array.from(
      whole.querySelectorAll("[data-line]"),
    ).map((element) => element.getAttribute("data-line"));
    expect(chunkedLines).toEqual(wholeLines);
    expect(chunkedLines).toContain("26");
    expect(
      within(chunked).getByText("结尾段落。").closest("[data-line]"),
    ).toHaveAttribute("data-line", "26");
    expect(
      within(chunked)
        .getByText("第一段，", { exact: false })
        .closest("[data-line]"),
    ).toHaveAttribute("data-line", "3");
    expect(
      within(chunked).getByText(/引用第一行/).closest("[data-line]"),
    ).toHaveAttribute("data-line", "15");
    expect(
      within(chunked).getByText(/const b = 2;/).closest("[data-line]"),
    ).toHaveAttribute("data-line", "18");
  });

  it("keeps existing DOM nodes and skips reparsing when blocks are appended", () => {
    const firstText = "第一段\n\n## 标题一";
    const view = render(<MarkdownMessage text={firstText} />);
    const firstParagraph = screen.getByText("第一段");
    const firstHeading = screen.getByText("标题一");
    expect(parseCalls).toEqual(["第一段", "## 标题一"]);

    parseCalls.length = 0;
    view.rerender(<MarkdownMessage text={`${firstText}\n\n追加段落`} />);

    expect(parseCalls).toEqual(["追加段落"]);
    expect(screen.getByText("第一段")).toBe(firstParagraph);
    expect(screen.getByText("标题一")).toBe(firstHeading);
    expect(screen.getByText("追加段落")).toBeInTheDocument();
  });

  it("reparses only the growing trailing block", () => {
    const view = render(<MarkdownMessage text={"第一段\n\n第二段开始"} />);
    const firstParagraph = screen.getByText("第一段");
    expect(parseCalls).toEqual(["第一段", "第二段开始"]);

    parseCalls.length = 0;
    view.rerender(
      <MarkdownMessage text={"第一段\n\n第二段开始，继续增长"} />,
    );

    expect(parseCalls).toEqual(["第二段开始，继续增长"]);
    expect(screen.getByText("第一段")).toBe(firstParagraph);
    expect(screen.getByText("第二段开始，继续增长")).toBeInTheDocument();
  });

  it("matches whole-document rendering for setext headings and continuation lines", () => {
    const fixture =
      "安装步骤\n---\n\n正文第一行\n    续行\n\n> 引用内容\n续行内容\n";
    const view = render(
      <div>
        <div data-testid="chunked">
          <MarkdownMessage text={fixture} />
        </div>
        <div data-testid="whole">
          <MarkdownBlock text={fixture} />
        </div>
      </div>,
    );
    const chunked = view.getByTestId("chunked");
    const chunkedBody = chunked.querySelector(".markdown-body");
    expect(chunkedBody).not.toBeNull();
    expect(normalizeHtml(chunkedBody!.innerHTML)).toBe(
      normalizeHtml(view.getByTestId("whole").innerHTML),
    );
    expect(within(chunked).getByRole("heading", { name: "安装步骤" })).toBeInTheDocument();
    expect(within(chunked).queryByText("---")).toBeNull();
  });

  it("resolves reference links and footnotes across the document", () => {
    const fixture =
      "详见 [文档][1]。\n\n[1]: https://example.com\n\n说明[^1]\n\n[^1]: 脚注内容";
    const view = render(
      <div>
        <div data-testid="chunked">
          <MarkdownMessage text={fixture} />
        </div>
        <div data-testid="whole">
          <MarkdownBlock text={fixture} />
        </div>
      </div>,
    );
    const chunked = view.getByTestId("chunked");
    const chunkedBody = chunked.querySelector(".markdown-body");
    expect(chunkedBody).not.toBeNull();
    expect(normalizeHtml(chunkedBody!.innerHTML)).toBe(
      normalizeHtml(view.getByTestId("whole").innerHTML),
    );
    expect(within(chunked).getByRole("link", { name: "文档" })).toHaveAttribute(
      "href",
      "https://example.com",
    );
  });
});

describe("MessageBubble", () => {
  afterEach(cleanup);

  it("renders assistant replies as markdown", () => {
    render(
      <MessageBubble
        item={{ kind: "assistant", id: "1", text: "**好**" }}
      />,
    );

    expect(screen.getByText("好").tagName).toBe("STRONG");
  });

  it("resolves reference links defined after a blank line in an assistant reply", () => {
    render(
      <MessageBubble
        item={{
          kind: "assistant",
          id: "ref",
          text: "详见 [文档][1]。\n\n[1]: https://example.com",
        }}
      />,
    );

    expect(screen.getByRole("link", { name: "文档" })).toHaveAttribute(
      "href",
      "https://example.com",
    );
  });

  it("keeps user messages literal", () => {
    render(
      <MessageBubble item={{ kind: "user", id: "2", text: "**好**" }} />,
    );

    expect(screen.getByText("**好**")).toBeInTheDocument();
  });

  it("renders notices as a divider", () => {
    render(
      <MessageBubble
        item={{ kind: "notice", id: "3", text: "上下文已压缩" }}
      />,
    );

    expect(
      screen.getByRole("separator", { name: "上下文已压缩" }),
    ).toBeInTheDocument();
  });

  it("translates interrupted-turn errors at render time", () => {
    setLanguage("en");
    try {
      render(
        <MessageBubble
          item={{ kind: "error", id: "e1", text: "上一轮回复在完成前中断" }}
        />,
      );
      expect(screen.getByRole("alert")).toHaveTextContent(
        "The previous reply was interrupted before it finished",
      );
    } finally {
      setLanguage("zh");
    }
  });
});
