# 并行扇出对比面板 — Tasks

- 关联规格：`docs/specs/fanout-compare/PRODUCT.md`、`TECH.md`

## Phase 1: 记录与快照

- [x] T001 [FR-001] [NFR-002] 新增 `ui/src/fanoutRuns.ts`：`FanoutRun`/`FanoutLaneRecord` 类型、版本化本地存储（键 `siduo.fanout.runs`，保留最近 10 次、256 KiB 上限、超限先丢旧输出），以及 `loadFanoutRuns`/`saveFanoutRun`/`clearFanoutRuns`。
- [x] T002 [FR-001] 在 `ui/src/state/store.ts::submitFanout` 成功后写入一条扇出记录并置 `fanoutCompareRunId`，lane 的线程、会话、工作区、分支来自既有 lane 数据。
- [x] T003 [FR-002] [FR-003] 在 `ui/src/state/store.ts` 增加只读 action `readFanoutLaneView(threadId, sessionId)`（读 `sessionSnapshots` 且不消费，返回转录、状态与 token）。

## Phase 2: 只读改动统计

- [x] T004 [FR-005] [NFR-001] 在 `apps/desktop/src-tauri/src/workspace.rs` 新增 `workspace_git_worktree_diff_stat(workspace, path, base)`：复用 `.worktrees` 归属校验（`worktree_child_target`），走 `platform::git_command` 跑 `git diff --numstat` 与 `git ls-files --others --exclude-standard`，输出文件与增删行统计；非 git 目录返回明确错误；在 `main.rs` 注册命令并补 `build.rs`/capabilities/permissions 声明。
- [x] T005 [FR-005] 补 Rust 单测：非 git 目录报错、正常仓库返回统计、未跟踪文件被标注且不计入行数。

## Phase 3: 面板与汇总

- [x] T006 [FR-002] [FR-003] 新增 `ui/src/components/FanoutCompareDialog.tsx`：每路一列（后端名、状态、最终回答、token、耗时），"只看最终回答/看完整转录"切换，逐路可展开完整转录并"打开线程"跳转。
- [x] T007 [FR-004] [NFR-001] 新增 `buildFanoutSummaryBlocks` 与 store action `runFanoutSummary(runId, targetBackendId)`：引用块逐路标注来源并限长截断，在目标后端新建线程承载汇总请求，原 lane 线程不被写入。
- [x] T008 [FR-001] [FR-002] 在 `ui/src/App.tsx` 渲染扇出完成后的"对比结果"入口与面板挂载点，关闭后可再次打开。
- [x] T009 [FR-005] 在面板中按需调用改动统计命令并展示文件数与增删行；不可用时如实显示原因。
- [x] T010 [FR-002] [FR-005] 补 UI 单测与组件测试：记录上限与体积上限、引用块构造与截断、快照读取不消费、面板每路一列与不可用状态。

## Phase 4: 收尾

- [x] T011 [FR-002] [NFR-002] 补齐 `ui/src/i18n.ts` 中英文案（面板标题、各路状态、只看最终回答、交给它汇总、不可用原因等），确保 `i18n.test.ts` 与 `check-i18n-visible.mjs` 通过。
- [x] T012 [FR-001] [FR-002] 补 e2e 用例：扇出完成后出现"对比结果"入口，打开面板看到各路，关闭后可再次打开。
- [x] T013 [NFR-001] [NFR-002] 跑完整验证：UI 全量单测 292 文件 / 2447 通过、UI 构建、Rust fmt/clippy/单测 1147 通过、规格与文档门禁、`multi-backend` e2e 12 条通过；本地提交且不推送。
