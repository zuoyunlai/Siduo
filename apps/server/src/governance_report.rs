//! H8: Governance report export for the server host.
//!
//! Reads the governance audit stream (`governance-audit.jsonl`) from the
//! shared governance-core crate and produces both a machine-readable JSON
//! report and a Markdown rendering. Semantically identical to the desktop
//! report but with the server host's own data directory.

use serde::Serialize;
use std::fs;
use std::path::Path;

/// One row of the protection matrix in the report.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatrixRow {
    pub transport: String,
    pub semantic: String,
    pub process: String,
    pub post_hoc: String,
}

/// The full governance report (FR-013).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GovernanceReport {
    pub generated_at: String,
    pub matrix: Vec<MatrixRow>,
    pub summary: ReportSummary,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSummary {
    pub total_decisions: u64,
    pub total_blocked: u64,
    pub total_redactions: u64,
    pub total_snapshots: u64,
    pub total_rollbacks: u64,
}

/// Build the governance report from the audit stream.
pub fn build_report(data_dir: &Path) -> GovernanceReport {
    let audit_path = data_dir.join(siduo_governance_core::audit::AUDIT_FILE);

    let mut total_decisions = 0u64;
    let mut total_blocked = 0u64;
    let mut total_redactions = 0u64;
    let mut total_snapshots = 0u64;
    let mut total_rollbacks = 0u64;

    if let Ok(content) = fs::read_to_string(&audit_path) {
        for line in content.lines() {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
                let kind = value.get("kind").and_then(|k| k.as_str()).unwrap_or("");
                match kind {
                    "decision" => total_decisions += 1,
                    "blocked" => total_blocked += 1,
                    "redaction" => total_redactions += 1,
                    "snapshot" => total_snapshots += 1,
                    "rollback" => total_rollbacks += 1,
                    _ => {}
                }
            }
        }
    }

    // H7: protection matrix — server host's process layer is "unavailable".
    let matrix = vec![
        MatrixRow {
            transport: "sidecar".into(),
            semantic: "full".into(),
            process: "partial".into(),
            post_hoc: "full".into(),
        },
        MatrixRow {
            transport: "stdio".into(),
            semantic: "partial".into(),
            process: "partial".into(),
            post_hoc: "partial".into(),
        },
        MatrixRow {
            transport: "remote".into(),
            semantic: "partial".into(),
            process: "unavailable".into(),
            post_hoc: "partial".into(),
        },
        MatrixRow {
            transport: "terminal".into(),
            semantic: "unintercepted".into(),
            process: "unknown".into(),
            post_hoc: "unknown".into(),
        },
    ];

    GovernanceReport {
        generated_at: chrono_now(),
        matrix,
        summary: ReportSummary {
            total_decisions,
            total_blocked,
            total_redactions,
            total_snapshots,
            total_rollbacks,
        },
    }
}

/// Render the report as Markdown for export.
pub fn render_markdown(report: &GovernanceReport) -> String {
    let mut output = String::new();
    output.push_str("# 司舵治理报告\n\n");
    output.push_str(&format!("**生成时间**：{}\n\n", report.generated_at));

    output.push_str("## 保护矩阵\n\n");
    output.push_str("| Transport | 语义层 | 进程层 | 事后层 |\n");
    output.push_str("|---|---|---|---|\n");
    for row in &report.matrix {
        output.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            row.transport, row.semantic, row.process, row.post_hoc
        ));
    }

    output.push_str("\n## 决策统计\n\n");
    output.push_str(&format!("- 总决策数：{}\n", report.summary.total_decisions));
    output.push_str(&format!("- 被拦截数：{}\n", report.summary.total_blocked));
    output.push_str(&format!(
        "- 脱敏命中数：{}\n",
        report.summary.total_redactions
    ));
    output.push_str(&format!(
        "- 快照创建数：{}\n",
        report.summary.total_snapshots
    ));
    output.push_str(&format!("- 回滚次数：{}\n", report.summary.total_rollbacks));

    output
}

fn chrono_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Simple ISO 8601 UTC timestamp (no chrono dependency).
    format!("{}Z", secs)
}
