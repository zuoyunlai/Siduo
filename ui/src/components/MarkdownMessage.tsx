import { isValidElement, memo, useMemo, useState, type ReactNode } from "react";
import ReactMarkdown, {
  defaultUrlTransform,
  type Components,
  type UrlTransform,
} from "react-markdown";
import remarkGfm from "remark-gfm";
import { Check, Copy } from "lucide-react";
import { useT } from "../i18n";
import { HighlightedCode } from "./HighlightedCode";

function CodeBlock({ code, language }: { code: string; language?: string }) {
  const t = useT();
  const [copied, setCopied] = useState(false);
  const [wrap, setWrap] = useState(false);

  async function copy() {
    try {
      await navigator.clipboard.writeText(code);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard access can be unavailable in some webviews.
    }
  }

  return (
    <div className="my-3 overflow-hidden rounded-lg border border-border/80 bg-background/60">
      <div className="flex items-center justify-between gap-2 border-b border-border/60 bg-muted/40 px-3 py-1.5 text-[11px] text-muted-foreground">
        <span className="truncate font-mono">{language ?? t("代码")}</span>
        <span className="flex shrink-0 items-center gap-0.5">
          <button
            type="button"
            aria-label={t("自动换行")}
            aria-pressed={wrap}
            onClick={() => setWrap((value) => !value)}
            className={`rounded px-1.5 py-0.5 transition-colors hover:bg-accent hover:text-foreground ${
              wrap ? "text-foreground" : ""
            }`}
          >
            {t("自动换行")}
          </button>
          <button
            type="button"
            aria-label={copied ? t("已复制") : t("复制代码")}
            onClick={() => void copy()}
            className="flex items-center gap-1 rounded px-1.5 py-0.5 transition-colors hover:bg-accent hover:text-foreground"
          >
            {copied ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
            {copied ? t("已复制") : t("复制")}
          </button>
        </span>
      </div>
      <pre
        className={`overflow-x-auto p-3.5 text-xs leading-[1.65] ${
          wrap ? "whitespace-pre-wrap break-words" : ""
        }`}
      >
        <HighlightedCode
          code={code}
          language={language}
          className="shiki-code"
        />
      </pre>
    </div>
  );
}

const SAFE_LINK = /^(https?:|mailto:|#|\/|\.{1,2}\/)/i;
function safeHref(href: string | undefined): string | null {
  if (!href) return null;
  const value = href.trim();
  if (value.startsWith("//")) return null;
  return SAFE_LINK.test(value) ? value : null;
}

/**
 * NFR-006: an assistant reply may only reference local or inline images.
 *
 * A remote image would make the reader's browser fetch a third-party host,
 * leaking the reader's IP to whoever produced the model output, so remote
 * addresses never reach an `<img>` element.
 */
const REMOTE_SCHEME = /^[a-z][a-z0-9+.-]*:/i;

export function safeImageSrc(src: string | undefined): string | null {
  if (!src) return null;
  const value = src.trim();
  if (!value) return null;
  // Inline resources stay inside the message and never hit the network.
  if (value.startsWith("data:image/")) return value;
  // A scheme (http:, https:, file:, javascript:) points at a remote host.
  if (REMOTE_SCHEME.test(value)) return null;
  // A protocol-relative address ("//host/path") is remote as well.
  if (value.startsWith("//")) return null;
  return value;
}

/**
 * react-markdown's default transform blanks every scheme it does not know,
 * `data:` included, so inline images would never render. Images get their own
 * check here; every other URL keeps the default behaviour.
 */
const safeUrlTransform: UrlTransform = (url, key, node) => {
  if (key === "src" && node.tagName === "img") {
    return safeImageSrc(url) ?? "";
  }
  return defaultUrlTransform(url);
};

type NodeWithPosition = {
  position?: { start?: { line?: number } };
};

function sourceLine(node?: NodeWithPosition): number | undefined {
  return node?.position?.start?.line;
}

type CodeElementProps = { className?: string; children?: ReactNode };

function createComponents(lineOffset: number): Components {
  const line = (node?: NodeWithPosition) => {
    const value = sourceLine(node);
    return value === undefined ? undefined : value + lineOffset;
  };
  return {
    pre({ children, node }) {
      if (!isValidElement<CodeElementProps>(children)) {
        return <pre className="overflow-x-auto text-xs leading-[1.65]">{children}</pre>;
      }
      const code = String(children.props.children ?? "").replace(/\n$/, "");
      const language = /language-([\w-]+)/.exec(
        children.props.className ?? "",
      )?.[1];
      return (
        <div data-line={line(node)}>
          <CodeBlock code={code} language={language} />
        </div>
      );
    },
    code({ children, className }) {
      if (/language-/.test(className ?? "")) {
        return <code className={className}>{children}</code>;
      }
      return (
        <code className="rounded-md border border-border/60 bg-muted/60 px-1.5 py-0.5 font-mono text-[0.85em] text-foreground">
          {children}
        </code>
      );
    },
    p({ children, node }) {
      return (
        <p
          data-line={line(node)}
          className="my-2.5 leading-[1.7] first:mt-0 last:mb-0"
        >
          {children}
        </p>
      );
    },
    a({ href, children }) {
      const target = safeHref(href);
      if (!target) {
        return <span className="underline underline-offset-2">{children}</span>;
      }
      return (
        <a
          href={target}
          target="_blank"
          rel="noreferrer noopener"
          className="font-medium text-primary underline decoration-primary/40 underline-offset-[3px] transition-colors hover:decoration-primary"
        >
          {children}
        </a>
      );
    },
    strong({ children }) {
      return <strong className="font-semibold text-foreground">{children}</strong>;
    },
    del({ children }) {
      return (
        <del className="text-muted-foreground decoration-muted-foreground/60">
          {children}
        </del>
      );
    },
    img({ src, alt }) {
      const target = safeImageSrc(src);
      if (!target) return null;
      return (
        <img
          src={target}
          alt={alt ?? ""}
          loading="lazy"
          referrerPolicy="no-referrer"
          className="my-3 max-h-80 max-w-full rounded-lg border border-border/70 object-contain shadow-[var(--shadow-raised)]"
        />
      );
    },
    ul({ children }) {
      return (
        <ul className="my-2 list-disc space-y-1 pl-5 marker:text-muted-foreground">
          {children}
        </ul>
      );
    },
    ol({ children }) {
      return (
        <ol className="my-2 list-decimal space-y-1 pl-5 marker:text-muted-foreground">
          {children}
        </ol>
      );
    },
    li({ children, node }) {
      return (
        <li data-line={line(node)} className="leading-[1.7]">
          {children}
        </li>
      );
    },
    input({ type, checked }) {
      if (type !== "checkbox") return null;
      return (
        <input
          type="checkbox"
          checked={Boolean(checked)}
          disabled
          readOnly
          className="mr-1.5 h-3.5 w-3.5 translate-y-[1px] accent-primary"
        />
      );
    },
    h1({ children, node }) {
      return (
        <h1
          data-line={line(node)}
          className="mb-2 mt-5 text-[1.0625rem] font-semibold leading-snug tracking-tight first:mt-0"
        >
          {children}
        </h1>
      );
    },
    h2({ children, node }) {
      return (
        <h2
          data-line={line(node)}
          className="mb-1.5 mt-4 text-[0.95rem] font-semibold leading-snug tracking-tight first:mt-0"
        >
          {children}
        </h2>
      );
    },
    h3({ children, node }) {
      return (
        <h3
          data-line={line(node)}
          className="mb-1 mt-3 text-sm font-semibold leading-snug first:mt-0"
        >
          {children}
        </h3>
      );
    },
    h4({ children, node }) {
      return (
        <h4
          data-line={line(node)}
          className="mb-1 mt-2.5 text-sm font-medium leading-snug first:mt-0"
        >
          {children}
        </h4>
      );
    },
    blockquote({ children, node }) {
      return (
        <blockquote
          data-line={line(node)}
          className="my-3 rounded-r-lg border-l-2 border-primary/50 bg-primary/5 py-1 pl-3 pr-2 text-muted-foreground"
        >
          {children}
        </blockquote>
      );
    },
    hr({ node }) {
      return <hr data-line={line(node)} className="my-4 border-border/70" />;
    },
    table({ children, node }) {
      return (
        <div
          data-line={line(node)}
          className="my-3 overflow-hidden rounded-lg border border-border/80"
        >
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-[13px]">{children}</table>
          </div>
        </div>
      );
    },
    tr({ children }) {
      return <tr className="even:bg-muted/20">{children}</tr>;
    },
    th({ children, node }) {
      return (
        <th
          data-line={line(node)}
          className="border-b border-border bg-muted/60 px-2.5 py-1.5 text-left font-medium text-foreground"
        >
          {children}
        </th>
      );
    },
    td({ children, node }) {
      return (
        <td
          data-line={line(node)}
          className="border-b border-border/60 px-2.5 py-1.5 align-top"
        >
          {children}
        </td>
      );
    },
  };
}

const REMARK_PLUGINS = [remarkGfm];

type BlockKind =
  | "fence"
  | "list"
  | "table"
  | "quote"
  | "indented"
  | "heading"
  | "hr"
  | "paragraph";

interface MarkdownBlockSpan {
  text: string;
  /** Number of source lines before this block; added to block-local positions. */
  lineOffset: number;
}

interface Fence {
  char: string;
  length: number;
}

function matchFenceOpen(line: string): Fence | null {
  const match = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
  if (!match) return null;
  // CommonMark: a backtick fence's info string may not contain backticks.
  if (match[1][0] === "`" && match[2].includes("`")) return null;
  return { char: match[1][0], length: match[1].length };
}

function isFenceClose(line: string, fence: Fence): boolean {
  const match = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(line);
  return (
    match !== null &&
    match[1][0] === fence.char &&
    match[1].length >= fence.length
  );
}

function classifyLine(line: string): BlockKind {
  if (/^ {0,3}>/.test(line)) return "quote";
  if (/^ {0,3}(?:(?:\*[ \t]*){3,}|(?:-[ \t]*){3,}|(?:_[ \t]*){3,})$/.test(line)) {
    return "hr";
  }
  if (/^ {0,3}(?:[-+*]|\d{1,9}[.)])(?:[ \t]+|$)/.test(line)) return "list";
  if (/^ {0,3}#{1,6}(?:[ \t]+|$)/.test(line)) return "heading";
  if (/^(?: {4}|\t)/.test(line)) return "indented";
  if (line.includes("|")) return "table";
  return "paragraph";
}

const CONTINUABLE_KINDS: ReadonlySet<BlockKind> = new Set<BlockKind>([
  "list",
  "table",
  "quote",
  "indented",
]);

const SETEXT_UNDERLINE = /^ {0,3}(?:=+|-+)[ \t]*$/;
/** Link reference and footnote definitions are resolved document-wide. */
const REFERENCE_DEFINITION = /^ {0,3}\[[^\]\n]+\]:[ \t]*\S/m;

function shouldMergeBlock(
  previous: BlockKind | null,
  next: BlockKind,
  nextLine: string,
  hasBlank: boolean,
): boolean {
  if (previous === null) return false;
  if (previous === "list" && next === "indented") return true;
  if (previous === "list" && next === "paragraph") {
    // A non-indented line right after a list item continues that item; after
    // a blank line only an indented paragraph continues it.
    return !hasBlank || /^ {2,}/.test(nextLine);
  }
  if (previous === "quote" && next === "paragraph") {
    // Lazy continuation of a blockquote paragraph.
    return !hasBlank;
  }
  if (previous === "paragraph" && !hasBlank) {
    // Consecutive plain lines form one paragraph; an indented line without a
    // blank line is a paragraph continuation, not an indented code block; a
    // `---`/`===` line directly under a paragraph is a Setext heading underline.
    if (next === "paragraph" || next === "indented") return true;
    if (SETEXT_UNDERLINE.test(nextLine)) return true;
  }
  return previous === next && CONTINUABLE_KINDS.has(previous);
}

/**
 * Split Markdown into top-level blocks at blank lines. Blank lines inside
 * fenced code blocks never split. Consecutive list items / table rows /
 * blockquote lines / indented code lines stay in one block even when separated
 * by blank lines; merging is conservative (it preserves the original text, so
 * rendering stays identical to parsing the whole document). Appending new
 * top-level blocks leaves earlier block strings unchanged; only a trailing
 * block of the same continuable kind keeps growing as it receives more lines.
 */
function splitMarkdownSpans(input: string): MarkdownBlockSpan[] {
  // Reference and footnote definitions resolve across the whole document;
  // splitting them from their uses would break the links, so render the
  // document as one block in that case.
  if (REFERENCE_DEFINITION.test(input)) {
    return input.trim() ? [{ text: input, lineOffset: 0 }] : [];
  }
  const lines = input.replace(/\r\n?/g, "\n").split("\n");
  const spans: MarkdownBlockSpan[] = [];
  let current: string[] = [];
  let currentOffset = 0;
  let currentKind: BlockKind | null = null;
  let fence: Fence | null = null;
  let pendingBlank: string[] = [];

  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    if (fence) {
      current.push(line);
      if (isFenceClose(line, fence)) fence = null;
      continue;
    }
    if (/^\s*$/.test(line)) {
      if (current.length > 0) pendingBlank.push(line);
      continue;
    }
    const openFence = matchFenceOpen(line);
    const kind: BlockKind = openFence ? "fence" : classifyLine(line);
    const hasBlank = pendingBlank.length > 0;
    if (current.length === 0) {
      current = [line];
      currentOffset = index;
      currentKind = kind;
    } else if (shouldMergeBlock(currentKind, kind, line, hasBlank)) {
      current.push(...pendingBlank, line);
    } else {
      spans.push({ text: current.join("\n"), lineOffset: currentOffset });
      current = [line];
      currentOffset = index;
      currentKind = kind;
    }
    pendingBlank = [];
    if (openFence) fence = openFence;
  }
  if (current.length > 0) {
    spans.push({ text: current.join("\n"), lineOffset: currentOffset });
  }
  return spans;
}

/**
 * Split Markdown text into top-level blocks at blank lines without breaking
 * fenced code blocks or continuous list/table/blockquote/indented-code blocks.
 */
export function splitMarkdownBlocks(text: string): string[] {
  return splitMarkdownSpans(text).map((span) => span.text);
}

export const MarkdownBlock = memo(function MarkdownBlock({
  text,
  lineOffset = 0,
}: {
  text: string;
  lineOffset?: number;
}) {
  const blockComponents = useMemo(
    () => createComponents(lineOffset),
    [lineOffset],
  );
  return (
    <ReactMarkdown
      remarkPlugins={REMARK_PLUGINS}
      urlTransform={safeUrlTransform}
      components={blockComponents}
    >
      {text}
    </ReactMarkdown>
  );
});

function MarkdownMessageComponent({ text }: { text: string }) {
  const blocks = useMemo(() => splitMarkdownSpans(text), [text]);
  return (
    <div className="markdown-body text-sm">
      {blocks.map((block, index) => (
        <MarkdownBlock
          key={index}
          text={block.text}
          lineOffset={block.lineOffset}
        />
      ))}
    </div>
  );
}

export const MarkdownMessage = memo(MarkdownMessageComponent);
