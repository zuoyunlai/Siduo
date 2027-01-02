import { describe, expect, it, vi } from "vitest";
import { act, renderHook } from "@testing-library/react";

import { useConnectionTest, useConnectionTestTable } from "./useConnectionTest";

describe("useConnectionTest", () => {
  it("tracks the phase and the outcome", async () => {
    const { result } = renderHook(() => useConnectionTest<string>());
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });

    let running: Promise<unknown> | undefined;
    act(() => {
      running = result.current.run(async () => {
        await gate;
        return "ok";
      });
    });
    expect(result.current.state).toEqual({ phase: "running" });

    await act(async () => {
      release();
      await running;
    });
    expect(result.current.state).toEqual({ phase: "done", value: "ok" });
  });

  it("turns a throw into a failed state", async () => {
    const { result } = renderHook(() => useConnectionTest<string>());

    await act(async () => {
      await result.current.run(async () => {
        throw new Error("connection refused");
      });
    });

    expect(result.current.state).toEqual({
      phase: "failed",
      message: "connection refused",
    });
  });

  it("clears the previous outcome before the next test", async () => {
    const { result } = renderHook(() => useConnectionTest<string>());

    await act(async () => {
      await result.current.run(async () => "first");
    });
    expect(result.current.state).toEqual({ phase: "done", value: "first" });

    let running: Promise<unknown> | undefined;
    act(() => {
      running = result.current.run(async () => "second");
    });
    expect(result.current.state).toEqual({ phase: "running" });

    await act(async () => {
      await running;
    });
    expect(result.current.state).toEqual({ phase: "done", value: "second" });
  });

  it("reports a failed test to the caller's error handler", async () => {
    const { result } = renderHook(() => useConnectionTest<string>());
    const onError = vi.fn();

    await act(async () => {
      await result.current.run(
        async () => {
          throw new Error("refused");
        },
        onError,
      );
    });

    expect(onError).toHaveBeenCalledTimes(1);
    expect(result.current.state).toEqual({
      phase: "failed",
      message: "refused",
    });
  });
});

describe("useConnectionTestTable", () => {
  it("keeps one state per target", async () => {
    const { result } = renderHook(() => useConnectionTestTable<string>());

    await act(async () => {
      await result.current.runTarget("a", async () => "ok");
    });
    await act(async () => {
      await result.current.runTarget("b", async () => "no");
    });

    expect(result.current.states.a).toEqual({ phase: "done", value: "ok" });
    expect(result.current.states.b).toEqual({ phase: "done", value: "no" });
  });

  it("marks a target as running while its test is in flight", async () => {
    const { result } = renderHook(() => useConnectionTestTable<string>());
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });

    let running: Promise<unknown> | undefined;
    act(() => {
      running = result.current.runTarget("a", async () => {
        await gate;
        return "ok";
      });
    });
    expect(result.current.states.a).toEqual({ phase: "running" });

    await act(async () => {
      release();
      await running;
    });
    expect(result.current.states.a).toEqual({ phase: "done", value: "ok" });
  });

  it("turns a throw into a failed state for that target", async () => {
    const { result } = renderHook(() => useConnectionTestTable<string>());

    await act(async () => {
      await result.current.runTarget("a", async () => {
        throw new Error("timeout");
      });
    });

    expect(result.current.states.a).toEqual({
      phase: "failed",
      message: "timeout",
    });
  });

  it("reports a failed test to the caller's error handler", async () => {
    const { result } = renderHook(() => useConnectionTestTable<string>());
    const onError = vi.fn();

    await act(async () => {
      await result.current.runTarget(
        "a",
        async () => {
          throw new Error("timeout");
        },
        onError,
      );
    });

    expect(onError).toHaveBeenCalledTimes(1);
    expect(result.current.states.a).toEqual({
      phase: "failed",
      message: "timeout",
    });
  });

  it("marks a target as skipped when the panel will not test it", () => {
    const { result } = renderHook(() => useConnectionTestTable<string>());

    act(() => {
      result.current.skipTarget("a");
    });
    expect(result.current.states.a).toEqual({ phase: "skipped" });
  });

  it("forgets a deleted target", async () => {
    const { result } = renderHook(() => useConnectionTestTable<string>());

    await act(async () => {
      await result.current.runTarget("a", async () => "ok");
    });
    expect(result.current.states.a).toBeDefined();

    act(() => {
      result.current.forgetTarget("a");
    });
    expect(result.current.states.a).toBeUndefined();
  });

  it("leaves the table untouched when forgetting an unknown target", () => {
    const { result } = renderHook(() => useConnectionTestTable<string>());
    const before = result.current.states;

    act(() => {
      result.current.forgetTarget("missing");
    });
    expect(result.current.states).toBe(before);
  });
});
