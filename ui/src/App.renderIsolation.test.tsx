import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Profiler, type ComponentProps, createElement } from "react";
import type { SessionInfo } from "@agentclientprotocol/sdk/unstable";
import App from "./App";
import type { TranscriptItem } from "./acp/transcript";
import { setFeatureEnabled } from "./features";
import { useAppStore } from "./state/store";

const sessionListSpy = vi.hoisted(() => ({
  commits: 0,
  props: [] as Array<Record<string, unknown>>,
}));

// Keep rendering the real SessionList, but record every props object App hands
// it. The wrapper itself is not memoized: a new entry per invocation means App
// actually rendered. Referential stability is asserted per prop below.
vi.mock("./components/SessionList", async (importOriginal) => {
  const actual =
    await importOriginal<typeof import("./components/SessionList")>();
  return {
    ...actual,
    SessionList: (props: ComponentProps<typeof actual.SessionList>) => {
      sessionListSpy.commits += 1;
      sessionListSpy.props.push(props as unknown as Record<string, unknown>);
      return createElement(actual.SessionList, props);
    },
  };
});

// StatusBar subscribes to `items` itself; stub it so the App Profiler only
// observes commits that the App component or its session list caused.
vi.mock("./components/StatusBar", () => ({
  StatusBar: () => null,
}));

const PROJECT = { id: "p1", name: "Proj", path: "C:\\work\\proj" };
const SESSION: SessionInfo = {
  sessionId: "s1",
  cwd: PROJECT.path,
  title: "Alpha",
  updatedAt: "2026-12-28T00:00:00.000Z",
};

interface MountOptions {
  currentId?: string | null;
  items?: TranscriptItem[];
  terminalBackend?: boolean;
}

function mountApp(options: MountOptions = {}) {
  cleanup();
  window.localStorage.clear();
  window.localStorage.setItem(
    "siduo.projects",
    JSON.stringify({ version: 1, value: [PROJECT] }),
  );
  window.localStorage.setItem(
    "siduo.archivedWorkspaces",
    JSON.stringify({ version: 1, value: [] }),
  );
  setFeatureEnabled("TerminalBackend", options.terminalBackend ?? false);
  sessionListSpy.commits = 0;
  sessionListSpy.props.length = 0;
  useAppStore.setState({
    workspaceScope: "local",
    workspace: PROJECT.path,
    sessions: [SESSION],
    currentId: options.currentId ?? null,
    items: options.items ?? [],
    status: "connecting",
    running: [],
    readOnly: false,
    queued: 0,
    usage: null,
    usageBySession: {},
    notice: null,
    error: null,
    attention: [],
    permission: null,
    elicitation: null,
    oauth: null,
    handoff: null,
    continuation: null,
    sideChat: null,
    backendStatus: null,
    init: async () => {},
  });
  const renders: number[] = [];
  const view = render(
    <Profiler
      id="app"
      onRender={() => {
        renders.push(1);
      }}
    >
      <App />
    </Profiler>,
  );
  return { renders, view };
}

describe("App render isolation (FR-009 / AC-012)", () => {
  beforeEach(() => {
    Object.defineProperty(window, "innerWidth", {
      configurable: true,
      writable: true,
      value: 500,
    });
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      configurable: true,
      value: vi.fn().mockImplementation((query: string) => ({
        matches: query.includes("min-width: 800px"),
        media: query,
        onchange: null,
        addEventListener: () => {},
        removeEventListener: () => {},
        addListener: () => {},
        removeListener: () => {},
        dispatchEvent: () => false,
      })),
    });
  });

  afterEach(() => {
    cleanup();
    setFeatureEnabled("TerminalBackend", false);
    vi.restoreAllMocks();
  });

  it("does not re-render App when only streamed items are appended", async () => {
    const { renders } = mountApp();
    fireEvent.click(screen.getByRole("button", { name: /打开左侧栏/ }));
    await act(async () => {});
    expect(screen.getByText("Alpha")).toBeInTheDocument();

    const appRenders = renders.length;
    const listCommits = sessionListSpy.commits;
    act(() => {
      useAppStore.setState({
        items: [{ kind: "assistant", id: "a1", text: "流式片段" }],
      });
    });

    expect(renders.length).toBe(appRenders);
    expect(sessionListSpy.commits).toBe(listCommits);
  });

  it("keeps SessionList props referentially stable across unrelated App re-renders", async () => {
    const { renders } = mountApp();
    fireEvent.click(screen.getByRole("button", { name: /打开左侧栏/ }));
    await act(async () => {});
    expect(sessionListSpy.commits).toBeGreaterThan(0);

    const appRenders = renders.length;
    const previous = sessionListSpy.props[sessionListSpy.props.length - 1];
    await act(async () => {
      useAppStore.setState({ usage: { used: 1, size: 100 } });
    });

    expect(renders.length).toBeGreaterThan(appRenders);
    const next = sessionListSpy.props[sessionListSpy.props.length - 1];
    expect(next).not.toBe(previous);
    expect(Object.keys(next).sort()).toEqual(Object.keys(previous).sort());
    for (const key of Object.keys(previous)) {
      expect(next[key], `prop ${key} must keep its identity`).toBe(
        previous[key],
      );
    }
  });

  it("reads the latest items when the terminal continuation command runs", async () => {
    mountApp({
      currentId: SESSION.sessionId,
      items: [{ kind: "user", id: "u1", text: "旧消息" }],
      terminalBackend: true,
    });
    await act(async () => {});

    act(() => {
      useAppStore.setState({
        items: [
          ...useAppStore.getState().items,
          { kind: "user", id: "u2", text: "最新消息" },
        ],
      });
    });

    fireEvent.click(screen.getByRole("button", { name: "添加" }));
    fireEvent.click(
      screen.getByRole("button", { name: /在终端中继续（有损）/ }),
    );

    const continuation = useAppStore.getState().continuation;
    expect(continuation).not.toBeNull();
    expect(continuation?.seed.text).toContain("旧消息");
    expect(continuation?.seed.text).toContain("最新消息");
  });
});
