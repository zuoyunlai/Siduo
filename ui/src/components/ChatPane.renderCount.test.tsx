import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";
import type { TranscriptItem } from "../acp/transcript";
import { ShortcutProvider } from "../shortcuts/ShortcutProvider";

const { composerRenders, bubbleRenders, toolRenders } = vi.hoisted(() => ({
  composerRenders: { count: 0 },
  bubbleRenders: [] as string[],
  toolRenders: [] as string[],
}));

// Stub the heavy children with memoized wrappers that count real renders, the
// same way the production components are memoized.
vi.mock("./Composer", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./Composer")>();
  const React = await import("react");
  const Stub = React.memo(function ComposerStub() {
    composerRenders.count += 1;
    return React.createElement("div", { "data-testid": "composer-stub" });
  });
  return { ...actual, Composer: Stub };
});

vi.mock("./MessageBubble", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./MessageBubble")>();
  const React = await import("react");
  const Stub = React.memo(function BubbleStub(props: {
    item: TranscriptItem;
  }) {
    bubbleRenders.push(props.item.id);
    return React.createElement("div", {
      "data-item-id": props.item.id,
    });
  });
  return { ...actual, MessageBubble: Stub };
});

vi.mock("./ToolCallCard", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./ToolCallCard")>();
  const React = await import("react");
  const Stub = React.memo(function ToolStub(props: { itemId?: string }) {
    toolRenders.push(props.itemId ?? "?");
    return React.createElement("div", {
      "data-item-id": props.itemId,
    });
  });
  return { ...actual, ToolCallCard: Stub };
});

import { ChatPane } from "./ChatPane";

const noop = () => {};

function buildItems(lastText: string): TranscriptItem[] {
  return [
    { kind: "user", id: "user-1", text: "问题" },
    { kind: "assistant", id: "assistant-1", text: "旧回答" },
    {
      kind: "tool",
      id: "tool-1",
      toolCallId: "t1",
      title: "shell",
      status: "completed",
      output: "ok",
    },
    { kind: "user", id: "user-2", text: "第二个问题" },
    { kind: "assistant", id: "assistant-2", text: lastText },
  ];
}

function pane(items: TranscriptItem[]) {
  return (
    <ShortcutProvider commands={[]}>
      <ChatPane
        items={items}
        streaming
        onSend={noop}
        onCancel={noop}
      />
    </ShortcutProvider>
  );
}

describe("ChatPane render isolation during streaming", () => {
  afterEach(() => {
    cleanup();
    composerRenders.count = 0;
    bubbleRenders.length = 0;
    toolRenders.length = 0;
  });

  it("does not re-render Composer or old bubbles when the last assistant item grows", () => {
    const base = buildItems("回答");
    const view = render(pane(base));

    expect(composerRenders.count).toBe(1);
    expect(bubbleRenders).toEqual([
      "user-1",
      "assistant-1",
      "user-2",
      "assistant-2",
    ]);
    expect(toolRenders).toEqual(["tool-1"]);

    composerRenders.count = 0;
    bubbleRenders.length = 0;
    toolRenders.length = 0;

    // Streaming chunk: a new items array with only the last item replaced.
    const streamed: TranscriptItem[] = [
      ...base.slice(0, -1),
      {
        ...(base[base.length - 1] as Extract<TranscriptItem, { kind: "assistant" }>),
        text: "回答 追加",
      },
    ];
    view.rerender(pane(streamed));

    expect(composerRenders.count).toBe(0);
    expect(bubbleRenders).toEqual(["assistant-2"]);
    expect(toolRenders).toEqual([]);

    composerRenders.count = 0;
    bubbleRenders.length = 0;
    toolRenders.length = 0;

    // A new assistant item at the tail: still no Composer re-render because
    // draft/history/lastMessage props did not change.
    const appended: TranscriptItem[] = [
      ...streamed,
      { kind: "assistant", id: "assistant-3", text: "新回答" },
    ];
    view.rerender(pane(appended));

    expect(composerRenders.count).toBe(0);
    expect(bubbleRenders).toEqual(["assistant-3"]);
    expect(toolRenders).toEqual([]);

    composerRenders.count = 0;
    bubbleRenders.length = 0;

    // A new user message changes the history/lastMessage props, so Composer
    // must render again — memoization must never freeze stale props.
    const withUser: TranscriptItem[] = [
      ...appended,
      { kind: "user", id: "user-3", text: "新的问题" },
    ];
    view.rerender(pane(withUser));

    expect(composerRenders.count).toBe(1);
    expect(bubbleRenders).toEqual(["user-3"]);
  });
});
