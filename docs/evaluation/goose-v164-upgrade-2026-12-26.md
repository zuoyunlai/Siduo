# 内置 goose 升级到 v1.64.0（2026-12-26）

- 改动：内置 goose 基线由 `v1.63.0`（`b36eb94`）升到 `v1.64.0`（`360f14ee`）。`patches/goose/` 51 个补丁中 22 个有上下文冲突，按 v1.64.0 的上游接口逐簇适配，其中 11 个补丁重新生成（0001/0007/0009/0013/0026/0037/0041/0047/0057/0074/0077），新增 `0079-v164-build-fixes.patch`（v1.64 新增的 `DeclarativeProviderConfig` 初始化字段；失败工具调用的 `tool_output` 语义对齐上游新测试）。
- 模型可见性：本次是版本升级的**机械适配**——补丁承载的提示词、工具 schema 与技能语义没有有意改变（文件名的 tool/skill/context 字样触发了 `check-model-surface` 的路径匹配）。冲突处保持原补丁语义，按 v1.64 新签名/新上下文落地。
- 评测：未跑真实 provider/模型对照评测（本机不外传真实凭据；且预期无可观测行为差异，属纯机械适配）。已跑的自动验证：补丁链 `check-patch-compat -Pinned` 52/52；`build-goose.ps1` exit 0、sidecar `--version` = 1.64.0；`test-goose-patches.ps1 -Full` 中受影响的目标套件全部通过，全量 goose lib 2317 passed / 2 failed，且这 2 个 `compaction_lifecycle` 失败在**干净 v1.64.0（未打补丁）**上同样复现（`Network error` 文案，上游基线问题，非补丁引入）。
- 结论：保留升级；真实模型行为对照列为未验证项。
- 补充（2026-12-26）：全量 `scripts/presubmit.ps1 -GooseRepoUrl G:/Zoder/.build/goose` exit 0（25 步）——Zoder Rust 944 passed / 7 ignored、UI 2134 passed、e2e 54 passed、patch compatibility 52/52 @ v1.64.0。
- 补充（2026-12-26 下午）：上述 2 个 `compaction_lifecycle` 基线失败已上报上游：https://github.com/aaif-goose/goose/issues/14558 。
- 补充（2026-12-26 下午）：已补真实模型对照——`docs/evaluation/real-model-v164-2026-12-26.md`（v1.63.0 旧 sidecar 重建后 vs 当前 v1.64.0，deepseek-flash + MiniMax-M4，M2 read/edit/recover 共 12 次全部通过）。另：0008 断线重审批重放的真实模型 e2e 初测未通过（见 `docs/evaluation/real-model-0008-reconnect-2026-12-26.md`），已由新增补丁 0080 修复并通过 e2e。
