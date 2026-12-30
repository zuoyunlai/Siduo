import {
  memo,
  useCallback,
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { useT } from "../i18n";

/** Upper bound of rendered ticks; a taller column never gets denser than this. */
const MAX_TICKS = 150;
/** Pitch between two ticks, in pixels: tight enough to read as one ruler. */
const TICK_PITCH_PX = 9;
/** The tick cluster gathers in the middle instead of spanning the column. */
const CLUSTER_RATIO = 0.22;
const MIN_CLUSTER_PX = 120;
const MAX_CLUSTER_PX = 320;
/** A conversation counts as scrollable only beyond this many pixels. */
const SCROLLABLE_EPSILON = 4;
/** How much of a message the hover summary shows. */
const EXCERPT_LENGTH = 90;
/**
 * Thinking blocks and tool calls are the execution process, not conversation
 * turns: they get no tick, so the ruler reads as the dialogue structure.
 */
const SKIPPED_KINDS = new Set(["thought", "tool"]);

interface RulerTick {
  id: string;
  /** Evenly spaced position on the strip, in percent. */
  pct: number;
  /** User messages get a stronger tick so turn boundaries stand out. */
  strong: boolean;
  kind: string;
  /** Ordinal of the message this tick points at. */
  messageIndex: number;
  /** How many messages carry a tick. */
  messageTotal: number;
}

interface HoverSummary {
  id: string;
  pct: number;
  label: string;
  excerpt: string;
  messageIndex: number;
  messageTotal: number;
}

export interface SessionRulerProps {
  /** The scrolling message list. */
  listRef: React.RefObject<HTMLDivElement | null>;
  /** The element that holds the transcript items. */
  contentRef: React.RefObject<HTMLDivElement | null>;
  /** Changes whenever the message set changes (count or first message id). */
  measureKey: string;
}

function clamp(value: number, min: number, max: number): number {
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

function SessionRulerComponent({
  listRef,
  contentRef,
  measureKey,
}: SessionRulerProps) {
  const t = useT();
  const [ticks, setTicks] = useState<RulerTick[]>([]);
  const [scrollable, setScrollable] = useState(false);
  const [hover, setHover] = useState<HoverSummary | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const markerRef = useRef<HTMLDivElement>(null);
  const ticksRef = useRef<RulerTick[]>([]);
  const activeIndexRef = useRef(0);

  /**
   * The position marker follows the viewport. It is moved by writing styles
   * directly: a scroll event must not re-render the chat list.
   */
  const syncMarker = useCallback(() => {
    const list = listRef.current;
    const marker = markerRef.current;
    if (!list || !marker) return;
    const current = ticksRef.current;
    if (current.length === 0) return;
    const max = list.scrollHeight - list.clientHeight;
    const ratio = max > 0 ? clamp(list.scrollTop / max, 0, 1) : 0;
    const index = clamp(
      Math.round(ratio * (current.length - 1)),
      0,
      current.length - 1,
    );
    activeIndexRef.current = index;
    marker.style.top = `${current[index].pct}%`;
  }, [listRef]);

  /**
   * Build the tick set: a compact, centred cluster of evenly spaced ticks
   * (fixed pitch), each pointing at the message that sits at the same relative
   * position. No per-message geometry is read, so this stays cheap on long
   * conversations and never has to be redone while streaming.
   */
  const measure = useCallback(() => {
    const list = listRef.current;
    const content = contentRef.current;
    if (!list || !content) return;
    const total = list.scrollHeight;
    const view = list.clientHeight;
    const isScrollable = total - view > SCROLLABLE_EPSILON;
    setScrollable(isScrollable);
    if (!isScrollable) {
      ticksRef.current = [];
      setTicks([]);
      return;
    }
    const children = Array.from(content.children).filter((child) =>
      child.hasAttribute("data-item-id"),
    );
    const tickable = children.filter(
      (child) =>
        !SKIPPED_KINDS.has(child.getAttribute("data-item-kind") ?? "message"),
    );
    const count = tickable.length;
    if (count === 0) {
      ticksRef.current = [];
      setTicks([]);
      return;
    }
    const span = clamp(
      view * CLUSTER_RATIO,
      MIN_CLUSTER_PX,
      MAX_CLUSTER_PX,
    );
    const wanted = clamp(
      Math.floor(span / TICK_PITCH_PX) + 1,
      Math.min(2, count),
      MAX_TICKS,
    );
    const tickCount = Math.min(wanted, count);
    const clusterHeight = (tickCount - 1) * TICK_PITCH_PX;
    const start = (view - clusterHeight) / 2;
    const next: RulerTick[] = [];
    for (let index = 0; index < tickCount; index += 1) {
      const messageIndex =
        tickCount === 1
          ? 0
          : Math.round((index * (count - 1)) / (tickCount - 1));
      const element = tickable[messageIndex] as HTMLElement;
      const id = element.getAttribute("data-item-id");
      if (!id) continue;
      next.push({
        id,
        pct: view > 0 ? ((start + index * TICK_PITCH_PX) / view) * 100 : 0,
        strong: element.getAttribute("data-item-kind") === "user",
        kind: element.getAttribute("data-item-kind") ?? "message",
        messageIndex: messageIndex + 1,
        messageTotal: count,
      });
    }
    ticksRef.current = next;
    setTicks(next);
  }, [contentRef, listRef]);

  useEffect(() => {
    measure();
    syncMarker();
  }, [measure, measureKey, syncMarker]);

  useEffect(() => {
    const content = contentRef.current;
    if (!content || typeof ResizeObserver === "undefined") return;
    // Streaming text grows the last item without changing the item count or
    // ids, so `measureKey` stays put; watch the content box instead.
    const observer = new ResizeObserver(() => {
      measure();
      syncMarker();
    });
    observer.observe(content);
    return () => observer.disconnect();
  }, [contentRef, measure, syncMarker]);

  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const onScroll = () => syncMarker();
    list.addEventListener("scroll", onScroll, { passive: true });
    onScroll();
    return () => list.removeEventListener("scroll", onScroll);
  }, [listRef, syncMarker]);

  useEffect(() => {
    const onResize = () => measure();
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [measure]);

  const jumpToTick = useCallback(
    (tick: RulerTick) => {
      const list = listRef.current;
      if (!list) return;
      const target = list.querySelector(`[data-item-id="${tick.id}"]`);
      target?.scrollIntoView?.({ block: "center" });
      syncMarker();
    },
    [listRef, syncMarker],
  );

  function kindLabel(kind: string): string {
    switch (kind) {
      case "user":
        return t("你的消息");
      case "assistant":
        return t("助手回复");
      case "tool":
        return t("工具调用");
      case "plan":
        return t("执行计划");
      case "thought":
        return t("思考过程");
      case "error":
        return t("错误消息");
      default:
        return t("消息");
    }
  }

  function handleTickEnter(tick: RulerTick) {
    const list = listRef.current;
    const element = list?.querySelector(`[data-item-id="${tick.id}"]`);
    const excerpt = (element?.textContent ?? "")
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, EXCERPT_LENGTH);
    setHover({
      id: tick.id,
      pct: tick.pct,
      label: kindLabel(tick.kind),
      excerpt,
      messageIndex: tick.messageIndex,
      messageTotal: tick.messageTotal,
    });
  }

  function handleTickLeave() {
    setHover(null);
  }

  function handleKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    const current = ticksRef.current;
    if (current.length === 0) return;
    const index = activeIndexRef.current;
    let target = index;
    switch (event.key) {
      case "ArrowDown":
      case "ArrowRight":
        target = Math.min(index + 1, current.length - 1);
        break;
      case "ArrowUp":
      case "ArrowLeft":
        target = Math.max(index - 1, 0);
        break;
      case "Home":
        target = 0;
        break;
      case "End":
        target = current.length - 1;
        break;
      default:
        return;
    }
    setActiveIndex(target);
    activeIndexRef.current = target;
    jumpToTick(current[target]);
    event.preventDefault();
  }

  if (!scrollable) return null;

  return (
    <div
      data-testid="session-ruler"
      role="group"
      aria-label={t("会话位置")}
      tabIndex={0}
      onKeyDown={handleKeyDown}
      className="absolute inset-y-0 left-0 z-10 w-4 select-none"
    >
      <span className="sr-only" aria-live="polite">
        {t("第 {current} / {total} 条", {
          current: ticks[activeIndex]?.messageIndex ?? activeIndex + 1,
          total: ticks[activeIndex]?.messageTotal ?? ticks.length,
        })}
      </span>
      {ticks.map((tick) => (
        <button
          key={tick.id}
          type="button"
          tabIndex={-1}
          aria-hidden="true"
          onClick={() => jumpToTick(tick)}
          onMouseEnter={() => handleTickEnter(tick)}
          onMouseLeave={handleTickLeave}
          style={{
            top: `${tick.pct}%`,
            width: hover?.id === tick.id ? 22 : 12,
            transition: "width 120ms ease-out",
            backgroundImage: "linear-gradient(currentColor, currentColor)",
            backgroundSize: "100% 1px",
            backgroundPosition: "center",
            backgroundRepeat: "no-repeat",
          }}
          className={`absolute left-0 h-2.5 -translate-y-1/2 bg-transparent p-0 ${
            tick.strong ? "text-foreground/70" : "text-muted-foreground/45"
          } hover:text-primary`}
        />
      ))}
      <div
        ref={markerRef}
        aria-hidden="true"
        style={{ top: "0%" }}
        className="absolute left-0 h-0.5 w-5 -translate-y-1/2 rounded-full bg-foreground/80"
      />
      {hover ? (
        <div
          role="tooltip"
          style={{
            top: `${hover.pct}%`,
            left: 24,
            width: "max-content",
            maxWidth: 320,
          }}
          className="pointer-events-none absolute z-20 -translate-y-1/2 rounded-md border border-border bg-popover px-2.5 py-2 text-xs text-popover-foreground shadow-[var(--shadow-popover)]"
        >
          <p className="font-medium">
            {hover.label} ·{" "}
            {t("第 {current} / {total} 条", {
              current: hover.messageIndex,
              total: hover.messageTotal,
            })}
          </p>
          {hover.excerpt ? (
            <p className="mt-1 text-muted-foreground">{hover.excerpt}</p>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

export const SessionRuler = memo(SessionRulerComponent);
