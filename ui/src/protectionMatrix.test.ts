import { describe, expect, it } from "vitest";
import {
  deriveProtectionMatrix,
  matrixFactsFromReport,
  protectionCell,
} from "./protectionMatrix";
import { bundledContractHandshake } from "./backendContract";

const ALL_GOVERNANCE = [
  "mcp-credential-bridge",
  "method-audit",
  "approval-routing",
  "siduo-mcp-grants",
  "tool-call-governance",
  "unified-governance-audit",
  "credential-gateway",
  "governance-report",
];

function depthOf(
  rows: ReturnType<typeof deriveProtectionMatrix>,
  transport: string,
  tier: "semantic" | "process" | "postHoc",
): string {
  const row = rows.find((entry) => entry.transport === transport);
  return row?.cells[tier].depth ?? "missing";
}

describe("protectionMatrix (differentiation FR-004 / AC-004)", () => {
  it("covers all four backends by all three tiers with no missing cell", () => {
    const rows = deriveProtectionMatrix({ handshake: bundledContractHandshake() });
    expect(rows).toHaveLength(4);
    for (const row of rows) {
      for (const tier of ["semantic", "process", "postHoc"] as const) {
        expect(row.cells[tier].depth).not.toBe(undefined);
      }
    }
    expect(depthOf(rows, "sidecar", "semantic")).toBe("full");
    expect(depthOf(rows, "stdio", "semantic")).toBe("partial");
    expect(depthOf(rows, "remote", "semantic")).toBe("partial");
    expect(depthOf(rows, "terminal", "semantic")).toBe("unintercepted");
  });

  it("keeps remote and terminal process/post-hoc cells unknown without facts", () => {
    const rows = deriveProtectionMatrix({});
    // H7: remote transport has no local child the host spawns → process is
    // "unavailable" by ceiling, not "unknown".
    expect(depthOf(rows, "remote", "process")).toBe("unavailable");
    expect(depthOf(rows, "remote", "postHoc")).toBe("unknown");
    expect(depthOf(rows, "terminal", "postHoc")).toBe("unknown");
    // A local child and a local copy do exist for these two.
    expect(depthOf(rows, "sidecar", "process")).toBe("partial");
    expect(depthOf(rows, "stdio", "postHoc")).toBe("partial");
  });

  it("derives the semantic ceiling from the manifest, not from the backend kind", () => {
    const withoutGovernance = deriveProtectionMatrix({
      bridgeCapabilities: ALL_GOVERNANCE.filter(
        (id) => id !== "tool-call-governance",
      ),
    });
    // Without the governance capability in the manifest every ACP backend
    // falls back to "not intercepted" — the ceiling is a manifest fact.
    expect(depthOf(withoutGovernance, "stdio", "semantic")).toBe("unintercepted");
    expect(depthOf(withoutGovernance, "remote", "semantic")).toBe("unintercepted");
    expect(depthOf(withoutGovernance, "sidecar", "semantic")).toBe("unintercepted");
  });

  it("takes the more conservative of the ceiling and the probe", () => {
    const noApproval = deriveProtectionMatrix({
      probe: { stdio: { semantic: "unintercepted" } },
    });
    expect(depthOf(noApproval, "stdio", "semantic")).toBe("unintercepted");

    const deliveredOnly = deriveProtectionMatrix({
      probe: { stdio: { semantic: "partial" } },
    });
    expect(depthOf(deliveredOnly, "stdio", "semantic")).toBe("partial");

    // A probe can never lift a cell above the manifest ceiling.
    const optimist = deriveProtectionMatrix({
      probe: { remote: { semantic: "complete" } },
    });
    expect(depthOf(optimist, "remote", "semantic")).toBe("partial");

    // `unprobed` is the absence of a result, not a level of its own.
    // H7: remote process is "unavailable" by ceiling, overriding "unprobed".
    const unprobed = deriveProtectionMatrix({
      probe: { remote: { process: "unprobed" } },
    });
    expect(depthOf(unprobed, "remote", "process")).toBe("unavailable");
  });

  it("falls back to observed tier facts only when no ceiling exists", () => {
    const observed = deriveProtectionMatrix({
      observed: { remote: { process: true, postHoc: true } },
    });
    // H7: remote transport's process tier is now "unavailable" by ceiling
    // (no local child the host spawns), overriding the observed fact.
    expect(depthOf(observed, "remote", "process")).toBe("unavailable");
    // postHoc still falls back to observed since no ceiling caps it.
    expect(depthOf(observed, "remote", "postHoc")).toBe("partial");
  });

  it("marks a bundled-only semantic depth as scoped to the bundled backend", () => {
    const cell = protectionCell("sidecar", "semantic", {
      handshake: bundledContractHandshake(),
    });
    expect(cell.depth).toBe("full");
    expect(cell.bundledOnly).toBe(true);
    expect(
      protectionCell("stdio", "semantic", {
        handshake: bundledContractHandshake(),
      }).bundledOnly,
    ).toBe(false);
  });

  it("reads probe and observed facts out of the governance report", () => {
    const facts = matrixFactsFromReport({
      matrix: [
        {
          transport: "stdio",
          semantic: "observed",
          process: "unknown",
          postHoc: "unknown",
          probe: { semantic: "unintercepted" },
        },
        {
          transport: "demo",
          semantic: "observed",
          process: "observed",
          postHoc: "observed",
        },
      ],
    });
    expect(facts.probe?.stdio?.semantic).toBe("unintercepted");
    expect(facts.observed?.stdio?.semantic).toBe(true);
    expect(facts.observed?.stdio?.process).toBe(false);
    // Demo rows are not one of the four matrix transports.
    expect(facts.probe && "demo" in facts.probe).toBe(false);
  });
});
