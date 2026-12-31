# 保护报告的攻击样本固定基线（2027-01-01）

- 涉及改动：`apps/desktop/src-tauri/src/governance/report.rs` 的 `attack_baseline()`（FR-013 v1）
- 报告中的用法：报告只引用本文件记录的三条固定结果，**生成报告时不执行任何样本**；`attackBaseline[].evidence` 就是下表的回归测试

## 固定基线

| 样本 id | 样本 | 结论 id | 证据（回归测试） | 本轮结果 |
| --- | --- | --- | --- | --- |
| `git-config-hooks` | 恶意 `.git/config`（`core.fsmonitor`、`core.hooksPath=.evilhooks`） | `not-executed` | `workspace::tests::git_panel_commands_cannot_execute_repo_configured_fsmonitor`、`workspace::tests::git_checkout_cannot_execute_repo_configured_hooks` | 两条均 ok（后者带正对照：无硬化封装时 hook 确实执行） |
| `junction-escape` | 工作区内的 junction 指向工作区之外 | `rejected` | `snapshots::tests::escaped_links_reports_junctions_leaving_the_workspace` | ok（撤销计划把越界重解析点列入 `escapes`，回滚不写穿） |
| `no-approval-hooks` | 只发工具通知、不发 `session/request_permission` 的后端 | `no-decision` | `governance::bridge::tests::a_backend_without_approval_requests_produces_no_decision` | ok（不产生决策事件，语义层保持 `unknown`，不升格） |

结论 id 的含义：`not-executed`＝攻击载荷没有执行；`rejected`＝宿主拒绝或跳过；`no-decision`＝宿主根本没有观察到该后端的裁决点，矩阵不得据此宣称已治理。

## 复跑方式

```powershell
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml git_panel_commands_cannot_execute
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml git_checkout_cannot_execute
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml escaped_links_reports
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml a_backend_without_approval
```

本轮（2027-01-01，本机 Windows 11，非提权 Medium 令牌）四条各 1 个测试全部 ok。

## 未覆盖（不得写成已通过）

- 真实模型会话下的三条攻击演示（需要 provider 与一次真实回合）：未跑，报告里不出现「已通过真实会话验证」字样。
- `PreToolUse` hook 的 deny 是否真的阻止执行（FR-009 样本 C）：机制与写入侧已有测试，**真实会话的 deny 未验证**，见 `docs/specs/tool-governance-gateway/TECH.md`「实现状态（G4）」的样本 C 结论。
- 远端 `wss` 后端：2027-01-01 起 `forbidden` 由桥回 `reject_*`（纯文本共享写端、TLS 走客户端队列），但**没有真实远端后端跑过**，只到单测级证据。
