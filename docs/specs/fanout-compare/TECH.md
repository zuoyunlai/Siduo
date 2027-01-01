# 并行扇出对比面板 — Tech

- 关联 `PRODUCT.md`：`docs/specs/fanout-compare/PRODUCT.md`

## 现状代码

- 并行扇出入口与执行：`ui/src/components/Composer.tsx`（"并行扇出后端"浮层）、`ui/src/fanout.ts`（`planFanout` 生成 lane 计划）、`ui/src/state/store.ts::submitFanout`（建线程、建工作树、发 prompt、落 `threads.json`）。
- lane 与线程身份：`ui/src/threads.ts`（`SiduoThread`，字段含 `threadId`/`backendId`/`acpSessionId`/`workspace`/`isolation`）、`apps/desktop/src-tauri/src/thread_store.rs`。
- 后台线程转录：`ui/src/state/connectionNotifications.ts` 收到非活动会话的更新时按线程 id 写快照到 `ui/src/state/sessionSnapshots.ts`；`ui/src/state/store.ts` 持有 `sessionSnapshots` 与 `usageBySession`（`turn.total` 为 token）。
- 协作运行的本地持久化范式：`ui/src/collaboration.ts`（`createVersionedStorage` + `loadCollaborationRuns`/`saveCollaborationRun` + `MAX_HANDOFF_CHARS` 截断 + `quoteUntrusted` 引用块）。
- 只读 git 事实：`apps/desktop/src-tauri/src/workspace.rs` 的 `workspace_git_status`/`workspace_git_diff`/`workspace_git_log`，统一走 `platform::git_command`（禁 fsmonitor、禁 `log.showSignature`、禁 textconv/ext-diff）。
- 工作树隔离：`apps/desktop/src-tauri/src/workspace.rs::create_worktree_in`（分支 `siduo/<name>`）、`worktree_remove_target`（只允许 `<workspace>/.worktrees/<名称>` 的路径校验）。
- 跨阶段内容传递：`ui/src/collaboration.ts::buildStagePrompt`（带来源标注的引用块 + 截断）。

## 收敛核实（2027-01-01）

按代码事实逐条核对 `PRODUCT.md` 的 AC。2027-01-01 首轮结论为**部分实现**（仅静态核对，未重跑测试）；同日第二轮把三条缺口全部改完并实跑测试，现结论：**全部 AC 已实现**，状态由「草稿」改为「已实现」。

| AC | 结论 | 代码 / 测试证据 |
| --- | --- | --- |
| AC-001 | 已实现 | 扇出成功后写记录并置 `fanoutCompareRunId`（`ui/src/state/store.ts:3936-3949`）；聊天区提示条上的「对比结果」入口（`ui/src/App.tsx:2422-2442`）；关闭面板不清空 run id，入口可再次打开（`App.tsx:2652-2656`）；保留最近 10 次：`ui/src/fanoutRuns.ts:34`、`:120-140`，`ui/src/fanoutRuns.test.ts:61-68` |
| AC-002 | 已实现（2027-01-01） | 每路一列、后端名、token、耗时、"运行中"标签：`ui/src/components/FanoutCompareDialog.tsx` 每路 `article`。**运行中不展示未经确认的内容**：正文区第一分支即 `running ? null : …`（`status === "streaming"` 时正文为空，流式片段不渲染）。视图切换：头部按钮在「只看最终回答」与「看完整转录」之间切换全部路（`allExpanded` 派生，`FanoutCompareDialog.tsx` 的 header 按钮）。测试：`FanoutCompareDialog.test.tsx` 的 `shows no content for a lane that is still running (AC-002)`、`switches between final answers and the full transcript` |
| AC-003 | 已实现（2027-01-01） | 逐路展开：每路 footer 的「展开完整转录 / 收起完整转录」按钮，各自维护 `expanded[threadId]`，`aria-expanded` 同步；展开后正文走整段转录（assistant/thought/user），另一路不受影响（`FanoutCompareDialog.tsx` 的 lane footer 与正文 `isOpen` 分支）。「打开线程」沿用既有 `openFanoutLaneThread`（`store.ts`）。测试：`FanoutCompareDialog.test.tsx` 的 `expands one lane's transcript without switching the others (AC-003)` |
| AC-004 | 已实现 | 引用块带来源标注与截断：`ui/src/fanoutRuns.ts:179-233`；目标后端新建线程承载汇总、不改写各路原线程、提示去哪里看结果：`store.ts:3554-3633`；测试：`ui/src/state/fanoutCompare.test.ts` |
| AC-005 | 已实现（2027-01-01） | 改动文件数与增删行：`ui/src/components/FanoutCompareDialog.tsx` + `workspace.rs:3457-3473`。基线改为随 lane 持久化：`FanoutLaneRecord.base`（`ui/src/fanoutRuns.ts`）在 `submitFanout` 建工作树前由 `workspace_git_log(limit=1)` 取得并写入记录（`ui/src/state/store.ts` 的 `workspaceHeadCommit`），面板显式传 `base: lane.base`；缺基线时显示「改动统计不可用：该路记录缺少基线提交」且**不发出统计请求**（不回落到 `HEAD`），读取失败显示具体原因。测试：`FanoutCompareDialog.test.tsx` 的 `measures a lane against its recorded baseline commit` / `reports a lane without a baseline as unavailable instead of using HEAD` / `shows the reason when the change stat fails`；`fanoutRuns.test.ts` 的 `keeps each lane's baseline commit across a reload` / `leaves records written before the baseline existed without one`；`state/multiRuntime.test.ts` 的 `records each lane's baseline commit in the fan-out record` / `records no baseline for lanes that fell back to the shared workspace` |
| AC-006 | 已实现 | 面板读取只走 `readFanoutLaneView` → `takeSnapshot`（非破坏读取，`ui/src/state/sessionSnapshots.ts:43-48`、`state/store.ts:3540-3552`），不为展示重新加载会话；无写工作区路径 |
| AC-007 | 已实现 | diff 只读且路径限定 `.worktrees`：`workspace.rs:3457-3473` 经 `worktree_child_target` + `require_local_scope` + `require_active_workspace_or_worktree`；测试 `worktree_diff_stat_rejects_non_git_directories_and_foreign_paths`、`worktree_diff_stat_rejects_option_like_or_malformed_base_refs`（`workspace.rs:2503-2550`）；引用块逐路标注来源与截断，且置于「不可信参考内容」段落而非系统指令位置（`fanoutRuns.ts:213-233`） |
| AC-008 | 已实现（2027-01-01） | 面板正文里单路最终回答经 `truncateLaneAnswer` 截到 `MAX_FANOUT_LANE_CHARS`（2000）并加「[已截断]」，展开视图的每条转录文本同样过该上限（`FanoutCompareDialog.tsx` 正文区）。持久化超 `MAX_FANOUT_STORAGE_BYTES` 时按**最旧优先**清空 lane 明细（`fanoutRuns.ts::saveFanoutRun` 的 `index = length - 1 → 0` 循环），清空后仍超限才从尾部丢弃整条旧记录；`parseRuns` 允许 `lanes: []` 的旧记录继续可列出，但整条 lane 解析失败仍视为损坏记录跳过。测试：`FanoutCompareDialog.test.tsx` 的 `caps a lane's final answer at the per-lane budget (AC-008)`；`fanoutRuns.test.ts` 的 `drops the oldest run's lanes before touching the newest (NFR-002)` |

缺口已全部关闭（2027-01-01 第二轮，按下表三条 AC 的原文改实现，未改 AC）：

- FR-002 / AC-002：正文区先判 `running`，运行中的路显示「运行中」且正文为空；流式片段不再渲染。
- FR-003 / AC-003：面板改为逐路展开（每路自带「展开完整转录 / 收起完整转录」），头部按钮保留为一次性全展开/收起，两者共用同一份逐路状态。
- NFR-002 / AC-008：面板正文的单路回答截到 2000 字符并标注截断；持久化超体积上限时改为从最旧记录开始清空 lane 明细，再按记录数从旧到新截断。

实跑（2027-01-01，本机）：`npm --prefix ui test -- --run src/fanoutRuns.test.ts src/components/FanoutCompareDialog.test.tsx src/state/fanoutCompare.test.ts` → 3 文件 / 26 用例全部通过。

## 方案要点

- 2026-12-29 批次 39（FR-001～FR-005 实现）：`ui/src/fanoutRuns.ts` 落扇出记录与引用块构造；`ui/src/state/store.ts` 增加 `fanoutCompareRunId` 与 `setFanoutCompareRun`/`readFanoutLaneView`/`runFanoutSummary`/`openFanoutLaneThread`，`submitFanout` 成功后写记录（并在 `workspace_git_worktree_create` 失败时把该路回退为共享工作区，不再整体报错）；`ui/src/components/FanoutCompareDialog.tsx` 为并排面板；`apps/desktop/src-tauri/src/workspace.rs` 新增只读 `workspace_git_worktree_diff_stat`（`worktree_child_target` 复用 `.worktrees` 归属校验，活动工作区放宽为「基线工作区或其 `.worktrees` 子目录」）。测试：Rust `worktree_diff_stat_counts_changed_and_untracked_files`/`worktree_diff_stat_rejects_non_git_directories_and_foreign_paths`；UI `fanoutRuns.test.ts`（10 条）、`state/fanoutCompare.test.ts`（3 条）、`components/FanoutCompareDialog.test.tsx`（3 条）；e2e `multi-backend.spec.ts` 的 `fan-out comparison panel lists every lane after a parallel run`。

### 记录与快照
- 新增 `ui/src/fanoutRuns.ts`：
  - `FanoutLaneRecord { backendId, backendName, threadId, sessionId?, workspace?, branch?, isolation, startedAt, finishedAt?, tokens? }`。
  - `FanoutRun { id, createdAt, prompt, workspace, shared, lanes[] }`。
  - 持久化沿用 `createVersionedStorage`（键 `siduo.fanout.runs`，版本 1）：保留最近 `MAX_FANOUT_RUNS = 10` 次，序列化体积超过 `MAX_FANOUT_STORAGE_BYTES = 256 KiB` 时先丢弃旧记录的输出内容再截断记录数（与 `collaboration.ts` 同策略）。
  - `buildFanoutSummaryBlocks(lanes, answers)` 构造汇总引用块：每路一段 `[来源：后端 <name>（<backendId>），线程 <threadId>]` + `quoteUntrusted(truncateForHandoff(text, MAX_HANDOFF_CHARS))`，缺回答的路标注"（该路尚无输出）"，整体上限 `MAX_FANOUT_SUMMARY_CHARS = 12000`，超出时按路顺序丢弃并在末尾标注"（部分路因长度上限未纳入）"。
- `ui/src/state/store.ts`：
  - `submitFanout` 成功后写一条 `FanoutRun`（lane 的 `threadId`/`sessionId`/`workspace`/`branch` 来自既有 lane 数据；`startedAt` 为发起时刻），并把 `fanoutCompareRunId` 置为该 run id。
  - 新增只读 action `readFanoutLaneTranscript(threadId)`：从 `sessionSnapshots` 取该线程快照（**不消费**，`takeSnapshot` 会移除，故需 `sessionSnapshots.get`）并返回 `TranscriptItem[]`；`readFanoutLaneUsage(sessionId)` 返回 `usageBySession[sessionId]?.turn?.total`。
  - 新增 action `runFanoutSummary(runId, targetBackendId)`：取各路最终回答 → 构造引用块 → 走池化连接在目标后端新建线程（`ensureConnectionFor` + `conn.newSession` + `upsertThread`）并发送提示；若目标后端就是当前后端，把视图切到该新线程，否则给提示引导切换后端查看。

### 只读改动统计

- `apps/desktop/src-tauri/src/workspace.rs` 新增 `workspace_git_worktree_diff_stat(workspace, path, base)`：
  - 守卫：`require_local_scope` + `require_trusted_workspace` + `require_active_workspace`；`path` 必须通过既有 `worktree_remove_target` 的 `.worktrees` 归属校验（不删除路径，只做归属判定）。
  - 在 `path` 目录内执行 `git diff --numstat --no-ext-diff --no-textconv --end-of-options <commit> --`（`base` 是必填参数，语义是「该 lane 建工作树时的提交」；2027-01-01 落定后命令签名从 `Option<String>` 改为 `String`，缺基线时渲染端不发出请求、按「不可用」呈现，Rust 侧不再有 `HEAD` 兜底）与 `git ls-files --others --exclude-standard`，输出 `GitDiffStat { files: [{path, added, removed, untracked}], changedFiles, added, removed }`；未跟踪文件只计文件数不计行数，并以 `untracked: true` 标注。
  - `base` 来自渲染端，因此先过专用 `valid_git_revision`（拒绝空串、首尾空白、`-` 开头、空白/控制字符、`..` 范围与 `:` 路径形式），再用 `git rev-parse --verify --quiet --end-of-options <base>^{commit}` 解析成对象 id，`git diff` 只接收该 id 且落在 `--end-of-options` 之后（2026-12-30 审计 W-02）：渲染端字符串不进入选项位置，`--ext-diff`/`--output=…`/`-O…` 一类值无法被 git 当作选项解析。锁定测试 `worktree_diff_stat_rejects_option_like_or_malformed_base_refs`。
  - git 调用统一走 `platform::git_command`，不触发仓库配置的外部程序；非 git 目录返回明确错误而不是 panic。

### 面板

- 新增 `ui/src/components/FanoutCompareDialog.tsx`：读取 `loadFanoutRuns()` 中指定 run，每路一列（后端名 + 状态 + 最终回答 + token + 耗时）；运行中的路只显示「运行中」、正文为空；头部「只看最终回答 / 看完整转录」一次性切换全部路，每路 footer 另有「展开完整转录 / 收起完整转录」逐路切换（共用 `expanded[threadId]`）；每路可"打开线程"（切到该后端并打开会话）；目标后端下拉 + "交给它汇总"按钮调用 `runFanoutSummary`；git 工作区每路额外一行改动规模（按需调用 diff 统计命令，失败显示原因）。
- 入口：`ui/src/App.tsx` 在扇出提示条上渲染"对比结果"按钮（`fanoutCompareRunId` 非空时显示），点击打开面板；面板可关闭并再次打开。
- 文案全部走 `t()`，中英成对补齐（`ui/src/i18n.ts`）。

### 与既有能力的关系

- 不改扇出执行语义（`planFanout`/`submitFanout` 的建线程与工作树逻辑不动），只在成功后追加一条记录。
- 汇总请求沿用协作模板的引用块约定（来源标注 + 截断 + 不可信语义），不新造一套传递格式。
- 改动统计复用既有 `platform::git_command` 与 `.worktrees` 归属校验，不新增 git 依赖。

## 宪法检查

- [x] I. 规格先行：并排面板、汇总请求、改动统计与入口提示已写入 PRODUCT.md（FR-001～FR-005、NFR-001～NFR-002）。
- [x] II. 验证门禁：每条 FR/NFR 有对应 AC；UI 单测、Rust 单测与 e2e 列入测试节与 TASKS。
- [x] III. 安全边界：面板只读；diff 统计路径限定 `.worktrees` 并受信任与活动工作区门禁；跨后端内容标注来源与截断，不进入指令位置。
- [x] IV. 补丁与依赖：不改 goose 补丁，不引入新依赖，不新增后台进程；git 读取复用 `platform::git_command`。
- [x] V. 许可与来源：无 AGPL/GPL 代码复制；参考的是仓库内既有 `collaboration.ts` 与 `workspace.rs` 范式。
- [x] VI. 界面与文档：文案走 `t()`，中英成对；状态（运行中/不可用/已截断）完整。
- [x] VII. 简单优先与可回滚：复用既有快照、协作引用块与 git 命令；不改动扇出执行语义，关闭入口即回到今日行为。

## 风险

- 后台线程快照只存在于内存：应用重启后早期扇出可能没有转录可看，面板须显示"转录不可用"而不是空白。
- 各路回答长度差异大：全部展示会淹没面板，故默认只看最终回答并限长。
- 汇总请求本身是一次新的模型调用与一次新线程：须明确告知用户，避免被误认为"已自动完成"。
- `git diff --numstat` 在超大仓库上可能较慢：命令按只读运行并设上限，超时返回明确错误。

## 测试

- UI 单测（`ui/src/fanoutRuns.test.ts`）：记录上限与体积上限（含 `drops the oldest run's lanes before touching the newest (NFR-002)`）、引用块构造与截断、缺回答路的占位、baseline 持久化。
- UI 单测（`ui/src/state/fanoutCompare.test.ts`）：`readFanoutLaneView` 取快照不消费、`runFanoutSummary` 在目标后端新建线程并发送带来源的引用块、原 lane 线程不被写入。
- UI 组件测试（`ui/src/components/FanoutCompareDialog.test.tsx`）：每路一列、只看最终回答/完整转录切换、不可用状态显示，以及 `shows no content for a lane that is still running (AC-002)`、`expands one lane's transcript without switching the others (AC-003)`、`caps a lane's final answer at the per-lane budget (AC-008)`。
- Rust 单测（`apps/desktop/src-tauri/src/workspace.rs`）：非 git 目录返回明确错误；正常仓库返回文件与增删行统计；未跟踪文件被标注且不计入行数。
- e2e（`ui/e2e/multi-backend.spec.ts`）：扇出完成后出现"对比结果"入口，打开面板看到各路，汇总请求发出且引用块带来源标注。

## 回滚

- 功能入口是新增的，不改动既有扇出执行路径：移除面板入口与新增文件即回到今日行为。
- 持久化记录为版本化 localStorage 项，删除该键或解析失败即视为空记录，不影响其他功能。
- 新增 Rust 命令为只读新增，移除命令注册与实现不影响既有 git 面板命令。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增扇出运行记录（本地版本化存储）与快照读取 action | 面板需要在扇出完成后把各路线程、工作区与回答对应起来，且要在应用重启后仍能打开（FR-001、FR-002） | 复用 `threads.json` 存扇出元数据会把"一次扇出"这一概念塞进线程表，且无法携带提问、分支与耗时；不落盘则重启后面板全空 |
| 新增只读 `workspace_git_worktree_diff_stat` 命令 | 各路改动的规模只能在各自工作树里统计，主仓索引看不到未提交改动（FR-005） | 复用 `workspace_git_diff` 只能看单文件差异，调用方要自己对 N 个文件发 N 次 IPC 且拿不到增删行合计 |
| 新增汇总请求的引用块构造与目标后端建线程路径 | 把多路答案交给一个后端合成结论是用户显式动作，且必须不污染各路原线程（FR-004） | 让用户手工复制粘贴无法保证来源标注与截断；复用协作模板的三阶段流程会把"并行对比"变成串行流水线，与扇出语义不符 |

## 修订记录（2027-01-01，改动统计基线口径）

- 基线定为「每条 lane 记录建工作树时的提交」：`FanoutLaneRecord` 需新增 `base` 字段（建工作树那一刻的 `HEAD` 提交 id），`submitFanout` 建工作树成功后写入，`FanoutCompareDialog` 调用 `workspace_git_worktree_diff_stat` 时必须显式传该值，Rust 端「缺省用 `HEAD`」的分支只作为老记录缺字段的降级并必须对外标注为不可用而非静默顶替（FR-005、AC-005）。原实现固定 `base: null` → Rust 缺省 `HEAD` 的口径作废。AC 未删除、未放宽，结论由「部分」改为「未满足」，代码另派。
- 2027-01-01 实现落定（AC-005）：`FanoutLaneRecord.base` 由 `submitFanout` 在调用 `workspace_git_worktree_create` 之前用 `workspace_git_log(limit=1)` 读取工作区 `HEAD` 写入（`ui/src/state/store.ts` 的 `workspaceHeadCommit`）；面板把 `base: lane.base` 显式传给统计命令，缺 `base` 的老记录直接显示原因且不发请求；`workspace_git_worktree_diff_stat` 的 `base` 由 `Option<String>` 收紧为 `String`，Rust 侧不再有 `HEAD` 兜底分支（`git_worktree_diff_stat` 的锁定测试同步改为显式传 `HEAD`）。实跑结果见「收敛核实（2027-01-01）」AC-005 行。
- 2027-01-01 第二批落定（AC-002 / AC-003 / AC-008）：面板正文对 `status === "streaming"` 的路不渲染任何内容；视图从「全局单开关」改为「逐路展开 + 头部全展开/收起」共用 `expanded[threadId]`；面板正文与展开视图的每段文本都过 `truncateLaneAnswer`（2000 字符 + 「[已截断]」）；`saveFanoutRun` 的超限淘汰改为从最旧记录开始清空 lane 明细（`parseRuns` 相应允许 `lanes: []` 的旧记录继续可列出，整条 lane 解析失败仍判损坏）。三条 AC 已勾选，状态改为「已实现」。
