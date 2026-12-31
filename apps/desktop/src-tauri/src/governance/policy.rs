//! The single policy evaluator (tool-governance-gateway FR-001, FR-004..FR-006).
//!
//! Everything that decides whether a tool call may run lives here: rule-file
//! parsing (v1 and v2), the built-in rule set, the fixed evaluation order
//! (`forbidden > prompt > allow`, longest match wins inside one strength) and
//! the fail-closed / 50 ms behaviour. The bridge front-end only forwards the
//! decision; it does not match commands itself.
//!
//! Rule file locations (unchanged from `command-policy`):
//! - user rules: `<config>/Block/goose/config/command_rules.yaml`
//! - learned rules: same directory, `command_rules_learned.yaml`
//! - project rules: `<workspace>/.siduo/command_rules.yaml`, then
//!   `<workspace>/.rustcode/command_rules.yaml`

use crate::governance::intent::{ToolIntent, ToolKind};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

/// In-memory evaluation budget for one permission request (FR-006). Measured
/// without disk I/O: the rule snapshot is read once per session.
pub(crate) const EVAL_BUDGET: Duration = Duration::from_millis(50);
/// Hard cap for one rule file (same limit the goose policy used).
pub(crate) const MAX_RULES_BYTES: u64 = 64 * 1024;
const BUILTIN_RULES_JSON: &str = include_str!("builtin_rules.json");

pub(crate) const REASON_LOAD_ERROR: &str = "governance.reason.policy-load-error";
pub(crate) const REASON_TIMEOUT: &str = "governance.reason.governance-timeout";
pub(crate) const REASON_USER_RULE: &str = "governance.reason.user-rule";
pub(crate) const REASON_COMPLEX_ALLOW: &str = "governance.reason.complex-command";
/// Rule id of the default decision when nothing matched. The bridge uses it to
/// tell "explicitly allowed" apart from "no rule matched" (FR-007).
pub(crate) const DEFAULT_ALLOW_RULE: &str = "builtin.allow";

/// Decision strength. The enum order *is* the precedence: a larger value wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DecisionKind {
    Allow,
    Prompt,
    Forbidden,
}

impl DecisionKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Prompt => "prompt",
            Self::Forbidden => "forbidden",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "allow" => Some(Self::Allow),
            "prompt" | "ask" => Some(Self::Prompt),
            "forbidden" | "deny" => Some(Self::Forbidden),
            _ => None,
        }
    }
}

/// The evaluator's whole output. Nothing downstream may re-interpret it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Decision {
    pub(crate) decision: DecisionKind,
    pub(crate) rule_id: String,
    pub(crate) reason_key: String,
    /// The matched program token (already bounded), for display only.
    pub(crate) matched: String,
}

impl Decision {
    fn allow() -> Self {
        Self {
            decision: DecisionKind::Allow,
            rule_id: DEFAULT_ALLOW_RULE.to_string(),
            reason_key: "governance.reason.allowed".to_string(),
            matched: String::new(),
        }
    }

    pub(crate) fn fail_closed(reason_key: &str, rule_id: &str) -> Self {
        Self {
            decision: DecisionKind::Forbidden,
            rule_id: rule_id.to_string(),
            reason_key: reason_key.to_string(),
            matched: String::new(),
        }
    }
}

/// One parsed rule. Built-in rules and rule-file rules share this shape; a
/// rule-file rule additionally remembers which layer it came from.
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    pub(crate) id: String,
    pub(crate) tool: ToolKind,
    /// Ordered command tokens. The first token must match a command position;
    /// the rest must appear afterwards, in order, inside the same segment.
    pub(crate) command: Vec<String>,
    pub(crate) path_prefix: Option<String>,
    pub(crate) decision: DecisionKind,
    pub(crate) reason_key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleLayer {
    Builtin,
    User,
    Learned,
    Project,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RuleSet {
    pub(crate) builtin: Vec<Rule>,
    pub(crate) user: Vec<Rule>,
    pub(crate) learned: Vec<Rule>,
    pub(crate) project: Vec<Rule>,
}

impl RuleSet {
    fn layers(&self) -> impl Iterator<Item = (RuleLayer, &Rule)> {
        self.builtin
            .iter()
            .map(|rule| (RuleLayer::Builtin, rule))
            .chain(self.user.iter().map(|rule| (RuleLayer::User, rule)))
            .chain(self.learned.iter().map(|rule| (RuleLayer::Learned, rule)))
            .chain(self.project.iter().map(|rule| (RuleLayer::Project, rule)))
    }
}

/// What a rule file load produced. A missing file is an empty rule list; an
/// unreadable, oversized or unparseable file is an error that fails closed.
#[derive(Clone, Debug, Default)]
pub(crate) struct LoadOutcome {
    pub(crate) rules: Vec<Rule>,
    pub(crate) error: Option<String>,
}

/// The built-in rule set, parsed once from the embedded JSON. A parse failure
/// is a build-time regression; callers fail closed on `None`.
pub(crate) fn builtin_rules() -> Option<&'static [Rule]> {
    static RULES: OnceLock<Option<Vec<Rule>>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let value: Value = serde_json::from_str(BUILTIN_RULES_JSON).ok()?;
            let entries = value.get("rules")?.as_array()?;
            Some(parse_rules(entries, RuleLayer::Builtin))
        })
        .as_deref()
}

/// Parses one rules array. A single bad rule is skipped (FR-004); the caller
/// only fails closed when the whole file cannot be read or parsed.
fn parse_rules(entries: &[Value], layer: RuleLayer) -> Vec<Rule> {
    let mut rules = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        match parse_rule(entry, layer, index) {
            Some(rule) => rules.push(rule),
            None => crate::log_warn!(
                "governance",
                "skipping malformed policy rule at index {index} of layer {:?}",
                layer
            ),
        }
    }
    rules
}

fn parse_rule(entry: &Value, layer: RuleLayer, index: usize) -> Option<Rule> {
    let object = entry.as_object()?;
    let decision = object
        .get("decision")
        .and_then(Value::as_str)
        .and_then(DecisionKind::parse)?;
    // v2: `match` object with tool / command / pathPrefix. v1: `pattern` (goose)
    // or `prefix` (plan) plus decision.
    if let Some(matcher) = object.get("match").and_then(Value::as_object) {
        let tool = match matcher.get("tool").and_then(Value::as_str) {
            Some(name) => ToolKind::parse(name)?,
            None => ToolKind::Any,
        };
        let command = matcher
            .get("command")
            .map(parse_token_list)
            .unwrap_or_default();
        let path_prefix = matcher
            .get("pathPrefix")
            .and_then(Value::as_str)
            .map(str::to_string);
        if command.is_empty() && path_prefix.is_none() {
            return None;
        }
        let reason_key = object
            .get("reasonKey")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| REASON_USER_RULE.to_string());
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}.rule-{index}", layer_prefix(layer)));
        return Some(Rule {
            id,
            tool,
            command,
            path_prefix,
            decision,
            reason_key,
        });
    }
    let command = object
        .get("pattern")
        .or_else(|| object.get("prefix"))
        .map(parse_token_list)?;
    if command.is_empty() {
        return None;
    }
    let reason_key = object
        .get("reasonKey")
        .and_then(Value::as_str)
        .unwrap_or(REASON_USER_RULE)
        .to_string();
    Some(Rule {
        id: format!("{}.rule-{index}", layer_prefix(layer)),
        tool: ToolKind::Any,
        command,
        path_prefix: None,
        decision,
        reason_key,
    })
}

fn parse_token_list(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .filter(|token| !token.trim().is_empty())
            .map(|token| token.trim().to_ascii_lowercase())
            .collect(),
        Value::String(text) if !text.trim().is_empty() => {
            vec![text.trim().to_ascii_lowercase()]
        }
        _ => Vec::new(),
    }
}

fn layer_prefix(layer: RuleLayer) -> &'static str {
    match layer {
        RuleLayer::Builtin => "builtin",
        RuleLayer::User => "user",
        RuleLayer::Learned => "learned",
        RuleLayer::Project => "project",
    }
}

/// Reads one rule file. A missing file is empty; every other failure is an
/// error string that makes the evaluator fail closed (FR-005).
pub(crate) fn load_rule_file(path: &Path) -> LoadOutcome {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return LoadOutcome::default()
        }
        Err(_) => {
            return LoadOutcome {
                rules: Vec::new(),
                error: Some(format!("unreadable: {}", path.display())),
            }
        }
    };
    if metadata.len() > MAX_RULES_BYTES {
        return LoadOutcome {
            rules: Vec::new(),
            error: Some(format!("too large: {}", path.display())),
        };
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) => {
            return LoadOutcome {
                rules: Vec::new(),
                error: Some(format!("unreadable: {}", path.display())),
            }
        }
    };
    parse_rule_document(&text, RuleLayer::User)
        .map(|rules| LoadOutcome { rules, error: None })
        .unwrap_or_else(|error| LoadOutcome {
            rules: Vec::new(),
            error: Some(format!("{error}: {}", path.display())),
        })
}

/// Parses one YAML document. `version` 2 uses `rules[]`; a missing version, 1
/// or an unknown version is read with the v1 field shape (the legacy `learned`
/// list is accepted as user rules so old files keep working).
pub(crate) fn parse_rule_document(text: &str, layer: RuleLayer) -> Result<Vec<Rule>, &'static str> {
    let value: Value = serde_yaml::from_str(text).map_err(|_| "parse-failed")?;
    let object = match value.as_object() {
        Some(object) => object,
        None => return Ok(Vec::new()),
    };
    let version = object.get("version").and_then(Value::as_u64).unwrap_or(1);
    if version > 2 {
        crate::log_warn!(
            "governance",
            "unknown command rule version {version}; reading it as version 1"
        );
    }
    let mut rules = Vec::new();
    for key in ["rules", "learned"] {
        if let Some(entries) = object.get(key).and_then(Value::as_array) {
            rules.extend(parse_rules(entries, layer));
        }
    }
    Ok(rules)
}

/// Absolute path of the user rule file, when the platform has a config dir.
pub(crate) fn user_rules_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| {
        dir.join("Block")
            .join("goose")
            .join("config")
            .join("command_rules.yaml")
    })
}

/// Absolute path of the learned rule file.
pub(crate) fn learned_rules_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| {
        dir.join("Block")
            .join("goose")
            .join("config")
            .join("command_rules_learned.yaml")
    })
}

/// Project rule file: `.siduo/` first, then the legacy `.rustcode/`.
pub(crate) fn project_rules_path(workspace: &Path) -> Option<PathBuf> {
    let preferred = workspace.join(".siduo").join("command_rules.yaml");
    if preferred.is_file() {
        return Some(preferred);
    }
    let legacy = workspace.join(".rustcode").join("command_rules.yaml");
    legacy.is_file().then_some(legacy)
}

/// The active workspace used for project rules. Set by `workspace_set_active`.
static ACTIVE_WORKSPACE: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();

fn active_workspace() -> Option<PathBuf> {
    ACTIVE_WORKSPACE
        .get_or_init(|| RwLock::new(None))
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

pub(crate) fn set_active_workspace(workspace: Option<String>) {
    let normalized = workspace.map(PathBuf::from);
    *ACTIVE_WORKSPACE
        .get_or_init(|| RwLock::new(None))
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = normalized;
}

/// Per-session snapshot of the human rules (FR-004 rule 4). Learned rules are
/// re-read on every evaluation; the human layers are frozen until the next
/// session starts.
static SNAPSHOT: OnceLock<RwLock<Option<RuleSnapshot>>> = OnceLock::new();

#[derive(Clone, Debug)]
struct RuleSnapshot {
    user: LoadOutcome,
    project: LoadOutcome,
}

impl RuleSnapshot {
    fn load() -> Self {
        let user = user_rules_path()
            .map(|path| load_rule_file(&path))
            .unwrap_or_default();
        let project = active_workspace()
            .and_then(|workspace| project_rules_path(&workspace))
            .map(|path| load_rule_file(&path))
            .unwrap_or_default();
        Self { user, project }
    }
}

/// Freezes the human rule layers for a new session. Called by the bridge when
/// it forwards `session/new`, `session/load` or `session/resume`.
pub(crate) fn begin_session() {
    let snapshot = RuleSnapshot::load();
    *SNAPSHOT
        .get_or_init(|| RwLock::new(None))
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(snapshot);
}

/// Cheap pre-filter for the client pump: only the session-opening methods take
/// a fresh rule snapshot. Ordinary traffic pays three substring checks.
pub(crate) fn note_client_line(line: &str) {
    if line.contains("\"session/new\"")
        || line.contains("\"session/load\"")
        || line.contains("\"session/resume\"")
    {
        begin_session();
    }
}

fn snapshot() -> RuleSnapshot {
    let cell = SNAPSHOT.get_or_init(|| RwLock::new(None));
    if let Some(snapshot) = cell
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
    {
        return snapshot;
    }
    let snapshot = RuleSnapshot::load();
    *cell
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(snapshot.clone());
    snapshot
}

fn learned_outcome() -> LoadOutcome {
    learned_rules_path()
        .map(|path| load_rule_file(&path))
        .unwrap_or_default()
}

/// Starts the 50 ms budget. Kept behind a function so the timeout path can be
/// exercised with an already-expired deadline in tests.
fn budget_deadline() -> Instant {
    Instant::now() + EVAL_BUDGET
}

/// Evaluates one intent against the live rule set. Never panics; any governance
/// failure becomes `forbidden` (FR-005).
pub(crate) fn evaluate(intent: &ToolIntent) -> Decision {
    let builtin = match builtin_rules() {
        Some(rules) => rules,
        None => return Decision::fail_closed(REASON_LOAD_ERROR, "policy-load-error"),
    };
    let human = snapshot();
    if let Some(error) = human
        .user
        .error
        .as_deref()
        .or(human.project.error.as_deref())
    {
        crate::log_warn!("governance", "command policy failed to load: {error}");
        return Decision::fail_closed(REASON_LOAD_ERROR, "policy-load-error");
    }
    let learned = learned_outcome();
    if let Some(error) = learned.error.as_deref() {
        crate::log_warn!(
            "governance",
            "learned command policy failed to load: {error}"
        );
        return Decision::fail_closed(REASON_LOAD_ERROR, "policy-load-error");
    }
    let rule_set = RuleSet {
        builtin: builtin.to_vec(),
        user: human.user.rules.clone(),
        learned: learned.rules,
        project: human.project.rules,
    };
    evaluate_rules(intent, &rule_set, budget_deadline())
}

/// Pure evaluation over an explicit rule set and deadline. This is the function
/// the tests drive with vectors; `evaluate` only adds loading.
pub(crate) fn evaluate_rules(intent: &ToolIntent, rules: &RuleSet, deadline: Instant) -> Decision {
    let mut best: Option<(DecisionKind, usize, &Rule)> = None;
    for (index, (_, rule)) in rules.layers().enumerate() {
        // Cheap budget check: the evaluator is pure and small, this only guards
        // against a pathological rule file. A timeout is `forbidden`, never
        // `prompt` (FR-006).
        if index % 16 == 0 && Instant::now() > deadline {
            return Decision::fail_closed(REASON_TIMEOUT, "governance-timeout");
        }
        let Some(matched_len) = rule_match_len(rule, intent) else {
            continue;
        };
        let candidate = (rule.decision, matched_len, rule);
        let replace = match &best {
            None => true,
            Some((decision, length, _)) => {
                candidate.0 > *decision || (candidate.0 == *decision && candidate.1 > *length)
            }
        };
        if replace {
            best = Some(candidate);
        }
    }

    let Some((decision, _, rule)) = best else {
        return Decision::allow();
    };
    // An `allow` rule may not auto-approve a compound command: the user's rule
    // was written for one invocation, not for a pipeline that smuggles more in.
    if decision == DecisionKind::Allow && intent.segments.len() > 1 {
        return Decision {
            decision: DecisionKind::Prompt,
            rule_id: rule.id.clone(),
            reason_key: REASON_COMPLEX_ALLOW.to_string(),
            matched: matched_program(intent, rule),
        };
    }
    Decision {
        decision,
        rule_id: rule.id.clone(),
        reason_key: rule.reason_key.clone(),
        matched: matched_program(intent, rule),
    }
}

fn matched_program(intent: &ToolIntent, rule: &Rule) -> String {
    intent
        .segments
        .iter()
        .filter_map(|segment| segment.first())
        .find(|program| {
            rule.command
                .first()
                .is_some_and(|first| program_matches(program, first))
        })
        .map(|program| program.chars().take(64).collect())
        .unwrap_or_default()
}

/// `None` when the rule does not match. `Some(len)` is the number of tokens the
/// match consumed, which breaks ties inside one strength.
fn rule_match_len(rule: &Rule, intent: &ToolIntent) -> Option<usize> {
    if rule.tool != ToolKind::Any && rule.tool != intent.tool {
        return None;
    }
    if let Some(prefix) = rule.path_prefix.as_deref() {
        let normalized = normalize_path(prefix);
        if !intent
            .paths
            .iter()
            .any(|path| normalize_path(path).starts_with(&normalized))
        {
            return None;
        }
    }
    if rule.command.is_empty() {
        // Path-only (or tool-only) rule.
        return Some(0);
    }
    let program = rule.command.first()?;
    let mut best = None;
    for segment in &intent.segments {
        let Some(first) = segment.first() else {
            continue;
        };
        if !program_matches(first, program) {
            continue;
        }
        if let Some(consumed) = match_tail(&rule.command[1..], first, &segment[1..]) {
            best = Some(best.map_or(consumed, |current: usize| current.max(consumed)));
        }
    }
    best
}

/// Ordered (not necessarily adjacent) match of the remaining pattern tokens,
/// anchored after the program. `git` global options are special-cased: a
/// `-c`/`--config-env` that only appears *after* a subcommand is that
/// subcommand's own flag (`git commit -c`), not a config override.
fn match_tail(pattern: &[String], program: &str, args: &[String]) -> Option<usize> {
    if pattern.is_empty() {
        return Some(1);
    }
    let git_global = program_matches(program, "git")
        && pattern.first().is_some_and(|token| token.starts_with('-'));
    let mut cursor = 0;
    let mut last = 0;
    for token in pattern {
        let found = if git_global {
            args.iter()
                .enumerate()
                .skip(cursor)
                .take_while(|(_, candidate)| candidate.starts_with('-'))
                .find(|(_, candidate)| token_matches(candidate, token))
                .map(|(index, _)| index)
        } else {
            args.iter()
                .enumerate()
                .skip(cursor)
                .find(|(_, candidate)| token_matches(candidate, token))
                .map(|(index, _)| index)
        }?;
        cursor = found + 1;
        last = found + 1;
    }
    Some(last + 1)
}

fn token_matches(candidate: &str, pattern: &str) -> bool {
    candidate == pattern
}

/// Compares a program token with a rule token, ignoring a trailing `.exe` and
/// any directory prefix on either side.
fn program_matches(token: &str, pattern: &str) -> bool {
    fn base(value: &str) -> &str {
        let name = value.rsplit(['/', '\\']).next().unwrap_or(value);
        name.strip_suffix(".exe").unwrap_or(name)
    }
    base(token).eq_ignore_ascii_case(base(pattern))
}

fn normalize_path(value: &str) -> String {
    let trimmed = value.trim();
    let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
        dirs::home_dir()
            .map(|home| home.join(rest))
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| trimmed.to_string())
    } else {
        trimmed.to_string()
    };
    expanded.replace('\\', "/").to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Host-side parity vectors: the five upstream #11399 fixtures plus one
    /// vector per built-in rule family. `scripts/check-policy-parity.mjs`
    /// asserts the inventory and the directional bound; this test runs the real
    /// evaluator over every vector (FR-001, plan §5.4).
    const HOST_VECTORS: &str =
        include_str!("../../../../../docs/goose/backport-candidates/vectors-host.json");

    fn rules_from_yaml(text: &str) -> RuleSet {
        RuleSet {
            builtin: builtin_rules().expect("builtin rules").to_vec(),
            user: parse_rule_document(text, RuleLayer::User).expect("rules"),
            learned: Vec::new(),
            project: Vec::new(),
        }
    }

    fn decide(rules: &RuleSet, command: &str) -> Decision {
        evaluate_rules(
            &ToolIntent::for_shell(command),
            rules,
            Instant::now() + EVAL_BUDGET,
        )
    }

    #[test]
    fn builtin_rules_cover_legacy_direct_commands_and_structured_forms() {
        let rules = RuleSet {
            builtin: builtin_rules().expect("builtin rules").to_vec(),
            ..RuleSet::default()
        };
        // Direct programs stay `prompt` (same effective approval as before).
        assert_eq!(
            decide(&rules, "rm build/output.txt").decision,
            DecisionKind::Prompt
        );
        assert_eq!(decide(&rules, "format D:").decision, DecisionKind::Prompt);
        assert_eq!(
            decide(&rules, "git reset --hard HEAD").decision,
            DecisionKind::Prompt
        );
        assert_eq!(
            decide(&rules, "robocopy a b /MIR").decision,
            DecisionKind::Prompt
        );
        // The four decidable destructive forms are forbidden.
        assert_eq!(
            decide(&rules, "rm -rf ~/").decision,
            DecisionKind::Forbidden
        );
        assert_eq!(
            decide(&rules, "git push --force origin main").decision,
            DecisionKind::Forbidden
        );
        assert_eq!(
            decide(&rules, "git -c core.fsmonitor=evil.cmd status").decision,
            DecisionKind::Forbidden
        );
        assert_eq!(
            decide(&rules, "find . -exec rm {} +").decision,
            DecisionKind::Forbidden
        );
        // Safe commands stay allowed.
        assert_eq!(decide(&rules, "git status").decision, DecisionKind::Allow);
        assert_eq!(
            decide(&rules, "cargo test --workspace").decision,
            DecisionKind::Allow
        );
    }

    #[test]
    fn git_subcommand_flags_are_not_config_overrides() {
        let rules = RuleSet {
            builtin: builtin_rules().expect("builtin rules").to_vec(),
            ..RuleSet::default()
        };
        assert_eq!(
            decide(&rules, "git commit -c HEAD~1").decision,
            DecisionKind::Allow,
            "`-c` after a subcommand belongs to that subcommand"
        );
        assert_eq!(
            decide(&rules, "git --no-pager -c core.pager=less log").decision,
            DecisionKind::Forbidden,
            "global options may precede -c"
        );
    }

    #[test]
    fn destructive_payloads_cannot_hide_behind_wrappers_or_compounds() {
        let rules = rules_from_yaml("version: 1\nrules: []\n");
        assert_eq!(
            decide(&rules, "bash -c \"git status && rm -rf ~/\"").decision,
            DecisionKind::Forbidden
        );
        assert_eq!(
            decide(&rules, "echo hi && rm -rf /tmp/x").decision,
            DecisionKind::Forbidden
        );
        assert_eq!(
            decide(&rules, "find . -execdir rm {} \\;").decision,
            DecisionKind::Forbidden
        );
    }

    #[test]
    fn most_severe_decision_wins_regardless_of_declaration_order() {
        let yaml = r#"
version: 2
rules:
  - id: deny-branch
    match: { tool: shell, command: ["git", "branch", "-D"] }
    decision: forbidden
    reasonKey: governance.reason.git-discard
  - id: allow-git
    match: { tool: shell, command: ["git"] }
    decision: allow
    reasonKey: governance.reason.allowed
"#;
        let rules = rules_from_yaml(yaml);
        let decision = decide(&rules, "git branch -D feature");
        assert_eq!(decision.decision, DecisionKind::Forbidden);
        assert_eq!(decision.rule_id, "deny-branch");
    }

    #[test]
    fn longest_match_breaks_ties_inside_one_strength() {
        let yaml = r#"
version: 2
rules:
  - id: short
    match: { tool: shell, command: ["cargo"] }
    decision: prompt
    reasonKey: governance.reason.user-rule
  - id: long
    match: { tool: shell, command: ["cargo", "publish"] }
    decision: prompt
    reasonKey: governance.reason.publish
"#;
        let rules = rules_from_yaml(yaml);
        assert_eq!(decide(&rules, "cargo publish").rule_id, "long");
        assert_eq!(decide(&rules, "cargo build").rule_id, "short");
    }

    #[test]
    fn project_rules_can_only_tighten() {
        let rules = RuleSet {
            builtin: builtin_rules().expect("builtin rules").to_vec(),
            user: parse_rule_document(
                "version: 1\nrules:\n  - pattern: [\"git\", \"status\"]\n    decision: allow\n",
                RuleLayer::User,
            )
            .expect("user rules"),
            learned: Vec::new(),
            project: parse_rule_document(
                "version: 1\nrules:\n  - pattern: [\"git\", \"status\"]\n    decision: allow\n",
                RuleLayer::Project,
            )
            .expect("project rules"),
        };
        assert_eq!(decide(&rules, "git status").decision, DecisionKind::Allow);

        let tightened = RuleSet {
            project: parse_rule_document(
                "version: 1\nrules:\n  - pattern: [\"git\", \"status\"]\n    decision: prompt\n",
                RuleLayer::Project,
            )
            .expect("project rules"),
            ..rules.clone()
        };
        assert_eq!(
            decide(&tightened, "git status").decision,
            DecisionKind::Prompt,
            "a project rule may tighten a user allow"
        );

        // A project `allow` cannot weaken the built-in prompt.
        let weakened = RuleSet {
            user: Vec::new(),
            project: vec![Rule {
                id: "project.relax".to_string(),
                tool: ToolKind::Any,
                command: vec!["rm".to_string()],
                path_prefix: None,
                decision: DecisionKind::Allow,
                reason_key: REASON_USER_RULE.to_string(),
            }],
            ..rules
        };
        assert_eq!(
            decide(&weakened, "rm build.txt").decision,
            DecisionKind::Prompt
        );
    }

    #[test]
    fn compound_commands_are_never_auto_allowed() {
        let rules =
            rules_from_yaml("version: 1\nrules:\n  - pattern: [\"git\"]\n    decision: allow\n");
        assert_eq!(decide(&rules, "git status").decision, DecisionKind::Allow);
        let compound = decide(&rules, "git status && git push origin main");
        assert_eq!(compound.decision, DecisionKind::Prompt);
        assert_eq!(compound.reason_key, REASON_COMPLEX_ALLOW);
    }

    #[test]
    fn path_prefix_rules_match_write_intents() {
        let rules = RuleSet {
            builtin: Vec::new(),
            user: parse_rule_document(
                r#"
version: 2
rules:
  - id: deny-ssh
    match: { tool: write, pathPrefix: "~/.ssh" }
    decision: forbidden
    reasonKey: governance.reason.path-escape
"#,
                RuleLayer::User,
            )
            .expect("rules"),
            ..RuleSet::default()
        };
        let home = dirs::home_dir().unwrap_or_default();
        let inside = ToolIntent {
            session_id: String::new(),
            tool: ToolKind::Write,
            tokens: Vec::new(),
            segments: Vec::new(),
            paths: vec![home
                .join(".ssh")
                .join("authorized_keys")
                .to_string_lossy()
                .into_owned()],
        };
        assert_eq!(
            evaluate_rules(&inside, &rules, Instant::now() + EVAL_BUDGET).decision,
            DecisionKind::Forbidden
        );
        let outside = ToolIntent {
            paths: vec!["/work/readme.md".to_string()],
            ..inside
        };
        assert_eq!(
            evaluate_rules(&outside, &rules, Instant::now() + EVAL_BUDGET).decision,
            DecisionKind::Allow
        );
    }

    #[test]
    fn single_bad_rule_is_skipped_but_a_bad_file_fails_closed() {
        let yaml = r#"
version: 2
rules:
  - id: broken
    match: { tool: not-a-tool, command: ["x"] }
    decision: forbidden
    reasonKey: governance.reason.user-rule
  - id: keep
    match: { tool: shell, command: ["kubectl"] }
    decision: prompt
    reasonKey: governance.reason.user-rule
"#;
        let parsed = parse_rule_document(yaml, RuleLayer::User).expect("parse");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "keep");
        assert!(parse_rule_document("rules: [", RuleLayer::User).is_err());
    }

    #[test]
    fn rule_files_that_are_too_large_or_unreadable_fail_closed() {
        let dir =
            std::env::temp_dir().join(format!("siduo-governance-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let missing = load_rule_file(&dir.join("absent.yaml"));
        assert!(missing.error.is_none());
        assert!(missing.rules.is_empty());

        let oversized = dir.join("oversized.yaml");
        std::fs::write(&oversized, "x".repeat((MAX_RULES_BYTES + 1) as usize)).unwrap();
        assert!(load_rule_file(&oversized).error.is_some());

        let broken = dir.join("broken.yaml");
        std::fs::write(&broken, "rules: [").unwrap();
        assert!(load_rule_file(&broken).error.is_some());

        let valid = dir.join("valid.yaml");
        std::fs::write(
            &valid,
            "version: 2\nrules:\n  - id: one\n    match: { tool: shell, command: [\"kubectl\"] }\n    decision: prompt\n    reasonKey: governance.reason.user-rule\n",
        )
        .unwrap();
        let outcome = load_rule_file(&valid);
        assert!(outcome.error.is_none());
        assert_eq!(outcome.rules.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_rule_versions_are_read_as_v1() {
        let parsed = parse_rule_document(
            "version: 9\nrules:\n  - pattern: [\"kubectl\"]\n    decision: prompt\n",
            RuleLayer::User,
        )
        .expect("parse");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].command, vec!["kubectl".to_string()]);
    }

    #[test]
    fn an_expired_budget_fails_closed_as_forbidden() {
        let rules = RuleSet {
            builtin: builtin_rules().expect("builtin rules").to_vec(),
            ..RuleSet::default()
        };
        let expired = Instant::now() - Duration::from_millis(1);
        let decision = evaluate_rules(&ToolIntent::for_shell("git status"), &rules, expired);
        assert_eq!(decision.decision, DecisionKind::Forbidden);
        assert_eq!(decision.reason_key, REASON_TIMEOUT);
    }

    #[test]
    fn host_vectors_match_the_evaluator() {
        let document: Value = serde_json::from_str(HOST_VECTORS).expect("host vectors parse");
        let vectors = document
            .get("vectors")
            .and_then(Value::as_array)
            .expect("vectors array");
        assert!(vectors.len() >= 40, "vector set shrank unexpectedly");
        let mut deviations = Vec::new();
        for vector in vectors {
            let id = vector.get("id").and_then(Value::as_str).expect("vector id");
            let command = vector
                .get("command")
                .and_then(Value::as_str)
                .expect("vector command");
            let expected = vector
                .get("expected_host")
                .and_then(Value::as_str)
                .and_then(DecisionKind::parse)
                .expect("expected_host");
            let user = vector
                .get("rules")
                .and_then(Value::as_array)
                .map(|rules| parse_rules(rules, RuleLayer::User))
                .unwrap_or_default();
            let rules = RuleSet {
                builtin: builtin_rules().expect("builtin rules").to_vec(),
                user,
                learned: Vec::new(),
                project: Vec::new(),
            };
            let decision = evaluate_rules(
                &ToolIntent::for_shell(command),
                &rules,
                Instant::now() + EVAL_BUDGET,
            );
            if decision.decision != expected {
                deviations.push(format!(
                    "{id}: expected {}, got {}",
                    expected.as_str(),
                    decision.decision.as_str()
                ));
            }
            if let Some(rule) = vector.get("expected_rule").and_then(Value::as_str) {
                if decision.rule_id != rule {
                    deviations.push(format!(
                        "{id}: expected rule {rule}, matched {}",
                        decision.rule_id
                    ));
                }
            }
        }
        assert!(
            deviations.is_empty(),
            "policy parity deviations:\n{}",
            deviations.join("\n")
        );
    }
}
