import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  beginMatrixRequest,
  markUiReady,
  resetStartupTimingForTests,
  setStartupTimingDevBuildForTests,
  STARTUP_TIMING_FLAG,
  STARTUP_TIMING_KEY,
  startupTimingEnabled,
  type StartupTimingRecord,
} from "./startupTiming";

function storedRecord(): StartupTimingRecord | null {
  const raw = window.localStorage.getItem(STARTUP_TIMING_KEY);
  return raw ? (JSON.parse(raw) as StartupTimingRecord) : null;
}

describe("startup timing probe", () => {
  beforeEach(() => {
    window.localStorage.clear();
    setStartupTimingDevBuildForTests(true);
    resetStartupTimingForTests();
  });

  afterEach(() => {
    vi.useRealTimers();
    setStartupTimingDevBuildForTests(true);
    resetStartupTimingForTests();
  });

  it("stays off in a release build unless the flag was set (AC-011)", () => {
    expect(startupTimingEnabled(false, null)).toBe(false);
    expect(startupTimingEnabled(false, "0")).toBe(false);
    expect(startupTimingEnabled(false, "1")).toBe(true);
    expect(startupTimingEnabled(true, null)).toBe(true);
  });

  it("records 渲染完成 and the matrix request as separate marks", async () => {
    const settle = beginMatrixRequest();
    expect(storedRecord()?.matrixRequestStartMs).toBeTypeOf("number");
    settle(true);
    markUiReady();

    // `markUiReady` waits for two animation frames (jsdom drives them by timer).
    await new Promise((resolve) => setTimeout(resolve, 50));

    const record = storedRecord();
    expect(record?.uiReadyMs).toBeTypeOf("number");
    expect(record?.matrixRequestStartMs).toBeTypeOf("number");
    expect(record?.matrixRequestEndMs).toBeTypeOf("number");
    expect(record?.matrixRequestOk).toBe(true);
    // The render mark is taken after the request settled (this test asked for
    // the frame only at the end), and every mark carries the launch id so two
    // records from different runs can be told apart.
    expect(record!.uiReadyMs!).toBeGreaterThanOrEqual(record!.matrixRequestEndMs!);
    expect(record?.launch).toBeTypeOf("number");
  });

  it("times the first matrix request of a launch only", () => {
    const first = beginMatrixRequest();
    first(true);
    const end = storedRecord()?.matrixRequestEndMs;

    const second = beginMatrixRequest();
    second(false);

    const record = storedRecord();
    expect(record?.matrixRequestEndMs).toBe(end);
    expect(record?.matrixRequestOk).toBe(true);
  });

  it("writes nothing when the probe is disabled", () => {
    setStartupTimingDevBuildForTests(false);
    window.localStorage.setItem(STARTUP_TIMING_FLAG, "0");
    markUiReady();
    beginMatrixRequest()(true);
    expect(storedRecord()).toBeNull();
  });
});
