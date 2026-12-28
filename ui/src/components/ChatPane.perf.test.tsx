/**
 * Long-session rendering baseline for ChatPane (C4).
 *
 * This file is a benchmark, not a regular regression test: it is skipped in
 * the default `vitest run` and only runs with `--mode perf` (see
 * `npm --prefix ui run test:perf`). It logs JSON rows on stdout so the measured
 * numbers can be copied into docs/evaluation. Assertions only check structural
 * invariants (memoization / block cache / DOM reuse) — never wall-clock bounds.
 */
import { describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";
import { ShortcutProvider } from "../shortcuts/ShortcutProvider";
import type { TranscriptItem } from "../acp/transcript";

const { parseCalls, bubbleRenders, toolRenders } = vi.hoisted(() => ({
  parseCalls: [] as string[],
  bubbleRenders: [] as string[],
  toolRenders: [] as string[],
}));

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

// Count actual renders of the memoized children. The wrapper itself is
// memoized with the same default shallow comparison as MessageBubble /
// ToolCallCard, so a wrapper render means the real component rendered too.
vi.mock("./MessageBubble", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./MessageBubble")>();
  const React = await import("react");
  const Actual = actual.MessageBubble;
  const Wrapped = React.memo(function Wrapped(
    props: Parameters<typeof Actual>[0],
  ) {
    bubbleRenders.push(props.item.id);
    return React.createElement(Actual, props);
  });
  return { ...actual, MessageBubble: Wrapped };
});

vi.mock("./ToolCallCard", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./ToolCallCard")>();
  const React = await import("react");
  const Actual = actual.ToolCallCard;
  const Wrapped = React.memo(function Wrapped(
    props: Parameters<typeof Actual>[0],
  ) {
    toolRenders.push(props.itemId ?? "?");
    return React.createElement(Actual, props);
  });
  return { ...actual, ToolCallCard: Wrapped };
});

import { ChatPane } from "./ChatPane";
import { splitMarkdownBlocks } from "./MarkdownMessage";

const RUN_PERF = import.meta.env.MODE === "perf";
const perfEnv = import.meta.env as Record<string, string | undefined>;
const SIZES = (perfEnv.VITE_PERF_SIZES ?? "200,1000,2000")
  .split(",")
  .map((value) => Number(value.trim()))
  .filter((value) => Number.isFinite(value) && value > 0);
const STREAM_UPDATES = Number(perfEnv.VITE_PERF_STREAM_UPDATES ?? "20");
const REPEATS = Number(perfEnv.VITE_PERF_REPEATS ?? "3");

const MARKER = /\[M(\d+)\]/;
const noop = () => {};

function round(value: number): number {
  return Number(value.toFixed(2));
}

function median(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)];
}

function assistantText(index: number): string {
  return [
    `## 回复 [M${index}]`,
    `[M${index}] 这是第 ${index} 条助手回复的说明段落，包含 **加粗**、\`inline-code\` 与 [链接](https://example.com/${index})。`,
    `- [M${index}] 要点 A-${index}\n- 要点 B-${index}\n- 要点 C-${index}`,
    `> [M${index}] 引用 ${index}`,
    `[M${index}] 代码片段：\n\n\`\`\`text\nconst value = ${index};\nconsole.log(value);\n\`\`\``,
    `结尾段落 [M${index}]：用于流式追加的正文内容。`,
  ].join("\n\n");
}

function buildItems(count: number): TranscriptItem[] {
  const items: TranscriptItem[] = [];
  for (let index = 0; index < count; index += 1) {
    // The final item is always an assistant message so the streaming phase
    // can grow it in place.
    const role =
      index === count - 1
        ? "assistant"
        : (["user", "tool", "assistant"] as const)[index % 3];
    if (role === "user") {
      items.push({
        kind: "user",
        id: `user-${index}`,
        text: `问题 ${index}：请解释第 ${index} 个模块的职责，并给出简短示例。`,
      });
    } else if (role === "tool") {
      items.push({
        kind: "tool",
        id: `tool-${index}`,
        toolCallId: `call-${index}`,
        title: `read_file src/module-${index}.ts`,
        status: "completed",
        toolName: "read_file",
        output: `已读取 src/module-${index}.ts（42 行）`,
      });
    } else {
      items.push({
        kind: "assistant",
        id: `assistant-${index}`,
        text: assistantText(index),
      });
    }
  }
  return items;
}

function pane(items: TranscriptItem[], streaming: boolean) {
  return (
    <ShortcutProvider commands={[]}>
      <ChatPane
        items={items}
        streaming={streaming}
        onSend={noop}
        onCancel={noop}
      />
    </ShortcutProvider>
  );
}

function countMarkers(texts: string[], lastIndex: number): {
  parsedMessages: number[];
  oldMessageParses: number;
} {
  const ids: number[] = [];
  let oldMessageParses = 0;
  for (const text of texts) {
    const match = MARKER.exec(text);
    if (!match) continue;
    const index = Number(match[1]);
    ids.push(index);
    if (index !== lastIndex) oldMessageParses += 1;
  }
  return { parsedMessages: ids, oldMessageParses };
}

interface Sample {
  mountMs: number;
  streamMeanMs: number;
  streamMaxMs: number;
  appendNewMs: number;
}

function measureOnce(
  size: number,
  items: TranscriptItem[],
  expectedBlocks: number,
): { sample: Sample; counts: Record<string, unknown> } {
  const lastIndex = size - 1;
  const lastId = `assistant-${lastIndex}`;
  const lastItem = items[lastIndex];
  const assistantCount = items.filter((item) => item.kind === "assistant").length;
  const userCount = items.filter((item) => item.kind === "user").length;
  const toolCount = items.filter((item) => item.kind === "tool").length;

  parseCalls.length = 0;
  bubbleRenders.length = 0;
  toolRenders.length = 0;

  const mountStart = performance.now();
  const view = render(pane(items, false));
  const mountMs = performance.now() - mountStart;

  const domNodes = view.container.querySelectorAll("*").length;
  const messageList = view.container.querySelector(
    '[data-testid="message-list"]',
  );
  const messageListNodes = messageList
    ? messageList.querySelectorAll("*").length
    : 0;
  const mountParseCalls = parseCalls.length;
  expect(mountParseCalls).toBe(expectedBlocks);
  expect(bubbleRenders.length).toBe(userCount + assistantCount);
  expect(toolRenders.length).toBe(toolCount);

  // Keep an old assistant message's DOM node to prove the subtree is reused.
  const oldNode = view.container.querySelector('[data-item-id="assistant-2"]');
  expect(oldNode).not.toBeNull();

  // --- Streaming phase: append chunks to the final assistant message. ---
  parseCalls.length = 0;
  bubbleRenders.length = 0;
  toolRenders.length = 0;

  let current = items;
  const lastText = lastItem.kind === "assistant" ? (lastItem.text ?? "") : "";
  const updateTimes: number[] = [];
  const parsePerUpdate: number[] = [];
  let streamedText = lastText;
  for (let step = 0; step < STREAM_UPDATES; step += 1) {
    streamedText += ` 追加片段${step}`;
    const previousLast = current[
      current.length - 1
    ] as Extract<TranscriptItem, { kind: "assistant" }>;
    current = [...current.slice(0, -1), { ...previousLast, text: streamedText }];
    const beforeParse = parseCalls.length;
    const start = performance.now();
    view.rerender(pane(current, true));
    updateTimes.push(performance.now() - start);
    parsePerUpdate.push(parseCalls.length - beforeParse);
  }
  expect(streamedText).not.toBe(lastText);

  const streamOld = countMarkers(parseCalls, lastIndex);
  const streamBubbleIds = [...new Set(bubbleRenders)];
  const streamBubbleRenderCount = bubbleRenders.length;
  const streamToolRenderCount = toolRenders.length;
  const streamTotalMs = updateTimes.reduce((sum, value) => sum + value, 0);
  const oldNodeAfter = view.container.querySelector(
    '[data-item-id="assistant-2"]',
  );

  // The only renders/parses during streaming must belong to the last
  // message; old bubbles and tool cards must be skipped by memo, and only
  // the growing tail block may be re-parsed.
  expect(streamOld.oldMessageParses).toBe(0);
  expect(streamBubbleIds).toEqual([lastId]);
  expect(streamToolRenderCount).toBe(0);
  expect(parsePerUpdate.every((count) => count === 1)).toBe(true);
  expect(oldNodeAfter).toBe(oldNode);

  // --- Append phase: a brand new assistant message with blocks. ---
  parseCalls.length = 0;
  bubbleRenders.length = 0;
  toolRenders.length = 0;
  const newIndex = size;
  const newItem: TranscriptItem = {
    kind: "assistant",
    id: `assistant-${newIndex}`,
    text: assistantText(newIndex),
  };
  const newBlocks = splitMarkdownBlocks(newItem.text ?? "").length;
  const appendStart = performance.now();
  view.rerender(pane([...current, newItem], true));
  const appendNewMs = performance.now() - appendStart;
  const appendOld = countMarkers(parseCalls, newIndex);
  expect(appendOld.oldMessageParses).toBe(0);
  expect(parseCalls.length).toBe(newBlocks);
  expect([...new Set(bubbleRenders)]).toEqual([newItem.id]);
  expect(toolRenders.length).toBe(0);

  cleanup();
  return {
    sample: {
      mountMs,
      streamMeanMs: streamTotalMs / STREAM_UPDATES,
      streamMaxMs: Math.max(...updateTimes),
      appendNewMs,
    },
    counts: {
      userItems: userCount,
      assistantItems: assistantCount,
      toolItems: toolCount,
      domNodes,
      messageListNodes,
      mountParseCalls,
      expectedBlocks,
      streamUpdates: STREAM_UPDATES,
      streamParseCallsPerUpdate: parsePerUpdate.join(","),
      streamBubbleRenders: streamBubbleRenderCount,
      streamRenderIds: streamBubbleIds.join(","),
      streamToolRenders: streamToolRenderCount,
      appendNewParses: parseCalls.length,
      appendNewBubbleRenders: bubbleRenders.length,
      appendNewToolRenders: toolRenders.length,
      oldDomNodeReused: oldNodeAfter === oldNode,
    },
  };
}

describe.skipIf(!RUN_PERF)("ChatPane long-session baseline", () => {
  for (const size of SIZES) {
    it(`measures N=${size} items (median of ${REPEATS})`, () => {
      const items = buildItems(size);
      const expectedBlocks = items.reduce(
        (total, item) =>
          item.kind === "assistant"
            ? total + splitMarkdownBlocks(item.text ?? "").length
            : total,
        0,
      );

      const samples: Sample[] = [];
      let counts: Record<string, unknown> = {};
      for (let repeat = 0; repeat < Math.max(1, REPEATS); repeat += 1) {
        const result = measureOnce(size, items, expectedBlocks);
        samples.push(result.sample);
        counts = result.counts;
      }

      const row = {
        items: size,
        reps: samples.length,
        ...counts,
        mountMs: round(median(samples.map((s) => s.mountMs))),
        mountMsRuns: samples.map((s) => round(s.mountMs)).join(","),
        streamMeanMs: round(median(samples.map((s) => s.streamMeanMs))),
        streamMeanMsRuns: samples
          .map((s) => round(s.streamMeanMs))
          .join(","),
        streamMaxMs: round(median(samples.map((s) => s.streamMaxMs))),
        appendNewMs: round(median(samples.map((s) => s.appendNewMs))),
      };
      console.log(`PERF_ROW ${JSON.stringify(row)}`);
      // The 2000-item run is intentionally CPU-heavy (3 repetitions); keep it
      // out of the default vitest timeout instead of tuning the global one.
    }, 120_000);
  }
});
