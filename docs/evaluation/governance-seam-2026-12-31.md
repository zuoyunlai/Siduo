# 治理缝隙补丁 0081 与 0006/0076 退场（2026-12-31）

- 涉及改动：`patches/goose/0006-command-policy.patch`、`0076-command-policy-hardening.patch` 删除；新增 `patches/goose/0081-always-report-tool-approval.patch`
- 触发门禁：`node scripts/check-model-surface.mjs --strict` 把 `patches/goose/*` 中文件名含 `tool` 的补丁归为「goose prompt / tool schema」面

## 改了什么（模型可见部分）

1. `0081` 让已注册的 `shell` 工具（`shell` 与 `developer__shell`，按 `goose_extension=developer` 的结构化身份识别，且仅在宿主注入 `SIDUO_GOVERNANCE_SEAM=1` 时生效）在 Auto / Approve / SmartApprove 三种模式下都返回 `RequireApproval`，由 ACP 客户端（宿主治理网关）裁决。它不写系统提示、不改工具描述、不改任何 schema，也不注入上下文；其它平台工具与 `!` 直执行保持上游路径，不被拦截。
2. 0006/0076 删除后，被拒绝的调用回到模型时是上游的通用拒绝文本（`DECLINED_RESPONSE`），不再带 0006 的 `Command policy forbids this command: … (rule: …)`。拒绝语义不变（工具仍返回错误、模型仍知道命令未执行），只是文本更短、且统一由宿主裁决产生。

## 为什么没有跑真实模型评测

- 本机没有可用于批量评测的 provider 凭据；真机评测需要启动司舵 + 内置 sidecar 跑真实会话，属于 `docs/specs/tool-governance-gateway/TECH.md`「实现状态（G4）」列出的**未验证项**，本轮未执行，不得写成已通过。
- 该改动不触碰提示词、工具 schema 与上下文装配，只改变「审批请求是否发出」与「拒绝文本来源」；按 `docs/model-visible-surface.md`「评测不可行（缺 provider、纯机械改动）」条款记录原因。

## 可自动化的替代证据

- `scripts/check-policy-parity.mjs`：50 条向量（5 条上游 #11399 基线 + 18 条旧 DIRECT + git/find/robocopy 结构化 + 安全命令），断言宿主求值器逐条命中、方向不比上游更松、规则单一来源、补丁目录无求值入口。
- `governance::policy::tests::host_vectors_match_the_evaluator`（Rust，真实求值器）。
- `governance::bridge::tests::allowed_sidecar_requests_are_answered_with_allow_once` 与 `allowed_external_and_remote_requests_keep_human_approval_without_allow_always`：只有内置 sidecar 自动放行，外部后端连 `allow_always` 选项都拿不到。
- `permission::permission_inspector::siduo_seam_tests::{registered_shell_calls_require_approval_in_every_mode, without_the_host_flag_shell_calls_keep_their_upstream_decision}`（sidecar 侧，三种模式都上报；未设宿主开关时保持上游行为）。

## 结论

保留 `0081` 并维持 0006/0076 删除；真实模型会话的成功率/工具失败率/轮数/成本指标**未采集**，需在具备 provider 的环境按上表步骤补跑后再评估是否需要调整拒绝文本。
