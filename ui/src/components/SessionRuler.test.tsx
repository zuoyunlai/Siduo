import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Profiler } from "react";
import { SessionRuler } from "./SessionRuler";

interface Harness {
  list: HTMLDivElement;
  content: HTMLDivElement;
  scrollIntoViews: ReturnType<typeof vi.fn>[];
}

function buildHarness(options: {
  count: number;
  itemHeight?: number;
  viewport?: number;
  firstId?: string;
}): Harness {
  const itemHeight = options.itemHeight ?? 40;
  const viewport = options.viewport ?? 200;
  const list = document.createElement("div");
  const content = document.createElement("div");
  const scrollIntoViews: ReturnType<typeof vi.fn>[] = [];
  for (let index = 0; index < options.count; index += 1) {
    const element = document.createElement("div");
    element.setAttribute(
      "data-item-id",
      options.firstId ? `${options.firstId}-${index}` : `m-${index}`,
    );
    element.setAttribute(
      "data-item-kind",
      index % 3 === 0 ? "user" : "assistant",
    );
    element.textContent = `第 ${index + 1} 条消息的正文摘要`;
    const spy = vi.fn();
    element.scrollIntoView = spy as unknown as HTMLElement["scrollIntoView"];
    scrollIntoViews.push(spy);
    content.appendChild(element);
  }
  list.appendChild(content);
  document.body.appendChild(list);
  Object.defineProperty(list, "scrollHeight", {
    configurable: true,
    get: () => options.count * itemHeight,
  });
  Object.defineProperty(list, "clientHeight", {
    configurable: true,
    get: () => viewport,
  });
  Array.from(content.children).forEach((child, index) => {
    Object.defineProperty(child, "offsetTop", {
      configurable: true,
      get: () => index * itemHeight,
    });
  });
  return { list, content, scrollIntoViews };
}

function renderRuler(harness: Harness, measureKey: string) {
  return render(
    <SessionRuler
      listRef={{ current: harness.list }}
      contentRef={{ current: harness.content }}
      measureKey={measureKey}
    />,
  );
}

function ticksOf(): HTMLElement[] {
  return Array.from(
    screen.getByTestId("session-ruler").querySelectorAll("button[aria-hidden]"),
  );
}

describe("SessionRuler", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  it("renders nothing when the conversation does not scroll", () => {
    const harness = buildHarness({ count: 3, viewport: 400 });
    renderRuler(harness, "3:m-0");

    expect(screen.queryByTestId("session-ruler")).toBeNull();
  });

  it("renders one tick per message and highlights user messages", () => {
    const harness = buildHarness({ count: 6 });
    renderRuler(harness, "6:m-0");

    const ticks = ticksOf();
    expect(ticks).toHaveLength(6);
    const strong = ticks.filter((tick) =>
      tick.className.includes("text-foreground"),
    );
    expect(strong).toHaveLength(2);
  });

  it("spaces the ticks evenly and keeps the node budget bounded", () => {
    const harness = buildHarness({ count: 400 });
    renderRuler(harness, "400:m-0");

    const ruler = screen.getByTestId("session-ruler");
    const ticks = ticksOf();
    expect(ticks.length).toBeLessThanOrEqual(150);
    expect(ruler.querySelectorAll("*").length).toBeLessThanOrEqual(153);

    const positions = ticks.map((tick) =>
      Number.parseFloat((tick.style.top ?? "0").replace("%", "")),
    );
    expect(positions).toHaveLength(ticks.length);
    const gaps = positions
      .slice(1)
      .map((value, index) => value - positions[index]);
    const first = gaps[0] ?? 0;
    // 9px pitch on a 200px column = 4.5% between neighbours.
    expect(first).toBeCloseTo(4.5, 1);
    for (const gap of gaps) {
      expect(Math.abs(gap - first)).toBeLessThan(0.01);
    }
    // The cluster is vertically centred, not pinned to the top/bottom edges.
    const center = (positions[0] + positions[positions.length - 1]) / 2;
    expect(center).toBeCloseTo(50, 0);
    expect(positions[0]).toBeGreaterThan(2);
    expect(positions[positions.length - 1]).toBeLessThan(98);
  });

  it("moves the position marker with the scroll position without re-rendering", () => {
    const harness = buildHarness({ count: 20, itemHeight: 40, viewport: 200 });
    const renders: number[] = [];
    render(
      <Profiler
        id="ruler"
        onRender={() => {
          renders.push(1);
        }}
      >
        <SessionRuler
          listRef={{ current: harness.list }}
          contentRef={{ current: harness.content }}
          measureKey="20:m-0"
        />
      </Profiler>,
    );
    const before = renders.length;

    harness.list.scrollTop = 200;
    fireEvent.scroll(harness.list);
    fireEvent.scroll(harness.list);

    const marker = screen
      .getByTestId("session-ruler")
      .querySelector("div.bg-foreground\\/80") as HTMLElement | null;
    // 14 centred ticks at 9px pitch; scrollTop 200 of 600 lands on the 5th one.
    expect(Number.parseFloat(marker?.style.top ?? "0")).toBeCloseTo(38.75, 1);
    expect(renders.length).toBe(before);
  });

  it("jumps to the message of the clicked tick", () => {
    const harness = buildHarness({ count: 6 });
    renderRuler(harness, "6:m-0");

    fireEvent.click(ticksOf()[3]);

    expect(harness.scrollIntoViews[3]).toHaveBeenCalled();
    expect(harness.scrollIntoViews[0]).not.toHaveBeenCalled();
  });

  it("shows a short summary when a tick is hovered", () => {
    const harness = buildHarness({ count: 6 });
    renderRuler(harness, "6:m-0");

    const tick = ticksOf()[1];
    expect(tick.style.width).toBe("12px");
    fireEvent.mouseEnter(tick);

    const tooltip = screen.getByRole("tooltip");
    expect(tooltip.textContent).toContain("助手回复");
    expect(tooltip.textContent).toContain("第 2 / 6 条");
    expect(tooltip.textContent).toContain("第 2 条消息的正文摘要");
    // The hovered tick stretches so the pointer keeps its target.
    expect(tick.style.width).toBe("22px");

    fireEvent.mouseLeave(tick);
    expect(screen.queryByRole("tooltip")).toBeNull();
    expect(tick.style.width).toBe("12px");
  });

  it("announces message ordinals rather than tick ordinals", () => {
    const harness = buildHarness({ count: 20 });
    renderRuler(harness, "20:m-0");
    const ruler = screen.getByRole("group", { name: "会话位置" });
    expect(ruler.querySelectorAll("button[aria-hidden]").length).toBeLessThan(20);
    expect(ruler.textContent).toContain("第 1 / 20 条");
  });

  it("does not put ticks on thinking blocks or tool calls", () => {
    const harness = buildHarness({ count: 6 });
    Array.from(harness.content.children).forEach((child, index) => {
      child.setAttribute(
        "data-item-kind",
        index === 1 ? "thought" : index === 2 ? "tool" : "assistant",
      );
    });
    renderRuler(harness, "6:m-0");

    const ticks = ticksOf();
    expect(ticks).toHaveLength(4);
    // Items 1 (thought) and 2 (tool) are skipped, so the second tick is item 3.
    fireEvent.click(ticks[1]);
    expect(harness.scrollIntoViews[3]).toHaveBeenCalled();
    expect(harness.scrollIntoViews[1]).not.toHaveBeenCalled();
  });

  it("moves between messages with the keyboard", () => {
    const harness = buildHarness({ count: 6 });
    renderRuler(harness, "6:m-0");

    const ruler = screen.getByRole("group", { name: "会话位置" });
    fireEvent.keyDown(ruler, { key: "ArrowDown" });
    expect(harness.scrollIntoViews[1]).toHaveBeenCalled();

    fireEvent.keyDown(ruler, { key: "ArrowUp" });
    expect(harness.scrollIntoViews[0]).toHaveBeenCalled();

    fireEvent.keyDown(ruler, { key: "End" });
    expect(harness.scrollIntoViews[5]).toHaveBeenCalled();

    fireEvent.keyDown(ruler, { key: "Home" });
    expect(harness.scrollIntoViews[0]).toHaveBeenCalled();
    expect(ruler.textContent).toContain("第 1 / 6 条");
  });

  it("re-aligns the ticks when the conversation changes", () => {
    const harness = buildHarness({ count: 4, viewport: 100 });
    const { rerender } = renderRuler(harness, "4:m-0");
    expect(ticksOf()).toHaveLength(4);

    harness.content.innerHTML = "";
    for (let index = 0; index < 3; index += 1) {
      const element = document.createElement("div");
      element.setAttribute("data-item-id", `next-${index}`);
      element.setAttribute("data-item-kind", "assistant");
      element.scrollIntoView = vi.fn() as unknown as HTMLElement["scrollIntoView"];
      harness.content.appendChild(element);
    }
    Object.defineProperty(harness.content.children[1], "offsetTop", {
      configurable: true,
      get: () => 40,
    });
    Object.defineProperty(harness.content.children[2], "offsetTop", {
      configurable: true,
      get: () => 80,
    });

    rerender(
      <SessionRuler
        listRef={{ current: harness.list }}
        contentRef={{ current: harness.content }}
        measureKey="3:next-0"
      />,
    );

    const ticks = ticksOf();
    expect(ticks).toHaveLength(3);
    fireEvent.click(ticks[1]);
    expect(
      harness.content.children[1].scrollIntoView as ReturnType<typeof vi.fn>,
    ).toHaveBeenCalled();
  });

  it("re-measures when the streaming content grows without adding items", async () => {
    let scrollHeight = 100;
    const harness = buildHarness({ count: 3, itemHeight: 40, viewport: 200 });
    Object.defineProperty(harness.list, "scrollHeight", {
      configurable: true,
      get: () => scrollHeight,
    });
    let observerCallback: ResizeObserverCallback | null = null;
    class FakeResizeObserver {
      constructor(callback: ResizeObserverCallback) {
        observerCallback = callback;
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    }
    vi.stubGlobal("ResizeObserver", FakeResizeObserver);

    renderRuler(harness, "3:m-0");
    expect(screen.queryByTestId("session-ruler")).toBeNull();

    scrollHeight = 1000;
    observerCallback!([], {} as ResizeObserver);
    await waitFor(() =>
      expect(screen.getByTestId("session-ruler")).toBeInTheDocument(),
    );
  });
});
