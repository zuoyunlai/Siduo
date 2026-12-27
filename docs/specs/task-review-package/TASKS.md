# 任务简报与审查包 — Tasks

- 关联规格：`docs/specs/task-review-package/PRODUCT.md`、`TECH.md`
- 关联计划：`docs/superpowers/plans/2026-12-08-task-brief-review-package.md`

## Phase 1: 已实现

- [x] T001 [FR-001, FR-007] 在 `ui/src/components/TaskLedger.tsx` 提供“查看简报”，经现有工作区文件读取校验后显示文本并可收起，读取失败显示错误。
- [x] T002 [P] [FR-002] 在 `apps/desktop/src-tauri/src/review_package.rs` 为含 base/head 的任务生成含提交、变更统计与差异的 Markdown，写入 `.zoder/sdd/reviews/`。
- [x] T003 [FR-003] 生成完成后返回相对路径，diff 超过上限时截断并显示已截断提示。
- [x] T004 [P] [FR-004] 在 `review_package.rs` 将任务 id 中非 `[A-Za-z0-9._-]` 字符替换为 `-`，空 id 变为 `task`，不得逃逸审查目录。
- [x] T005 [FR-005] 在 `review_package.rs` 校验 base/head 为 4 到 40 位十六进制，以 `-` 开头或含 `..` 的引用在运行 git 前拒绝。
- [x] T006 [FR-006] 工作区不存在或不是 git 仓库时返回清晰错误，不 panic。
- [x] T007 [FR-008] 在 `ui/src/useLedger.ts` 与 `ui/src/components/SubagentPanel.tsx` 显示账本任务摘要，包括标题、状态与审查结论。
- [x] T008 [NFR-001] 在 `review_package.rs` 将 diff 上限设为 256 KiB，按字符边界截断并追加标记。
- [x] T009 [P] [NFR-002] 应用只读 `ledger.json`，不在生成审查包前后改写账本；`ui/src/ledger.ts` 保留可选的简报路径与 base/head。
- [x] T010 [FR-002] 在 `apps/desktop/src-tauri/src/main.rs` 注册审查包命令，并由 Zoder 托管技能 `apps/desktop/src-tauri/skills/sdd.md`、`apps/desktop/src-tauri/skills/plan.md` 记录简报与审查包约定（2026-12-25 前由 goose 内容补丁 0058/0059 承载）。

## Phase 2: 验收单（只读原型）

- [x] T011 [FR-009] 在 `ui/src/components/TaskLedger.tsx` 为含 base/head 的任务提供“生成验收单”入口，显示生成的相对路径；在 `acceptance_sheet.rs` 写入 `.zoder/sdd/reviews/<safe_task_id>.evidence.md`，不覆盖 `.review.md`。
- [x] T012 [FR-010] 在 `acceptance_sheet.rs` 聚合任务契约（账本 + 简报）、变更事实（复用 `review_package`）、执行事实、审批轨迹、用量、未验证清单与生成指纹，按固定六段模板输出。
- [x] T013 [FR-011] 在 `acceptance_sheet.rs` 按缺失/截断/失败/无 outcome/启发式测试识别等条件生成未验证清单，缺失项写“未知/未捕获”而非推断通过。
- [x] T014 [FR-012] 验收单命令先过 `require_local_scope`，账本与简报经工作区文件读取校验且只读；不接收工具输出正文；列表按上限截断；审批轨迹只存内存元数据并由 store 的解析点记录。
- [x] T015 [NFR-003] 用现有 `sha2` crate 对指纹段之前正文计算 SHA-256，指纹段写入应用版本、后端、模型与生成时间，并声明不是签名。
- [x] T016 [NFR-004] 简报按 12000 字符截断、工具 ≤200 条、审批 ≤100 条、正文 ≤512 KiB，截断均写入未验证清单与返回标志；补 Rust 测试、`acceptance.test.ts`、`approvalTrace.test.ts` 与 `TaskLedger.test.tsx` 用例。
- [x] T017 [FR-009] 任务行始终渲染“生成审查包/生成验收单”，缺 base/head 时禁用并显示缺失原因；补组件测试。
