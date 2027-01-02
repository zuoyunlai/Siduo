//! Tool-call governance gateway (ADR 0011 / `tool-governance-gateway`).
//!
//! Host-side, in-process modules only: no new process, service or listening
//! socket. The gateway decides, the bridge executes the decision (writes the
//! approval answer) — the evaluator never touches a pipe.
//!
//! - [`intent`]: normalizes an ACP permission request into a `ToolIntent`.
//! - [`policy`]: the single evaluator (rules v1/v2 + built-in set, fail-closed).
//! - [`bridge`]: turns a decision into the approval answer / notice.
//! - [`hooks`]: the `PreToolUse` hook callback and its per-turn ticket.
//! - [`audit`]: `governance-audit.jsonl` decision events.
//! - [`report`]: the protection report command.
//! - [`selfcheck`]: the user-triggered attack demos behind the guide's card.
//! - [`proc`]: process-layer policy (job caps, restricted-token switch, smoke).
//! - [`config`]: the config-file (not UI) gray-release switch.

pub(crate) mod audit;
pub(crate) mod bridge;
pub(crate) mod config;
pub(crate) mod hooks;
pub(crate) mod intent;
pub(crate) mod policy;
pub(crate) mod proc;
pub(crate) mod report;
pub(crate) mod selfcheck;
