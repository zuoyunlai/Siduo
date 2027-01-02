# 0081 缝隙：产物重建与断言修正的评测说明（2027-01-01）

- 涉及改动：`patches/goose/0081-always-report-tool-approval.patch`
- 命中模型可见面门禁的原因：文件名含 `tool`/`approval`，被 `scripts/check-model-surface.mjs` 归入「goose prompt / tool schema」面。

## 改动内容

1. 该补丁本身**没有新增或改写任何 prompt、tool schema、上下文装配**：它只在 `permission_inspector.rs` 里加一个「已登记的 `developer__shell` 调用在三种模式下都上报审批」的分支，由宿主注入的 `SIDUO_GOVERNANCE_SEAM` 门控；对模型可见的唯一影响是「shell 调用会先弹审批」，属于既有 FR-007/FR-009 口径。
2. 本次真正修的是**构建漂移**：2026-12-31 的 sidecar 产物里没有这个分支（`findstr` 查不到 `SIDUO_GOVERNANCE_SEAM`），于是 `auto` 模式下 `prompt` 决策只写审计、不弹卡。2027-01-01 12:30 重建后产物含该特征串。
3. 补丁里自带的单测 `without_the_host_flag_shell_calls_keep_their_upstream_decision` 原先断言「三种模式都不得出现 `RequireApproval`」，与上游实现矛盾（Approve/SmartApprove 本来就对未登记 `shell` 返回 `RequireApproval(None)`），在任何机器上必红。本次把它改成按模式断言上游原行为，**断言只与原行为对齐，没有放宽「flag 关掉时缝隙不改变上游语义」这条口径**；改动全在 `#[cfg(test)]` 模块内。

## 为什么不需要新跑模型评测

- 第 1、3 条是测试代码与构建产物一致性，不改变模型可见输入（系统提示、工具描述、schema 字节未变）。
- 第 2 条是让产物回到台账已声明的行为，不引入新的模型可见面；其行为差异只在「`auto` 模式下 shell 是否先弹审批」，已由两类证据覆盖，无需再花模型预算做成功率对比：
  - 界面实测（`auto`／界面「完全权限」）：`git clean -x -n` 弹卡、按钮 `允许一次/本次拒绝/始终拒绝`、默认焦点 `允许一次`；`echo a`/`echo b` 不弹卡。
  - 真模型用例（`GOOSE_MODE=auto` 且不注入缝隙）：`forbidden` 仍被拒且标记文件不存在。

## 结论

保留。模型可见输入无变化；构建产物与补丁一致；补丁自带单测在修正后真实转绿（`scripts/test-goose-patches.ps1` → `goose patch tests passed`）。
