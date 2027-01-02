/**
 * Startup timing probe for differentiation-visibility NFR-002 / AC-011.
 *
 * Measurement points (all relative to the document's `performance.timeOrigin`,
 * i.e. navigation start, so they must be compared against the same origin):
 *
 * - `uiReadyMs` — 渲染完成: the app shell rendered and painted. Recorded from
 *   `main.tsx` right after `root.render`, two animation frames later (the
 *   second callback runs after the frame that already laid out and painted the
 *   first commit).
 * - `matrixRequestStartMs` / `matrixRequestEndMs` — 保护矩阵请求: the
 *   `governance_report` read that feeds the matrix. Only the first request of
 *   a launch is timed, so the guide's own read stays separate from render time;
 *   `matrixRequestOk` says whether it resolved.
 *
 * The probe is off by default in release builds: every entry point returns
 * immediately unless {@link startupTimingEnabled} is true (development builds,
 * or a release build started with `localStorage["siduo.startupTiming"]="1"`).
 * Off means one `localStorage` flag read and no timers, storage writes or
 * listeners on the startup path.
 */
export const STARTUP_TIMING_KEY = "siduo.startup.timing";
export const STARTUP_TIMING_FLAG = "siduo.startupTiming";

export interface StartupTimingRecord {
  /** Epoch ms of the launch, so stale records from another run can be told apart. */
  launch: number;
  uiReadyMs?: number;
  matrixRequestStartMs?: number;
  matrixRequestEndMs?: number;
  matrixRequestOk?: boolean;
}

/** Release builds stay off unless the flag was set before launch (AC-011). */
export function startupTimingEnabled(dev: boolean, flag: string | null): boolean {
  return dev || flag === "1";
}

/**
 * Compile-time `import.meta.env.DEV` in a normal build; the test seam below
 * only exists so the disabled path can be exercised in jsdom.
 */
let devBuild = Boolean(import.meta.env?.DEV);

export function setStartupTimingDevBuildForTests(dev: boolean): void {
  devBuild = dev;
}

function enabled(): boolean {
  try {
    return startupTimingEnabled(
      devBuild,
      window.localStorage.getItem(STARTUP_TIMING_FLAG),
    );
  } catch {
    return false;
  }
}

let record: StartupTimingRecord | null = null;
let matrixTimed = false;

function nowMs(): number {
  return Math.round(performance.now());
}

function ensure(): StartupTimingRecord {
  if (!record) record = { launch: Date.now() };
  return record;
}

function flush(): void {
  try {
    window.localStorage.setItem(STARTUP_TIMING_KEY, JSON.stringify(record));
  } catch {
    // A probe must never break startup: quota or a locked store is ignored.
  }
}

/** Marks 渲染完成 (see the module doc). */
export function markUiReady(): void {
  if (!enabled()) return;
  const follow = () => {
    ensure().uiReadyMs = nowMs();
    flush();
  };
  if (typeof requestAnimationFrame !== "function") {
    setTimeout(follow, 0);
    return;
  }
  requestAnimationFrame(() => requestAnimationFrame(follow));
}

/**
 * Starts timing the protection matrix request and returns the settle callback.
 * Calls after the first request of the launch are ignored.
 */
export function beginMatrixRequest(): (ok: boolean) => void {
  if (!enabled() || matrixTimed) return () => {};
  matrixTimed = true;
  ensure().matrixRequestStartMs = nowMs();
  flush();
  return (ok: boolean) => {
    const current = ensure();
    current.matrixRequestEndMs = nowMs();
    current.matrixRequestOk = ok;
    flush();
  };
}

export function resetStartupTimingForTests(): void {
  record = null;
  matrixTimed = false;
  try {
    window.localStorage.removeItem(STARTUP_TIMING_KEY);
  } catch {
    // ignore
  }
}
