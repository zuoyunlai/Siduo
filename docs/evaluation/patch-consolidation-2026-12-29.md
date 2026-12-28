# 补丁按子系统合并（2026-12-29，批次 15 / E1 收口）

- 目的：在不改变运行行为的前提下，把相邻空档内同能力补丁按子系统合并为 bundle，减少补丁文件数量与升级时的应用面。
- 变更性质：**纯机械合并**。合并前后打到 goose v1.64.0（`360f14ee4502bc815f57a632632dd516c983e816`）上的最终工作树逐字节相同：原始 52 个补丁顺序重放得到 tree `d9204eb3b778198cb437b82341b331392121fa79`（临时提交 `b0c8cb3395b8ab5dc4a1f46a5144d6c1a4baec02`）；新 42 个补丁从干净上游按名称顺序 `git apply --ignore-whitespace` 后 `git write-tree` 同样为 `d9204eb3b778198cb437b82341b331392121fa79`。
- 合并映射：`0004`←0004+0007、`0026`←0026+0030、`0048`←0048+0051、`0049`←0049+0050、`0057`←0057+0065+0067、`0063`←0063+0066、`0072`←0072+0074、`0073`←0073+0075+0080（详见 `patches/goose/LEDGER.md` 批次 15）。被合并的模型可见面补丁（文件名含 prompt/tool/schema/skill 等）不涉及任何提示词、工具 schema、技能语义或上下文文本改动——旧成员内容原样保留在新 bundle 中。
- 验证证据：
  - `git apply` 新旧栈等价性：tree hash 一致（见上，结果为 `identical`）。
  - `scripts/check-patch-compat.ps1 -Pinned -RepoUrl G:/Siduo/.build/goose`：`ok=42 failed=0 skipped=0 (tag v1.64.0)`。
  - `scripts/check-patch-weight.ps1 -FailOnRegression -EnforceBudget`：`result=PASS`（私有补丁 27 个 / 私有新增行 15,014；capabilityErrors 0）。
  - `node --test scripts/check-patch-weight.test.mjs`：9 passed。
- 为何没有真实模型评测：本次改动是纯机械的补丁文件合并与换基，最终模型输入/工具 schema/上下文装配字节级不变（tree hash 相同），真实模型评测无法观察到任何差异，故不适用；如需按 `docs/model-visible-surface.md` 的常规流程复跑，可使用 `scripts/skill-trigger-eval.mjs` 作为技能触发基线对照。
- 结论：保留合并后的 42 个补丁文件；未引入模型可见行为变化。