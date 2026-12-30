export interface MarkdownSplit {
  stable: string;
  tail: string;
}

interface Fence {
  char: string;
  length: number;
}

function matchFenceOpen(line: string): Fence | null {
  const match = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
  if (!match) return null;
  // CommonMark: a backtick fence's info string may not contain backticks, so
  // such a line is inline code / text rather than a fence opener.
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

/**
 * Split at the last blank line that is not inside a fenced code block.
 *
 * The fence tracker follows CommonMark's character/length rules and the line
 * scanner handles both LF and CRLF so a code block containing fence-like lines
 * (for example ```` ```markdown ```` inside a longer fence) is never cut in half.
 */
export function splitStableMarkdown(text: string): MarkdownSplit {
  let fence: Fence | null = null;
  let lastBoundary = -1;
  let sawContent = false;
  let lineStart = 0;
  while (lineStart < text.length) {
    const newline = text.indexOf("\n", lineStart);
    const lineEnd = newline === -1 ? text.length : newline;
    let line = text.slice(lineStart, lineEnd);
    if (line.endsWith("\r")) line = line.slice(0, -1);
    const nextStart = newline === -1 ? text.length : newline + 1;
    if (fence) {
      if (isFenceClose(line, fence)) fence = null;
    } else {
      const open = matchFenceOpen(line);
      if (open) {
        fence = open;
        sawContent = true;
      } else if (/^\s*$/.test(line)) {
        if (sawContent) lastBoundary = nextStart;
      } else {
        sawContent = true;
      }
    }
    lineStart = nextStart;
  }
  if (lastBoundary > 0) {
    return {
      stable: text.slice(0, lastBoundary),
      tail: text.slice(lastBoundary),
    };
  }
  return { stable: "", tail: text };
}
