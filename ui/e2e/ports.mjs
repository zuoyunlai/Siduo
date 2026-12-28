/**
 * The ports one e2e run needs, resolved from a single env var.
 *
 * The defaults are preview 4173, fake agent 4399, bridge 4400 and the
 * resume-only fake agent 4401 (the bridge port + 1). `SIDUO_E2E_PORT` lets one
 * value move every listener off that default set, so two worktrees running the
 * e2e lane in parallel no longer fight over the same ports:
 *
 * - unset              -> preview 4173, fake agent 4399, bridge 4400, resume 4401
 * - `<n>`              -> preview `<n>`, fake `<n> + 1`, bridge `<n> + 2`, resume `<n> + 3`
 * - `<p>,<f>,<b>`      -> the three ports spelled out; resume stays bridge + 1
 *
 * One value moves every listener away from the default set, e.g.
 * `SIDUO_E2E_PORT=4520` resolves to 4520/4521/4522/4523. The presubmit script
 * leaves the variable unset unless the caller exports it.
 */

const DEFAULT_PREVIEW_PORT = 4173;
const DEFAULT_FAKE_AGENT_PORT = 4399;
const DEFAULT_BRIDGE_AGENT_PORT = 4400;

function parsePort(value, label) {
  const port = Number(value);
  if (!Number.isInteger(port) || port <= 0 || port > 65535) {
    throw new Error(`invalid ${label} port in SIDUO_E2E_PORT: ${value}`);
  }
  return port;
}

/**
 * @param {string | undefined | null} raw the raw `SIDUO_E2E_PORT` value
 * @returns {{preview: number, fake: number, bridge: number}}
 */
export function resolvePorts(raw) {
  const value = (raw ?? "").trim();
  if (!value) {
    return {
      preview: DEFAULT_PREVIEW_PORT,
      fake: DEFAULT_FAKE_AGENT_PORT,
      bridge: DEFAULT_BRIDGE_AGENT_PORT,
    };
  }
  const parts = value
    .split(",")
    .map((part) => part.trim())
    .filter(Boolean);
  if (parts.length === 1) {
    const base = parsePort(parts[0], "preview");
    return { preview: base, fake: base + 1, bridge: base + 2 };
  }
  if (parts.length === 3) {
    return {
      preview: parsePort(parts[0], "preview"),
      fake: parsePort(parts[1], "fake agent"),
      bridge: parsePort(parts[2], "bridge"),
    };
  }
  throw new Error(
    `SIDUO_E2E_PORT must be one port or three comma-separated ports: ${value}`,
  );
}

const ports = resolvePorts(process.env.SIDUO_E2E_PORT);

export const PREVIEW_PORT = ports.preview;
export const FAKE_AGENT_PORT = ports.fake;
export const BRIDGE_AGENT_PORT = ports.bridge;
// Kept outside `resolvePorts` so the existing one-or-three-port contract (and
// its unit test) stays intact while the resume-only agent still follows the
// same `SIDUO_E2E_PORT` shift.
export const RESUME_AGENT_PORT = ports.bridge + 1;

/** The ACP websocket the specs hand to the app through the pairing URL. */
export const FAKE_AGENT_WS_URL = `ws://127.0.0.1:${FAKE_AGENT_PORT}/acp`;
/** The stdio-bridge flavour of the same fake agent. */
export const BRIDGE_AGENT_WS_URL = `ws://127.0.0.1:${BRIDGE_AGENT_PORT}/acp`;
/** The resume-only flavour of the same fake agent. */
export const RESUME_AGENT_WS_URL = `ws://127.0.0.1:${RESUME_AGENT_PORT}/acp`;
/** HTTP base for the fake agent's test-only call log. */
export const FAKE_AGENT_HTTP_URL = `http://127.0.0.1:${FAKE_AGENT_PORT}`;
export const RESUME_AGENT_HTTP_URL = `http://127.0.0.1:${RESUME_AGENT_PORT}`;
