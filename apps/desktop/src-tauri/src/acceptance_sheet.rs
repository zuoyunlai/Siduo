//! Acceptance sheet (验收单): a read-only local aggregation of the facts a
//! reviewer needs to judge whether an agent task is actually done.
//!
//! The sheet never claims correctness. Every fact says where it came from, and
//! anything Siduo did not observe stays "unknown" and lands in the unverified
//! list.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::review_package::{self, ArtifactRef};

const LEDGER_RELATIVE: &str = ".siduo/sdd/ledger.json";
const MAX_BRIEF_CHARS: usize = 12_000;
const MAX_TOOLS: usize = 200;
const MAX_APPROVALS: usize = 100;
const MAX_INLINE_CHARS: usize = 200;
const MAX_SHEET_BYTES: usize = 512 * 1024;

/// Matched against tool titles only; a heuristic signal, never proof that the
/// whole test suite ran or passed.
const TEST_COMMAND_HINTS: &[&str] = &[
    "cargo test",
    "npm test",
    "npm run test",
    "pnpm test",
    "pnpm run test",
    "yarn test",
    "vitest",
    "jest",
    "pytest",
    "go test",
    "dotnet test",
    "ctest",
];

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AcceptanceEvidence {
    pub backend_id: Option<String>,
    pub model: Option<String>,
    pub session_id: Option<String>,
    pub tools: Vec<AcceptanceTool>,
    pub approvals: Vec<AcceptanceApproval>,
    pub usage: Option<AcceptanceUsage>,
    pub generated_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AcceptanceTool {
    pub title: String,
    pub status: String,
    pub tool_kind: Option<String>,
    pub outcome_code: Option<String>,
    pub retryable: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AcceptanceApproval {
    pub title: String,
    pub decision: String,
    pub option_kind: Option<String>,
    pub at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AcceptanceUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
    pub cost: Option<f64>,
    pub cost_known: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceSheetResult {
    pub path: String,
    pub bytes: usize,
    pub truncated: bool,
    /// Number of items in the unverified list (FR-011).
    pub unverified: usize,
    pub fingerprint: String,
    pub artifact: ArtifactRef,
}

#[derive(Deserialize)]
struct LedgerFile {
    version: u32,
    #[serde(default)]
    tasks: Vec<LedgerTask>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct LedgerTask {
    id: String,
    title: Option<String>,
    status: Option<String>,
    review: Option<String>,
    base: Option<String>,
    head: Option<String>,
    brief: Option<String>,
    notes: Option<String>,
}

fn truncate_chars(text: &str, max_chars: usize) -> (String, bool) {
    if text.chars().count() <= max_chars {
        return (text.to_string(), false);
    }
    (text.chars().take(max_chars).collect(), true)
}

fn truncate_bytes_at_boundary(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_string(), false);
    }
    let mut cut = max;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    (text[..cut].to_string(), true)
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn inline_text(value: Option<&str>, max_chars: usize) -> Option<String> {
    let redacted = crate::redaction::redact_if_secret(value.unwrap_or_default());
    note_export_redaction(matches!(redacted, std::borrow::Cow::Owned(_)));
    let collapsed = collapse_whitespace(redacted.as_ref());
    if collapsed.is_empty() {
        None
    } else {
        Some(truncate_chars(&collapsed, max_chars).0)
    }
}

/// FR-013: the report lists redaction hits per surface; the export face counts
/// only values the redactor actually rewrote before they left the host.
fn note_export_redaction(rewritten: bool) {
    if rewritten {
        crate::governance::audit::record_redaction_hit(
            crate::governance::audit::RedactionFace::Export,
        );
    }
}

fn md_cell(text: &str, max_chars: usize) -> String {
    let redacted = crate::redaction::redact_if_secret(text);
    note_export_redaction(matches!(redacted, std::borrow::Cow::Owned(_)));
    let collapsed = collapse_whitespace(redacted.as_ref());
    let (cut, _) = truncate_chars(&collapsed, max_chars);
    cut.replace('|', "\\|").replace('`', "'")
}

fn sanitize_timestamp(value: Option<&str>) -> String {
    let cleaned = sanitize_timestamp_chars(value);
    if cleaned.is_empty() {
        current_utc_iso()
    } else {
        cleaned
    }
}

fn sanitize_timestamp_chars(value: Option<&str>) -> String {
    value
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | ':' | '.' | '+'))
        .take(40)
        .collect()
}

fn current_utc_iso() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    utc_iso_from_unix(seconds)
}

/// UTC ISO-8601 timestamp without pulling in a date crate (Howard Hinnant's
/// civil_from_days algorithm).
fn utc_iso_from_unix(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rem = seconds % 86_400;
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn looks_like_test_command(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    TEST_COMMAND_HINTS.iter().any(|hint| lower.contains(hint))
}

/// Demotes ATX headings outside fenced code blocks so a brief's `# 目标` does
/// not compete with the acceptance sheet's own outline. Code fence content is
/// kept verbatim.
fn demote_markdown_headings(text: &str, levels: usize) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut fence: Option<&'static str> = None;
    for (index, line) in text.lines().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let fence_marker: Option<&'static str> = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        if indent <= 3 {
            if let Some(marker) = fence_marker {
                match fence {
                    Some(open) if open == marker => fence = None,
                    None => fence = Some(marker),
                    _ => {}
                }
                out.push_str(line);
                continue;
            }
        }
        if fence.is_none() && indent <= 3 {
            let hashes = trimmed.chars().take_while(|ch| *ch == '#').count();
            let rest = &trimmed[hashes..];
            if (1..=6).contains(&hashes) && (rest.is_empty() || rest.starts_with(' ')) {
                for _ in 0..indent {
                    out.push(' ');
                }
                for _ in 0..(hashes + levels).min(6) {
                    out.push('#');
                }
                out.push_str(rest);
                continue;
            }
        }
        out.push_str(line);
    }
    out
}

fn read_ledger(workspace: &Path) -> Result<LedgerFile, String> {
    let text = crate::workspace::read_text_file(workspace, LEDGER_RELATIVE)
        .map_err(|error| format!("无法读取任务账本：{error}"))?;
    let ledger: LedgerFile =
        serde_json::from_str(&text).map_err(|error| format!("任务账本格式无法解析：{error}"))?;
    if ledger.version != 1 {
        return Err("任务账本版本不受支持".to_string());
    }
    Ok(ledger)
}

fn decision_label(decision: &str) -> &'static str {
    match decision.trim() {
        "allowed" => "允许",
        "rejected" => "拒绝",
        "cancelled" => "取消",
        _ => "未知",
    }
}

fn token_count(value: Option<u64>) -> String {
    value.map_or_else(|| "未知".to_string(), |tokens| tokens.to_string())
}

#[tauri::command(async)]
pub fn write_acceptance_sheet(
    backend: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    task_id: String,
    evidence: AcceptanceEvidence,
) -> Result<AcceptanceSheetResult, String> {
    // FR-012: this reads workspace files, runs local git and writes into the
    // workspace. Decide the scope before touching anything local.
    crate::workspace_scope::require_local_scope(&backend)?;
    // FR-002 / FR-015 (audit 2026-12-28): the acceptance sheet reads workspace
    // files, runs git through `review_package` and writes `.siduo`, so an
    // untrusted workspace is refused before any of those side effects.
    crate::workspace_trust::require_trusted(&backend.home, &workspace, "生成验收单")?;
    write_acceptance_sheet_at(Path::new(&workspace), &task_id, &evidence)
}

fn write_acceptance_sheet_at(
    workspace: &Path,
    task_id: &str,
    evidence: &AcceptanceEvidence,
) -> Result<AcceptanceSheetResult, String> {
    write_acceptance_sheet_with_limit(workspace, task_id, evidence, MAX_SHEET_BYTES)
}

fn write_acceptance_sheet_with_limit(
    workspace: &Path,
    task_id: &str,
    evidence: &AcceptanceEvidence,
    max_sheet_bytes: usize,
) -> Result<AcceptanceSheetResult, String> {
    if !workspace.is_dir() {
        return Err("工作区不是目录".to_string());
    }
    let ledger = read_ledger(workspace)?;
    let task = ledger
        .tasks
        .iter()
        .find(|task| task.id == task_id)
        .ok_or_else(|| "任务账本中没有这个任务".to_string())?;
    let base = inline_text(task.base.as_deref(), 40)
        .ok_or_else(|| "任务缺少 base/head，无法生成验收单".to_string())?;
    let head = inline_text(task.head.as_deref(), 40)
        .ok_or_else(|| "任务缺少 base/head，无法生成验收单".to_string())?;
    if base.contains(char::is_whitespace) || head.contains(char::is_whitespace) {
        return Err("base/head 必须是 commit id".to_string());
    }

    // Brief is agent-authored and read read-only through the workspace guard.
    // A missing brief field is a visible gap; an unreadable/escaping path is an
    // error rather than a silent omission (FR-012).
    let brief_raw = match task
        .brief
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(path) => Some(
            crate::workspace::read_text_file(workspace, path)
                .map_err(|error| format!("无法读取任务简报：{error}"))?,
        ),
        None => None,
    };
    let (brief_text, brief_truncated) = match brief_raw.as_deref() {
        Some(text) => {
            let (cut, truncated) = truncate_chars(text.trim(), MAX_BRIEF_CHARS);
            (Some(cut), truncated)
        }
        None => (None, false),
    };
    let brief_for_sheet = brief_text
        .as_deref()
        .map(|text| demote_markdown_headings(text, 2));

    let package = review_package::review_package(workspace, task_id, &base, &head)?;

    let backend_id = inline_text(evidence.backend_id.as_deref(), 80);
    let model = inline_text(evidence.model.as_deref(), 80);
    let session_id = inline_text(evidence.session_id.as_deref(), 80);
    let generated_at = sanitize_timestamp(evidence.generated_at.as_deref());
    let backend_label = backend_id.clone().unwrap_or_else(|| "未知".to_string());
    let model_label = model.clone().unwrap_or_else(|| "未知".to_string());
    let session_label = session_id.clone().unwrap_or_else(|| "未知".to_string());

    let title = inline_text(task.title.as_deref(), 200).unwrap_or_else(|| "未知".to_string());
    let status = inline_text(task.status.as_deref(), 40).unwrap_or_else(|| "未知".to_string());
    let review = inline_text(task.review.as_deref(), 40).unwrap_or_else(|| "未知".to_string());
    let notes = inline_text(task.notes.as_deref(), 400);

    let tool_total = evidence.tools.len();
    let tools: Vec<&AcceptanceTool> = evidence.tools.iter().take(MAX_TOOLS).collect();
    let approval_total = evidence.approvals.len();
    let approvals: Vec<&AcceptanceApproval> =
        evidence.approvals.iter().take(MAX_APPROVALS).collect();

    let observed_test_calls = evidence
        .tools
        .iter()
        .filter(|tool| looks_like_test_command(&tool.title))
        .count();
    let completed_test_calls = evidence
        .tools
        .iter()
        .filter(|tool| {
            looks_like_test_command(&tool.title) && tool.status.eq_ignore_ascii_case("completed")
        })
        .count();
    let incomplete_tools = evidence
        .tools
        .iter()
        .filter(|tool| !tool.status.eq_ignore_ascii_case("completed"))
        .count();
    let missing_outcome = evidence
        .tools
        .iter()
        .filter(|tool| {
            tool.outcome_code
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
        })
        .count();

    let mut unverified: Vec<String> = Vec::new();
    match brief_text.as_deref() {
        None => unverified.push("未提供任务简报：任务契约（目标与验收标准）未知。".to_string()),
        Some(_) => unverified.push(
            "任务契约来自 agent 撰写的任务简报，未独立核验；账本状态与审查结论同样由 agent 维护。"
                .to_string(),
        ),
    }
    if brief_truncated {
        unverified.push(format!(
            "任务简报超过 {MAX_BRIEF_CHARS} 字符，已截断；完整内容见原简报文件。"
        ));
    }
    if package.log_truncated {
        unverified.push("提交列表已截断（上限 64 KiB）。".to_string());
    }
    if package.stat_truncated {
        unverified.push("变更统计已截断（上限 64 KiB）。".to_string());
    }
    if package.diff_truncated {
        unverified
            .push("差异已截断（上限 256 KiB）；本验收单不嵌入完整差异，见审查包。".to_string());
    }
    unverified.push("变更事实仅覆盖 base..head 的已提交内容，不含工作区未提交改动。".to_string());

    if evidence.tools.is_empty() {
        unverified.push("当前会话没有工具调用记录，执行事实未知。".to_string());
    }
    if tool_total > MAX_TOOLS {
        unverified.push(format!(
            "工具调用共 {tool_total} 条，仅保留前 {MAX_TOOLS} 条。"
        ));
    }
    if !evidence.tools.is_empty() {
        if observed_test_calls == 0 {
            unverified.push(
                "未观察到测试类命令（按工具标题关键词启发式匹配 cargo test / npm test / vitest / pytest 等）；测试是否执行未知。"
                    .to_string(),
            );
        } else if completed_test_calls == 0 {
            unverified.push(format!(
                "观察到 {observed_test_calls} 条测试类命令（按标题启发式匹配），但均未完成或失败；测试是否通过未知。"
            ));
        } else {
            unverified.push(format!(
                "观察到 {completed_test_calls} 条已完成的测试类命令（仅按标题启发式匹配），不代表全部测试或全部验证已通过。"
            ));
        }
        if incomplete_tools > 0 {
            unverified.push(format!(
                "有 {incomplete_tools} 条工具调用未完成或失败，详见执行事实。"
            ));
        }
        if missing_outcome > 0 {
            unverified.push(format!(
                "有 {missing_outcome} 条工具调用没有结构化 outcome，其语义结果未知。"
            ));
        }
    }
    unverified.push(
        "司舵未读取进程退出码，也未独立复跑测试；命令级结果只能依据工具状态与后端结构化 outcome。"
            .to_string(),
    );
    unverified.push(
        "执行事实仅来自生成时的当前会话转录（含同一会话内其他任务的调用，未按任务切分）；其他会话与未回传的子代理执行未计入。"
            .to_string(),
    );

    if approval_total == 0 {
        unverified.push(
            "本次运行内未捕获到审批记录（可能无需审批，或审批发生在应用重启前 / 由命令规则自动处理）。"
                .to_string(),
        );
    } else {
        if approval_total > MAX_APPROVALS {
            unverified.push(format!(
                "审批记录共 {approval_total} 条，仅保留前 {MAX_APPROVALS} 条。"
            ));
        }
        unverified.push(
            "审批轨迹仅覆盖本次应用运行内通过审批卡处理的请求；应用重启前的审批与命令规则自动放行/拒绝不在其中。"
                .to_string(),
        );
    }

    match &evidence.usage {
        None => unverified.push("未记录会话用量与成本。".to_string()),
        Some(_) => {
            unverified.push("会话用量与成本来自本地计量，未与 provider 账单核对。".to_string())
        }
    }

    let render_body = |unverified_items: &[String]| -> String {
        let mut body = String::new();
        body.push_str(&format!("# 验收单：{task_id}\n\n"));
        body.push_str(
            "> 这是司舵在本地聚合的交付证据记录，不是正确性证明。每条证据都标注来源；没有观测到的内容保持「未知」。\n\n",
        );
        body.push_str(&format!("- 任务：{title}\n"));
        body.push_str(&format!("- 账本状态：{status}（agent 维护，未独立核验）\n"));
        body.push_str(&format!("- 审查结论：{review}（agent 维护，未独立核验）\n"));
        if let Some(notes) = notes.as_deref() {
            body.push_str(&format!("- 账本备注：{notes}\n"));
        }
        body.push_str(&format!("- 生成时间：{generated_at}\n"));
        body.push_str(&format!("- 应用版本：{}\n", env!("CARGO_PKG_VERSION")));
        body.push_str(&format!("- 后端：{backend_label}\n"));
        body.push_str(&format!("- 模型：{model_label}\n"));
        body.push_str(&format!("- 会话：{session_label}\n\n"));

        body.push_str("## 任务契约（agent 撰写）\n\n");
        match (
            task.brief
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty()),
            brief_for_sheet.as_deref(),
        ) {
            (Some(path), Some(text)) => {
                body.push_str(&format!(
                    "- 来源：任务简报 `{}`（agent 撰写，司舵保持只读）\n\n{text}\n",
                    md_cell(path, 200)
                ));
                if brief_truncated {
                    body.push_str(&format!(
                        "\n[已截断：任务简报超过 {MAX_BRIEF_CHARS} 字符]\n"
                    ));
                }
            }
            _ => {
                body.push_str("未提供任务简报：任务契约缺失，目标与验收标准未知。\n");
            }
        }
        body.push('\n');

        body.push_str("## 变更事实（司舵观测：本地 git）\n\n");
        body.push_str(&format!("- 提交范围：`{base}..{head}`\n"));
        body.push_str(&format!(
            "- 提交列表是否截断：{}\n",
            if package.log_truncated { "是" } else { "否" }
        ));
        body.push_str(&format!(
            "- 变更统计是否截断：{}\n",
            if package.stat_truncated { "是" } else { "否" }
        ));
        body.push_str(&format!(
            "- 差异是否截断：{}（上限 256 KiB；本验收单不嵌入完整差异，见 `.siduo/sdd/reviews/{}.review.md`）\n\n",
            if package.diff_truncated { "是" } else { "否" },
            review_package::safe_task_id(task_id)
        ));
        body.push_str("### 提交\n\n");
        let log = git_section(&package.content, "## 提交\n", "\n\n## 变更统计\n");
        if log.is_empty() {
            body.push_str("未知\n\n");
        } else {
            body.push_str(&format!("{log}\n\n"));
        }
        body.push_str("### 变更统计\n\n");
        let stat = git_section(&package.content, "## 变更统计\n", "\n\n## 差异\n");
        if stat.is_empty() {
            body.push_str("未知\n\n");
        } else {
            body.push_str(&format!("{stat}\n\n"));
        }

        body.push_str("## 执行事实（当前会话转录）\n\n");
        if tools.is_empty() {
            body.push_str("当前会话没有工具调用记录——执行事实未知。\n\n");
        } else {
            body.push_str(&format!(
                "工具调用共 {tool_total} 条，本表保留前 {} 条。仅含标题、状态与后端结构化 outcome，不含工具输出正文。\n\n",
                tools.len()
            ));
            body.push_str(
                "| # | 工具/命令 | 状态 | 结构化 outcome | 来源 |\n|---|---|---|---|---|\n",
            );
            for (index, tool) in tools.iter().enumerate() {
                let title_cell = md_cell(&tool.title, MAX_INLINE_CHARS);
                let title_cell = if title_cell.is_empty() {
                    "（无标题）".to_string()
                } else {
                    title_cell
                };
                let kind = inline_text(tool.tool_kind.as_deref(), 40);
                let title_with_kind = match kind {
                    Some(kind) => format!("{title_cell}（kind: {}）", md_cell(&kind, 40)),
                    None => title_cell,
                };
                let status_cell =
                    inline_text(Some(&tool.status), 40).unwrap_or_else(|| "未知".to_string());
                let outcome_code = inline_text(tool.outcome_code.as_deref(), 40);
                let has_outcome = outcome_code.is_some();
                let outcome_cell = match outcome_code {
                    Some(code) => match tool.retryable {
                        Some(retryable) => {
                            format!("{}（retryable: {retryable}）", md_cell(&code, 40))
                        }
                        None => md_cell(&code, 40),
                    },
                    None => "未提供".to_string(),
                };
                let source = if status_cell != "未知" || has_outcome {
                    "司舵观测（ACP 工具事件）"
                } else {
                    "未知"
                };
                body.push_str(&format!(
                    "| {} | {} | {} | {} | {source} |\n",
                    index + 1,
                    title_with_kind,
                    md_cell(&status_cell, 40),
                    outcome_cell
                ));
            }
            body.push('\n');
        }

        body.push_str("### 用量（会话本地计量）\n\n");
        match &evidence.usage {
            Some(usage) => {
                body.push_str(&format!(
                    "- 输入 tokens：{}\n",
                    token_count(usage.input_tokens)
                ));
                body.push_str(&format!(
                    "- 输出 tokens：{}\n",
                    token_count(usage.output_tokens)
                ));
                body.push_str(&format!(
                    "- 总 tokens：{}\n",
                    token_count(usage.total_tokens)
                ));
                let cost_known = usage.cost_known.unwrap_or(false);
                let cost = match (cost_known, usage.cost) {
                    (true, Some(cost)) => format!("{cost:.4}"),
                    _ => "未知".to_string(),
                };
                body.push_str(&format!("- 成本：{cost}\n\n"));
            }
            None => body.push_str("未记录会话用量与成本。\n\n"),
        }

        body.push_str("## 审批轨迹（本次运行内捕获）\n\n");
        if approvals.is_empty() {
            body.push_str("本次运行内未捕获到审批记录（可能无需审批，或审批发生在应用重启前 / 由命令规则自动处理）。\n\n");
        } else {
            body.push_str(&format!(
                "仅包含本次应用运行内通过审批卡处理的请求（共 {} 条）。\n\n",
                approval_total
            ));
            for approval in &approvals {
                let title_cell = md_cell(&approval.title, MAX_INLINE_CHARS);
                let title_cell = if title_cell.is_empty() {
                    "（无标题）".to_string()
                } else {
                    title_cell
                };
                let option_kind = inline_text(approval.option_kind.as_deref(), 60);
                let option = option_kind
                    .map(|kind| format!("；选项：{}", md_cell(&kind, 60)))
                    .unwrap_or_default();
                let at = sanitize_timestamp_chars(approval.at.as_deref());
                let at = if at.is_empty() {
                    "未知".to_string()
                } else {
                    at
                };
                body.push_str(&format!(
                    "- {} — \"{}\"{}；时间：{at}；来源：会话审批记录\n",
                    decision_label(&approval.decision),
                    title_cell,
                    option
                ));
            }
            body.push('\n');
        }

        body.push_str("## 未验证清单\n\n");
        for item in unverified_items {
            body.push_str(&format!("- {item}\n"));
        }
        body.push_str(
            "\n> 验收单不验证工具输出正文，不独立复跑测试，也不证明最终工作树状态；未列出的验证同样可能是未知。\n\n",
        );
        body
    };

    let mut body = render_body(&unverified);
    let mut body_truncated = false;
    if body.len() > max_sheet_bytes {
        unverified.push(format!("验收单正文超过 {max_sheet_bytes} 字节，已截断。"));
        body = render_body(&unverified);
        let (cut, cut_happened) = truncate_bytes_at_boundary(&body, max_sheet_bytes);
        body = cut;
        body_truncated = cut_happened;
        if body_truncated {
            body.push_str(&format!(
                "\n\n[已截断：验收单正文超过 {max_sheet_bytes} 字节]\n"
            ));
        }
    }

    let fingerprint = sha256_hex(body.as_bytes());
    let fingerprint_section = format!(
        "## 生成指纹\n\n- 算法：SHA-256（对 `## 生成指纹` 之前的全部正文 UTF-8 字节计算）\n- 内容指纹：`{fingerprint}`\n- 应用版本：{}\n- 后端：{backend_label}\n- 模型：{model_label}\n- 生成时间：{generated_at}\n\n> 该指纹仅用于检测验收单内容是否与生成时一致，是完整性摘要，不是数字签名，也不证明任务正确、完整或合规。\n",
        env!("CARGO_PKG_VERSION")
    );
    let content = format!("{body}{fingerprint_section}");

    let file_name = format!("{}.evidence.md", review_package::safe_task_id(task_id));
    let relative = format!(".siduo/sdd/reviews/{file_name}");
    let (bytes, artifact) = review_package::write_review_artifact(
        workspace,
        &relative,
        content.as_bytes(),
        "acceptance-sheet",
    )?;

    Ok(AcceptanceSheetResult {
        path: relative,
        bytes,
        truncated: package.truncated || brief_truncated || body_truncated,
        unverified: unverified.len(),
        fingerprint,
        artifact,
    })
}

/// Extracts one section from the review package rendered by `review_package`.
fn git_section<'a>(package_content: &'a str, start: &str, end: &str) -> &'a str {
    let Some(from) = package_content.find(start) else {
        return "";
    };
    let rest = &package_content[from + start.len()..];
    let Some(to) = rest.find(end) else {
        return rest.trim();
    };
    rest[..to].trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn export_face_counts_rewritten_cells() {
        // Other tests redact in parallel and bump the same counter, so look for
        // a window in which clean text moves nothing.
        let mut clean_windows = 0;
        for _ in 0..50 {
            let before = crate::governance::audit::redaction_hits_by_face()[2];
            assert_eq!(
                inline_text(Some("plain value"), 80).as_deref(),
                Some("plain value")
            );
            if crate::governance::audit::redaction_hits_by_face()[2] == before {
                clean_windows += 1;
            }
        }
        assert!(
            clean_windows > 0,
            "clean text must not count as an export-face hit"
        );
        let before = crate::governance::audit::redaction_hits_by_face()[2];
        md_cell("token ghp_1234567890abcdefghijklmnopqrstuvwxyz", 80);
        assert!(
            crate::governance::audit::redaction_hits_by_face()[2] > before,
            "a rewritten cell must be counted"
        );
    }

    fn unique_root() -> PathBuf {
        // Windows `SystemTime::now()` can return the same tick for tests that
        // start in parallel; a process-local sequence keeps temp roots unique.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "siduo-acceptance-sheet-{}-{}-{}",
            std::process::id(),
            sequence,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn git(root: &Path, args: &[&str]) -> String {
        let output = crate::platform::quiet_command("git")
            .arg("-C")
            .arg(root)
            .args([
                "-c",
                "user.name=Siduo Test",
                "-c",
                "user.email=test@siduo.local",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    struct Repo {
        root: PathBuf,
        base: String,
        head: String,
    }

    fn repo_with_task(task: serde_json::Value, brief: Option<&str>) -> Repo {
        let root = unique_root();
        fs::create_dir_all(&root).unwrap();
        git(&root, &["init"]);
        fs::write(root.join("a.txt"), "one\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-m", "first"]);
        let base = git(&root, &["rev-parse", "HEAD"]);
        fs::write(root.join("a.txt"), "two\n").unwrap();
        git(&root, &["commit", "-am", "second"]);
        let head = git(&root, &["rev-parse", "HEAD"]);
        let sdd = root.join(".siduo/sdd");
        fs::create_dir_all(sdd.join("tasks")).unwrap();
        fs::write(
            sdd.join("ledger.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "version": 1,
                "tasks": [task]
            }))
            .unwrap(),
        )
        .unwrap();
        if let Some(text) = brief {
            fs::write(sdd.join("tasks/1.brief.md"), text).unwrap();
        }
        Repo { root, base, head }
    }

    fn task(id: &str, base: &str, head: &str, brief: Option<&str>) -> serde_json::Value {
        let mut value = serde_json::json!({
            "id": id,
            "title": "Ship the prototype",
            "status": "done",
            "review": "pending",
            "base": base,
            "head": head,
        });
        if let Some(brief) = brief {
            value["brief"] = serde_json::Value::String(brief.to_string());
        }
        value
    }

    fn sample_evidence() -> AcceptanceEvidence {
        AcceptanceEvidence {
            backend_id: Some("bundled".to_string()),
            model: Some("deepseek-chat".to_string()),
            session_id: Some("session-1".to_string()),
            tools: vec![AcceptanceTool {
                title: "Shell: cargo test --lib".to_string(),
                status: "completed".to_string(),
                tool_kind: Some("execute".to_string()),
                outcome_code: Some("ok".to_string()),
                retryable: Some(false),
            }],
            approvals: vec![AcceptanceApproval {
                title: "Shell: cargo test".to_string(),
                decision: "allowed".to_string(),
                option_kind: Some("allow_once".to_string()),
                at: Some("2026-12-26T00:00:00Z".to_string()),
            }],
            usage: Some(AcceptanceUsage {
                input_tokens: Some(10),
                output_tokens: Some(20),
                total_tokens: Some(30),
                cost: Some(0.0123),
                cost_known: Some(true),
            }),
            generated_at: Some("2026-12-26T00:00:00Z".to_string()),
        }
    }

    fn recompute_fingerprint(content: &str) -> String {
        let index = content
            .find("## 生成指纹")
            .expect("fingerprint section exists");
        sha256_hex(&content.as_bytes()[..index])
    }

    #[test]
    fn writes_all_sections_with_a_recomputable_fingerprint() {
        let repo = repo_with_task(
            serde_json::json!({
                "id": "task-1",
                "title": "Ship the prototype",
                "status": "done",
                "review": "pending",
                "base": "placeholder",
                "head": "placeholder",
                "brief": ".siduo/sdd/tasks/1.brief.md"
            }),
            Some("# Goal\n\nShip the acceptance sheet.\n"),
        );
        // Rewrite the ledger now that the real commit ids exist.
        let ledger_path = repo.root.join(".siduo/sdd/ledger.json");
        let ledger_before = serde_json::to_string_pretty(&serde_json::json!({
            "version": 1,
            "tasks": [task("task-1", &repo.base, &repo.head, Some(".siduo/sdd/tasks/1.brief.md"))]
        }))
        .unwrap();
        fs::write(&ledger_path, &ledger_before).unwrap();
        let brief_path = repo.root.join(".siduo/sdd/tasks/1.brief.md");
        let brief_before = fs::read_to_string(&brief_path).unwrap();

        let result = write_acceptance_sheet_at(&repo.root, "task-1", &sample_evidence()).unwrap();

        assert_eq!(result.path, ".siduo/sdd/reviews/task-1.evidence.md");
        let written = fs::read_to_string(repo.root.join(&result.path)).unwrap();
        assert_eq!(result.bytes, written.len());
        assert_eq!(result.artifact.name, "task-1.evidence.md");
        assert_eq!(result.artifact.media_type, "text/markdown");
        assert_eq!(result.artifact.producer, "acceptance-sheet");
        assert_eq!(
            result.artifact.artifact_id,
            format!("artifact:task-1.evidence.md:{}", result.artifact.sha256)
        );
        assert!(!result.truncated);
        for section in [
            "## 任务契约（agent 撰写）",
            "## 变更事实（司舵观测：本地 git）",
            "## 执行事实（当前会话转录）",
            "## 审批轨迹（本次运行内捕获）",
            "## 未验证清单",
            "## 生成指纹",
        ] {
            assert!(written.contains(section), "missing section: {section}");
        }
        assert!(written.contains("Ship the acceptance sheet."));
        assert!(
            written.contains("### Goal"),
            "brief headings should nest under the contract section"
        );
        assert!(!written.contains("\n# Goal\n"));
        assert!(written.contains("Shell: cargo test --lib"));
        assert!(written.contains("允许"));
        assert!(written.contains("deepseek-chat"));
        assert!(written.contains(env!("CARGO_PKG_VERSION")));
        assert!(written.contains("不是正确性证明"));
        assert_eq!(result.fingerprint.len(), 64);
        assert_eq!(recompute_fingerprint(&written), result.fingerprint);
        assert!(written.contains(&result.fingerprint));
        assert_eq!(fs::read_to_string(&ledger_path).unwrap(), ledger_before);
        assert_eq!(fs::read_to_string(&brief_path).unwrap(), brief_before);
        fs::remove_dir_all(&repo.root).ok();
    }

    #[test]
    fn surfaces_missing_brief_approvals_outcomes_and_usage_as_gaps() {
        let repo = repo_with_task(
            serde_json::json!({
                "id": "task-1",
                "title": "Ship the prototype",
                "status": "in_progress",
                "base": "placeholder",
                "head": "placeholder"
            }),
            None,
        );
        let base = repo.base.clone();
        let head = repo.head.clone();
        fs::write(
            repo.root.join(".siduo/sdd/ledger.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "version": 1,
                "tasks": [task("task-1", &base, &head, None)]
            }))
            .unwrap(),
        )
        .unwrap();
        let evidence = AcceptanceEvidence {
            tools: vec![AcceptanceTool {
                title: "Shell: rm -rf build".to_string(),
                status: "failed".to_string(),
                ..AcceptanceTool::default()
            }],
            generated_at: Some("2026-12-26T00:00:00Z".to_string()),
            ..AcceptanceEvidence::default()
        };

        let result = write_acceptance_sheet_at(&repo.root, "task-1", &evidence).unwrap();
        let written = fs::read_to_string(repo.root.join(&result.path)).unwrap();

        assert!(written.contains("未提供任务简报"));
        assert!(written.contains("未捕获到审批记录"));
        assert!(written.contains("未观察到测试类命令"));
        assert!(written.contains("没有结构化 outcome"));
        assert!(written.contains("未完成或失败"));
        assert!(written.contains("未记录会话用量与成本"));
        assert!(written.contains("| failed | 未提供 |"));
        assert!(result.unverified >= 6, "unverified = {}", result.unverified);
        assert_eq!(recompute_fingerprint(&written), result.fingerprint);
        fs::remove_dir_all(&repo.root).ok();
    }

    #[test]
    fn caps_lists_brief_and_sanitizes_table_cells() {
        let long_brief = "b".repeat(MAX_BRIEF_CHARS + 500);
        let repo = repo_with_task(
            serde_json::json!({
                "id": "task-1",
                "title": "Ship the prototype",
                "status": "done",
                "review": "pending",
                "base": "placeholder",
                "head": "placeholder",
                "brief": ".siduo/sdd/tasks/1.brief.md"
            }),
            Some(&long_brief),
        );
        let base = repo.base.clone();
        let head = repo.head.clone();
        fs::write(
            repo.root.join(".siduo/sdd/ledger.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "version": 1,
                "tasks": [task("task-1", &base, &head, Some(".siduo/sdd/tasks/1.brief.md"))]
            }))
            .unwrap(),
        )
        .unwrap();
        let mut evidence = sample_evidence();
        evidence.tools = (0..(MAX_TOOLS + 5))
            .map(|index| AcceptanceTool {
                title: format!("bad|title\nnext line {index}"),
                status: "completed".to_string(),
                outcome_code: Some("ok".to_string()),
                ..AcceptanceTool::default()
            })
            .collect();
        evidence.approvals = (0..(MAX_APPROVALS + 5))
            .map(|index| AcceptanceApproval {
                title: format!("Approval {index}"),
                decision: "allowed".to_string(),
                ..AcceptanceApproval::default()
            })
            .collect();

        let result = write_acceptance_sheet_at(&repo.root, "task-1", &evidence).unwrap();
        let written = fs::read_to_string(repo.root.join(&result.path)).unwrap();

        assert!(result.truncated);
        assert!(written.contains("仅保留前 200 条"));
        assert!(written.contains("仅保留前 100 条"));
        assert!(written.contains("任务简报超过 12000 字符"));
        assert!(written.contains("[已截断：任务简报超过 12000 字符]"));
        // Newlines are collapsed and pipes escaped, so a title cannot forge a row.
        assert!(!written.contains("bad|title\nnext"));
        assert!(written.contains("bad\\|title next line 0"));
        assert_eq!(recompute_fingerprint(&written), result.fingerprint);
        fs::remove_dir_all(&repo.root).ok();
    }

    #[test]
    fn truncates_the_whole_body_at_the_configured_limit() {
        let repo = repo_with_task(
            serde_json::json!({
                "id": "task-1",
                "title": "Ship the prototype",
                "status": "done",
                "review": "pending",
                "base": "placeholder",
                "head": "placeholder",
                "brief": ".siduo/sdd/tasks/1.brief.md"
            }),
            Some("brief text"),
        );
        let base = repo.base.clone();
        let head = repo.head.clone();
        fs::write(
            repo.root.join(".siduo/sdd/ledger.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "version": 1,
                "tasks": [task("task-1", &base, &head, Some(".siduo/sdd/tasks/1.brief.md"))]
            }))
            .unwrap(),
        )
        .unwrap();

        let result =
            write_acceptance_sheet_with_limit(&repo.root, "task-1", &sample_evidence(), 600)
                .unwrap();
        let written = fs::read_to_string(repo.root.join(&result.path)).unwrap();

        assert!(result.truncated);
        assert!(written.contains("已截断"));
        assert!(result.unverified >= 1);
        let body_end = written.find("## 生成指纹").unwrap();
        assert!(body_end <= 700, "body_end = {body_end}");
        assert_eq!(result.bytes, written.len());
        assert_eq!(recompute_fingerprint(&written), result.fingerprint);
        fs::remove_dir_all(&repo.root).ok();
    }

    #[test]
    fn refuses_a_brief_outside_the_workspace_without_writing() {
        let root = unique_root();
        fs::create_dir_all(&root).unwrap();
        git(&root, &["init"]);
        fs::write(root.join("a.txt"), "one\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-m", "first"]);
        let base = git(&root, &["rev-parse", "HEAD"]);
        fs::write(root.join("a.txt"), "two\n").unwrap();
        git(&root, &["commit", "-am", "second"]);
        let head = git(&root, &["rev-parse", "HEAD"]);
        let outside = std::env::temp_dir().join(format!(
            "{}-outside.md",
            root.file_name().unwrap().to_string_lossy()
        ));
        fs::write(&outside, "outside secret").unwrap();
        let relative = format!("../{}", outside.file_name().unwrap().to_string_lossy());
        let sdd = root.join(".siduo/sdd");
        fs::create_dir_all(&sdd).unwrap();
        let ledger_before = serde_json::to_string_pretty(&serde_json::json!({
            "version": 1,
            "tasks": [task("task-1", &base, &head, Some(&relative))]
        }))
        .unwrap();
        fs::write(sdd.join("ledger.json"), &ledger_before).unwrap();

        let error = write_acceptance_sheet_at(&root, "task-1", &sample_evidence()).unwrap_err();
        assert!(error.contains("任务简报"), "{error}");
        assert!(!root.join(".siduo/sdd/reviews/task-1.evidence.md").exists());
        assert_eq!(
            fs::read_to_string(sdd.join("ledger.json")).unwrap(),
            ledger_before
        );
        fs::remove_file(&outside).ok();
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn sanitizes_task_ids_and_never_overwrites_the_review_package() {
        let repo = repo_with_task(
            serde_json::json!({
                "id": "placeholder",
                "title": "Ship the prototype",
                "status": "done",
                "base": "placeholder",
                "head": "placeholder"
            }),
            None,
        );
        let base = repo.base.clone();
        let head = repo.head.clone();
        fs::write(
            repo.root.join(".siduo/sdd/ledger.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "version": 1,
                "tasks": [task("a/b c", &base, &head, None)]
            }))
            .unwrap(),
        )
        .unwrap();
        let reviews = repo.root.join(".siduo/sdd/reviews");
        fs::create_dir_all(&reviews).unwrap();
        let review_path = reviews.join("a-b-c.review.md");
        fs::write(&review_path, "hand-written review").unwrap();

        let result = write_acceptance_sheet_at(&repo.root, "a/b c", &sample_evidence()).unwrap();

        assert_eq!(result.path, ".siduo/sdd/reviews/a-b-c.evidence.md");
        assert_eq!(
            fs::read_to_string(&review_path).unwrap(),
            "hand-written review"
        );
        assert!(repo.root.join(&result.path).is_file());
        fs::remove_dir_all(&repo.root).ok();
    }

    #[test]
    fn rejects_a_task_without_base_or_head_and_a_missing_ledger() {
        let repo = repo_with_task(
            serde_json::json!({
                "id": "task-1",
                "title": "Ship the prototype",
                "status": "done"
            }),
            None,
        );
        let error =
            write_acceptance_sheet_at(&repo.root, "task-1", &sample_evidence()).unwrap_err();
        assert!(error.contains("base/head"), "{error}");
        fs::remove_dir_all(&repo.root).ok();

        let empty = unique_root();
        fs::create_dir_all(&empty).unwrap();
        let error = write_acceptance_sheet_at(&empty, "task-1", &sample_evidence()).unwrap_err();
        assert!(error.contains("任务账本"), "{error}");
        fs::remove_dir_all(&empty).ok();
    }

    #[test]
    fn fingerprint_changes_when_the_body_changes() {
        let repo = repo_with_task(
            serde_json::json!({
                "id": "task-1",
                "title": "Ship the prototype",
                "status": "done",
                "review": "pending",
                "base": "placeholder",
                "head": "placeholder"
            }),
            None,
        );
        let base = repo.base.clone();
        let head = repo.head.clone();
        fs::write(
            repo.root.join(".siduo/sdd/ledger.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "version": 1,
                "tasks": [task("task-1", &base, &head, None)]
            }))
            .unwrap(),
        )
        .unwrap();
        let mut first = sample_evidence();
        first.model = Some("model-a".to_string());
        let mut second = first.clone();
        second.model = Some("model-b".to_string());

        let one = write_acceptance_sheet_at(&repo.root, "task-1", &first).unwrap();
        let two = write_acceptance_sheet_at(&repo.root, "task-1", &second).unwrap();

        assert_ne!(one.fingerprint, two.fingerprint);
        assert_ne!(one.artifact.artifact_id, two.artifact.artifact_id);
        assert_eq!(
            two.artifact.supersedes.as_deref(),
            Some(one.artifact.artifact_id.as_str())
        );
        let written = fs::read_to_string(repo.root.join(&two.path)).unwrap();
        assert!(written.contains("model-b"));
        assert_eq!(recompute_fingerprint(&written), two.fingerprint);
        fs::remove_dir_all(&repo.root).ok();
    }

    #[test]
    fn formats_utc_timestamps_without_a_date_crate() {
        assert_eq!(utc_iso_from_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_iso_from_unix(946_684_800), "2000-01-01T00:00:00Z");
        assert_eq!(utc_iso_from_unix(1_798_243_200), "2026-12-26T00:00:00Z");
    }

    #[test]
    fn demotes_brief_headings_outside_code_fences() {
        let brief = "# Title\n\n## Goal\n\n```bash\n# not a heading\n## also not\n```\n\n~~~\n# still code\n~~~\n\n### Details\n";
        let demoted = demote_markdown_headings(brief, 2);
        assert!(demoted.contains("### Title\n"));
        assert!(demoted.contains("#### Goal\n"));
        assert!(demoted.contains("```bash\n# not a heading\n## also not\n```"));
        assert!(demoted.contains("~~~\n# still code\n~~~"));
        assert!(demoted.ends_with("##### Details"));
        assert!(!demoted.contains("\n# Title\n"));
    }

    #[test]
    fn redacts_secret_patterns_from_titles_and_notes() {
        let repo = repo_with_task(
            serde_json::json!({
                "id": "task-1",
                "title": "Ship the prototype",
                "status": "done",
                "review": "pending",
                "base": "placeholder",
                "head": "placeholder"
            }),
            None,
        );
        let base = repo.base.clone();
        let head = repo.head.clone();
        fs::write(
            repo.root.join(".siduo/sdd/ledger.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "version": 1,
                "tasks": [task("task-1", &base, &head, None)]
            }))
            .unwrap(),
        )
        .unwrap();
        let token = format!("ghp_{}", "A".repeat(36));
        let mut evidence = sample_evidence();
        evidence.tools.push(AcceptanceTool {
            title: format!("Shell: export GITHUB_TOKEN={token}"),
            status: "completed".to_string(),
            outcome_code: Some("ok".to_string()),
            ..AcceptanceTool::default()
        });

        let result = write_acceptance_sheet_at(&repo.root, "task-1", &evidence).unwrap();
        let written = fs::read_to_string(repo.root.join(&result.path)).unwrap();

        assert!(!written.contains(&token), "raw token leaked into the sheet");
        assert!(written.contains(&"*".repeat(token.len())));
        assert_eq!(recompute_fingerprint(&written), result.fingerprint);
        fs::remove_dir_all(&repo.root).ok();
    }

    #[test]
    #[ignore = "local dogfood helper; set SIDUO_ACCEPTANCE_DOGFOOD_DIR and SIDUO_ACCEPTANCE_DOGFOOD_EVIDENCE"]
    fn dogfood_acceptance_sheet() {
        let Some(dir) = std::env::var_os("SIDUO_ACCEPTANCE_DOGFOOD_DIR") else {
            return;
        };
        let workspace = PathBuf::from(dir);
        let task_id =
            std::env::var("SIDUO_ACCEPTANCE_DOGFOOD_TASK").unwrap_or_else(|_| "task-1".to_string());
        let evidence_path = std::env::var("SIDUO_ACCEPTANCE_DOGFOOD_EVIDENCE")
            .expect("SIDUO_ACCEPTANCE_DOGFOOD_EVIDENCE must point to a JSON evidence file");
        let evidence: AcceptanceEvidence =
            serde_json::from_str(&fs::read_to_string(evidence_path).expect("read evidence file"))
                .expect("parse evidence file");

        let result = write_acceptance_sheet_at(&workspace, &task_id, &evidence)
            .expect("write acceptance sheet");
        if std::env::var_os("SIDUO_ACCEPTANCE_DOGFOOD_REVIEW").is_some() {
            let ledger = read_ledger(&workspace).expect("read ledger");
            let task = ledger
                .tasks
                .iter()
                .find(|task| task.id == task_id)
                .expect("task exists");
            let base = task.base.as_deref().expect("base");
            let head = task.head.as_deref().expect("head");
            let package = review_package::review_package(&workspace, &task_id, base, head)
                .expect("review package");
            review_package::write_review_artifact(
                &workspace,
                &package.relative,
                package.content.as_bytes(),
                "review-package",
            )
            .expect("write review package");
            println!("DOGFOOD_REVIEW={}", package.relative);
        }
        println!(
            "DOGFOOD_RESULT={}",
            serde_json::to_string(&result).expect("serialize result")
        );
    }
}
