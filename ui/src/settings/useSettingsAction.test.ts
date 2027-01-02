import { describe, expect, it, vi } from "vitest";
import { act, renderHook } from "@testing-library/react";

import { useSettingsAction } from "./useSettingsAction";

describe("useSettingsAction", () => {
  it("tracks the saving flag while an action runs", async () => {
    const { result } = renderHook(() => useSettingsAction());
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });

    let running: Promise<void> | undefined;
    act(() => {
      running = result.current.run(() => gate);
    });
    expect(result.current.saving).toBe(true);

    await act(async () => {
      release();
      await running;
    });
    expect(result.current.saving).toBe(false);
    expect(result.current.error).toBeNull();
  });

  it("turns a thrown value into a readable message", async () => {
    const { result } = renderHook(() => useSettingsAction());

    await act(async () => {
      await result.current.run(async () => {
        throw new Error("engine refused");
      });
    });

    expect(result.current.error).toBe("engine refused");
    expect(result.current.saving).toBe(false);
  });

  it("clears the previous failure before the next action", async () => {
    const { result } = renderHook(() => useSettingsAction());

    await act(async () => {
      await result.current.run(async () => {
        throw new Error("first failure");
      });
    });
    expect(result.current.error).toBe("first failure");

    await act(async () => {
      await result.current.run(async () => {});
    });
    expect(result.current.error).toBeNull();
  });

  it("accepts a failure the action did not produce", () => {
    const { result } = renderHook(() => useSettingsAction());

    act(() => {
      result.current.setError("load failed");
    });
    expect(result.current.error).toBe("load failed");

    act(() => {
      result.current.clearError();
    });
    expect(result.current.error).toBeNull();
  });

  it("still runs the action when the failure is not an Error", async () => {
    const { result } = renderHook(() => useSettingsAction());
    const action = vi.fn(async () => {
      throw "plain string";
    });

    await act(async () => {
      await result.current.run(action);
    });

    expect(action).toHaveBeenCalledTimes(1);
    expect(result.current.error).toBe("plain string");
  });
});
