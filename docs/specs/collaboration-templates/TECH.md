# 多后端协作模板 — Tech

- 关联 `PRODUCT.md`：`docs/specs/collaboration-templates/PRODUCT.md`

## 现状代码

- 多后端线程绑定、隔离工作树与并行扇出：`ui/src/state/store.ts` 的 `submitFanout` / `workspace_git_worktree_create`、`docs/specs/multi-backend/`。
- 委派任务与唤醒：`apps/desktop/src-tauri/src/orchestration.rs`、`apps/desktop/src-tauri/src/siduo_mcp.rs`、`docs/specs/multi-backend/` 的委派任务与唤醒规格。
- 审查包：`docs/specs/task-review-package/`、`apps/desktop/src-tauri/src/review_package.rs`。
- 已实现（2026-12-24，R4-1）：`ui/src/collaboration.ts`（模板/运行记录模型、内置三阶段模板、2000 字引用块与 `{task}`/`{previous}` 构建、版本化存储与上限/损坏降级）；`ui/src/state/store.ts` 的 `runCollaborationTemplate` / `cancelCollaboration` / `openCollaborationStage`（顺序阶段执行、每阶段独立 worktree 或共享工作区、按阶段切后端、父/子线程 upsert、阶段状态与 token 持久化、取消级联）；`ui/src/components/CollaborationDialog.tsx`（新建线程入口、显式后端选择、模板另存/删除）、`ui/src/components/settings/CollaborationSettings.tsx`（阶段结果与打开线程）与设置 → 协作模板分页；Composer 可选「协作模板」入口仅在多后端开启且 ≥2 个已信任非 SSH ACP 后端时显示。
- 未实现：自动生成审查包（首期仅保存审查摘要与阶段结果，规格 FR-006 已按此修订）；逐阶段重试按钮（可重新发起整次运行）；真实 fake-agent 三阶段端到端用例。

### 2027-01-01 核实：阶段交付链路断裂（FR-012 至 FR-015 的起因）

按代码事实核实「执行 → 审查」是否真的传递了改动，结论是**没有**，三个环节各自成立才导致审查阶段拿不到真实改动：

1. **阶段分支互不包含**。`create_worktree_in`（`apps/desktop/src-tauri/src/workspace.rs:3071-3088`）执行 `git worktree add -b siduo/<name> <path>`，不带起始提交；协作阶段工作树名为 `collab-<code>-<index>`（`ui/src/state/store.ts:2652`），index 逐阶段递增，因此三个阶段是从同一个 base HEAD 派生的**兄弟分支**，后一阶段不包含前一阶段的提交。
2. **阶段结束强制删除工作树**。`ui/src/state/store.ts:2839-2841` 在 `finally` 里调 `removeStageWorktree` → `workspace_git_worktree_remove` → `git worktree remove --force`（`workspace.rs:3262-3268`）。`--force` 会丢弃工作树内的未提交改动；只有已提交的内容留在 `siduo/<name>` 分支上。
3. **执行阶段不被要求提交**。`ROLE_PROMPTS.execute`（`ui/src/collaboration.ts:125-126`）只要求「执行修改并用工具验证」，没有任何提交约定，因此改动通常停留在未提交状态并被第 2 点删除。
4. **传给审查阶段的只有助手文本**。`buildStagePrompt`（`ui/src/collaboration.ts:231-258`）消费的是 `previousOutput`（助手输出经 `truncateForHandoff` 截到 2000 字）；阶段产物 `buildStageArtifact`（`ui/src/collaboration.ts:172-198`）的 `mediaType` 恒为 `text/markdown`，内容就是助手输出，不含 diff。

结论：审查阶段审的是执行阶段的自然语言描述，不是执行阶段的代码；执行阶段产生的代码改动在运行结束后不再可读。这与 `PRODUCT.md` 目标里「审查阶段复用既有审查包」、FR-003 的「执行 diff/审查包」以及 `TECH.md` 第 54 行「审查阶段提示要求调用既有审查包能力」都不符——审查包能力存在（`apps/desktop/src-tauri/src/review_package.rs:81-185`），但协作流程从未调用它。

### 可复用的既有能力（实现时不重复造轮子）

- 改动统计：`workspace_git_worktree_diff_stat(workspace, path, base)`（`workspace.rs:3458-3473`），内部 `git_worktree_diff_stat`（`:3351-3420`）已用 `git diff --numstat <base>` + `git ls-files --others --exclude-standard` 覆盖已跟踪改动与未跟踪文件，并对超限差异插入「差异过大已截断」条目。
- 审查包内容：`review_package`（`review_package.rs:81-185`）产出 commit log + stat + diff（`git diff <base>..<head>`），已有 `MAX_DIFF_BYTES` / `MAX_SECTION_BYTES` 截断与「已截断」标注；但它要求 `base`/`head` 是 **commit id**，无法覆盖未提交改动。
- 阶段分支名：`siduo/<name>`（`workspace.rs:3076`），`git worktree remove` 只删工作树目录、不删分支，符合 FR-014「只清理工作树目录，不删除其分支」。
- 工作树路径约束：`worktree_path_for`（`:3062-3067`）与 `valid_worktree_name`（`:3051-3060`）限制在 `<workspace>/.worktrees/<合法名称>`；`worktree_child_target` 拒绝越界与 reparse point。
- 扇出对比面板已消费 diff 统计：`ui/src/components/FanoutCompareDialog.tsx:116-146` 调用同一命令，UI 侧有现成的「loading / unavailable」降级模式可复用。

## 收敛核实（2027-01-01）

按代码事实逐条核对 `PRODUCT.md` 的 AC，结论：**部分实现**，状态维持「草稿」。本轮只做静态核对（读代码 + 定位既有测试断言），未重跑 `cargo test` / `npm --prefix ui test`（构建锁被并行任务占用），因此下表的「测试证据」是**仓库内已存在的断言**，不是本轮重跑结果。其中 AC-001 已于同日按新口径实现并实跑（`CollaborationDialog.test.tsx` 4 项通过），结论改为「已实现」。

| AC | 结论 | 代码 / 测试证据 |
| --- | --- | --- |
| AC-001 | 已实现（2027-01-01） | 未选后端时「开始协作」为禁用态并在按钮旁给出缺失阶段原因（`ui/src/components/CollaborationDialog.tsx` 的 `missingBackendsReason` / `aria-describedby="collaboration-missing-backends"`）；原「点击后报错」分支已删除；测试 `CollaborationDialog.test.tsx` 的 `disables start and names the stages missing a backend`（禁用态 + 原因文本 `计划 / 执行 / 审查` + 选满后解除禁用）。可用后端过滤（已信任 + 结构化 ACP + 非 SSH）保持原实现：`ui/src/App.tsx:367-377`、`CollaborationDialog.tsx:101-115` |
| AC-002 | 已实现 | 父线程 upsert 与阶段线程/worktree：`ui/src/state/store.ts:2596-2613`；阶段失败保留已完成阶段、后续保持 pending：`ui/src/state/collaborationRun.test.ts:369-427`；共享工作区风险提示：`CollaborationDialog.tsx:349-353` |
| AC-003 | 已实现（2027-01-01 收窄） | `MAX_HANDOFF_CHARS = 2000` 与来源标注引用块：`ui/src/collaboration.ts:77`、`:231-259`；截断断言：`ui/src/collaboration.test.ts:35-43`、`:135-145`。**原条中的「审查阶段收到执行 diff/审查包引用」经核实未实现**（见下方「第 2 轮」与 AC-017），已从 AC-003 移出并由 FR-013 / AC-017 跟踪 |
| AC-004 | 部分 | 停止/取消整次运行并级联把 running+pending 标 cancelled 已实现（`store.ts:2516-2546`、`:3651-3668`；`collaborationRun.test.ts:567-652`）；**「取消单个阶段」无入口**：`ui/src/components/settings/CollaborationSettings.tsx:89-92` 只有「取消当前协作」 |
| AC-005 | 已实现 | 模板保存/列出/删除与损坏降级：`ui/src/collaboration.ts:334-390`、`ui/src/collaboration.test.ts:45-105`；存储只含 id/model/prompt（无凭据字段）：`collaboration.ts:346-383` |
| AC-006 | 已实现 | 阶段状态/耗时/token/打开线程：`ui/src/components/settings/CollaborationSettings.tsx:180-205`；运行记录版本化 + 20 条上限 + 256 KiB 上限：`collaboration.ts:79-81`、`:535-566`；损坏降级为空列表：同文件 `:527` 与 `collaboration.test.ts:77-81`；首期不生成审查包（与 FR-006 修订一致） |
| AC-007 | 未验证 | 子阶段无提权代码路径、审批走既有 UI（`store.ts:2778` 的 `get().send(prompt)` 复用普通回合），但「子阶段尝试高于父线程权限的调用被拒绝」**没有专门实现或测试**，无法按代码断言 |
| AC-008 | 已实现 | 入口仅在多后端开启且 ≥2 个已信任非 SSH ACP 后端时出现：`ui/src/App.tsx:367-377`（`usable.length < 2` 或非 Tauri 返回 `undefined`），`Composer` 仅在 `collaboration` 存在时渲染入口：`ui/src/components/Composer.tsx:1223-1231` |
| AC-009 | 已实现 | 文案全部 `t()`；焦点陷阱 `useFocusTrap(dialogRef, open)`（`CollaborationDialog.tsx:66`）；状态播报用 `role="status"` / `role="alert"`（`:387-396`），等价于 `aria-live` |
| AC-010 | 未验证 | 版本化 + 上限 + 损坏降级已实现（见 AC-006），但**「并发保存不丢失更新」无串行化实现也无测试**（localStorage 读改写，`collaboration.ts:346-383`） |
| AC-011 | 已实现 | artifact 身份/版本链/归属/回声抑制：`ui/src/collaboration.ts:172-229`、`ui/src/collaboration.test.ts:107-162` |
| AC-012 | 已实现 | 阶段后端预检（缺失/未信任/terminal/ssh）在创建线程与 worktree 前拒绝：`ui/src/collaboration.ts:100-121`、`ui/src/collaboration.test.ts:164-214`；失败后已完成阶段保留：`collaborationRun.test.ts:369-427` |
| AC-013 | 已实现 | `orchestration_collaboration_start/finish` 逐阶段调用与参数断言：`ui/src/state/collaborationRun.test.ts:263-367`；start 失败则不发送提示：同文件 `:429-459` |
| AC-014 | 已实现 | 阶段结束（成功/失败/取消）调用 `workspace_git_worktree_remove`，失败只记日志：`store.ts:2553-2576`、`collaborationRun.test.ts:461-565`；共享模式不调用：`:543-565`；Rust 侧 `apps/desktop/src-tauri/src/workspace.rs:3276` |
| AC-015 | 已实现 | 运行后恢复后端与工作区：`store.ts` 的 `runCollaboration` finally 分支 + `collaborationRun.test.ts:654-684`；即时取消与迟到返回不覆盖：`collaborationRun.test.ts:567-652` |

缺实现（保持草稿的原因）：

- FR-004 / AC-004：缺「取消单个阶段」入口（只能取消整次运行）。
- FR-005 的「重命名模板」无界面入口（`CollaborationDialog.tsx` 只有「保存为模板」与「删除模板」，`saveCustomTemplate` 支持按 id 覆盖但 UI 不暴露）。
- AC-007 / AC-010 无对应实现或测试，按代码无法判定为通过。

### 收敛核实（2027-01-01，第 2 轮：阶段交付）

本轮针对新增的 FR-012 至 FR-015、NFR-005 做实现前核实，结论：**全部未实现**，因此新增 AC 保持未勾选，规格状态维持「草稿」。

| AC | 结论 | 代码 / 测试证据 |
| --- | --- | --- |
| AC-016 | 未实现 | 无任何命令在阶段结束时采集该阶段 worktree 的改动统计：`ui/src/state/store.ts:2789-2801` 的 `buildStageArtifact` 只传 `output`（助手文本）；`CollaborationStageResult` 无 `changes` 字段（`ui/src/collaboration.ts`）；`workspace_git_worktree_diff_stat` 目前只被扇出对比面板调用（`ui/src/components/FanoutCompareDialog.tsx:128-134`） |
| AC-017 | 未实现 | 审查阶段工作树以 `collab-<code>-<index>` 从 base HEAD 派生，不含执行阶段分支（`store.ts:2652-2656` + `workspace.rs:3081-3084`）；`buildStagePrompt` 只注入 `previousOutput`（`collaboration.ts:241-245`），无改动摘要引用块，也无「无可审查改动」分支 |
| AC-018 | 未实现 | 阶段结束无条件删除：`store.ts:2839-2841` → `removeStageWorktree` → `workspace_git_worktree_remove` → `git worktree remove --force`（`workspace.rs:3262-3268`）；无「未提交 / 未保留则拒绝删除」判定，无保留失败路径 |
| AC-019 | 未实现 | 阶段工作树名按 index 递增互不相同（`store.ts:2652`），但无隔离断言测试；`ui/src/state/collaborationRun.test.ts` 无跨阶段隔离用例 |
| AC-020 | 未实现 | 无改动捕获逻辑，故无截断标注与产物密钥扫描断言；现有扫描见 AC-006 相关用例 |

本轮同时确认：修复所需的三个底层能力**均已存在**，不需要新写 diff 逻辑——`workspace_git_worktree_diff_stat`（覆盖已跟踪与未跟踪）、`review_package`（commit 范围的 log+stat+diff 与截断标注）、`worktree_child_target`（`.worktrees` containment 与 reparse point 拒绝）。唯一需要扩展的接口是 `create_worktree_in` 的可选 `start_from` 参数。

## 方案要点

### 2027-01-01 批次 9（FR-012 至 FR-015、NFR-005：真实改动捕获与删除前保留）

**问题**：「执行 → 审查」链路传递的是助手文本而非代码改动；阶段工作树在结束时被 `--force` 删除，未提交改动直接丢失。

**总体方向**：让「改动」成为一等阶段产物，并在删除工作树之前先把它变成不会丢的东西。分三步，顺序不可颠倒——**先保留，再传递，最后才允许删除**。

**第 1 步 · 捕获（FR-012）**

- 阶段结束时（成功、失败、取消三种路径都要走），在**该阶段自己的 worktree 目录内**统计相对基线的真实改动：复用 `workspace_git_worktree_diff_stat`（`workspace.rs:3458`），`base` 取该 worktree 创建时的提交（`git worktree add` 的起点，可由 `git rev-parse HEAD` 在 worktree 内取得）。
- 该命令已覆盖已跟踪改动的增删行与未跟踪文件清单（`workspace.rs:3399-3410`），因此**不新增 diff 统计逻辑**，只新增一次调用与结果落位。
- 结果写入阶段结果（`ui/src/collaboration.ts` 的 `CollaborationStageResult`）：新增 `changes` 字段，形如 `{ status: "captured" | "none" | "unavailable", reason?: string, files: [{path, added, removed, untracked}], truncated: boolean, base?: string }`。`status` 三态对应 FR-012 的「有改动 / 本就没有改动 / 不可用并说明原因」，杜绝伪造数字。
- 体量上限沿用既有 `MAX_GIT_DIFF_BYTES` 语义（超限插入截断条目），并在 `truncated` 上标注，满足 NFR-005。
- 未选方案：让执行阶段 agent 自己生成 diff 文本塞进产物。否决——那仍是一段文本而非结构化改动，且模型自述不可信（这正是本次要修的病症）。

**第 2 步 · 传递（FR-013）**

- 审查阶段必须能碰到执行阶段的真实改动。**首选形态：让审查阶段工作树以执行阶段分支为起点**（`git worktree add -b <review-branch> <path> siduo/<execute-name>`），这样审查阶段读到的就是执行后的事实，而不是一段转述。
- 因此 `create_worktree_in` 需要一个可选的 `start_from` 参数（缺省保持当前 HEAD 起点，delegation 与 fan-out 的既有调用不变）。这是本批唯一的 Rust 签名扩展。
- 审查阶段的提示里同时带两份内容：既有 `previousOutput` 引用块（保留，行为不变）+ 一条「执行阶段改动摘要」引用块（文件清单与增删行）。二者都是**不可信引用块**（`quoteUntrusted`），不得进系统指令位置。
- 执行阶段无可捕获改动时，提示中必须显式写明「无可审查改动」及原因（`status` 为 `none` / `unavailable`），使审查阶段不会在缺少输入时对具体代码下结论——这正是 FR-013 的后半句。
- 未选方案：把完整 diff 正文贴进提示（超过 2000 字截断上限、且必然截断）。否决——保留摘要与可访问的工作树/分支，审查阶段需要细节时自己去看文件。

**第 3 步 · 删除前保留（FR-014）**

- 删除工作树之前先判断「改动是否已经不会丢」。判定顺序：
  1. 工作树内无改动（`changes.status` 为 `none`）→ 允许删除。
  2. 工作树内有改动且**已提交**到阶段分支 → 允许删除工作树目录，**分支保留**。
  3. 工作树内有改动且**未提交** → **禁止删除**。此时把改动显式保留（提交到阶段分支，或导出为工作区内可读文件），保留成功后允许删除；保留动作失败则**保留现场不删**，并把失败原因写进阶段结果（用户可见）。
- 判定与保留都发生在 Rust 侧（已有 `workspace_git_worktree_remove` 命令、`require_trusted_workspace` 与 `.worktrees` containment 校验可复用），前端只负责呈现结果，不参与「能不能删」的裁决。
- 不自动提交、不自动合并、不自动推送：提交是**保留手段**，由司舵在用户已授权的工作树内代为执行一次提交（与既有 `review_package` 依赖「已提交内容」的既有约定一致），且提交不推送、不改主分支。若保留路径不可用则走「不删、如实报错」的降级。
- 未选方案：把工作树全部永久保留。否决——不清理会累积 `.worktrees` 目录；未选方案：删除前一律提交。否决——无改动的阶段不该产生空提交。

**第 4 步 · 隔离（FR-015）**

- 各阶段工作树路径保持 `collab-<code>-<index>` 形态，互不相同；清理只针对本阶段路径，命令层已有 containment 校验（`worktree_remove_target` → `worktree_child_target`）保证不会越界删到别的阶段。
- 阶段间传递内容仍只有带来源标注的产物与改动摘要引用块；不引入跨阶段的工作区共享。
- 顺带修正：`removeStageWorktree` 目前的调用点是 `finally` 中的无条件删除（`ui/src/state/store.ts:2839-2841`），改为按上述判定分支；`activeTrack.worktrees` 的兜底清理（`:2846-2847`）走同一判定，避免运行被中断时绕过保留规则。

**兼容与开关**

- 不新增功能开关、不新增后台进程、不新增依赖：改动统计、worktree 创建与删除命令全部已存在（仅 `create_worktree_in` 增加一个可选参数）。符合宪法 IV/VII。
- 老版本已持久化的协作运行记录没有 `changes` 字段，按「无改动信息」降级读取，不得崩溃（NFR-004 的版本化兼容要求）。

### 2026-12-28 批次 8（FR-009/FR-010/FR-011 引擎并入、worktree 清理、即时取消与恢复）

- `apps/desktop/src-tauri/src/orchestration.rs`：新增命令 `orchestration_collaboration_start`（按默认/协作限额创建 dispatched 任务，返回 Task）、`orchestration_collaboration_finish`（outcome succeeded/failed 提交）、`orchestration_collaboration_cancel`（cancel_task），注册 `main.rs`/`build.rs`/`capabilities/default.json`/`permissions/autogenerated/`。
- `apps/desktop/src-tauri/src/workspace.rs`：新增 `workspace_git_worktree_remove`（本地作用域 + 信任 + 活动工作区校验、`.worktrees/<name>` containment、`git worktree remove --force` + prune），注册命令与权限并更新 `scripts/workspace-guard-manifest.json`。
- `ui/src/state/store.ts`：`runCollaboration` 记录原始后端/工作区、stage 创建/完成/取消时调用编排命令、阶段结束清理 stage worktree、`finally` 恢复全局选择；模块级记录当前运行与阶段任务，`cancelCollaboration` 立即标记运行记录并调用 `cancel()` 与编排取消命令。AC-004 增补：模块级 `collaborationCancelledStages: Set<number>` 跟踪 per-stage 取消，`cancelCollaborationStage(index)` 即时标 running/pending 阶段为 cancelled 并取消对应编排任务；阶段循环在 send 前后、catch 与循环开头设检查点，命中时调 `settleCancelled(tracked, index)` 并 `continue`（非 `break`，否则会退出整个 run），其他阶段结果与 worktree 保持不变。

- **模板模型**：模板记录 `{id, name, stages: [{role, backendId?, model?, prompt}], isolation}`；内置一条只读「计划→执行→审查」模板；自定义模板存版本化本地存储（只存后端 id/模型名/提示，不含凭据）。
- **创建流程**：新建线程 UI 增加模板选项；选择后按阶段显式选后端（列表来自现有 `backend_list` 过滤已信任/启用/允许被委派）；创建时复用 `submitFanout` 的 worktree 创建与线程 upsert，再写入协作任务记录（复用 `orchestration.rs` 的 Task/Dispatch 结构或新增独立加锁存储）。
- **阶段执行**：按顺序推进；上一阶段输出生成带来源的引用块（复用 `[system]` 注入修复后的引用块格式与 2000 字截断）；每阶段启动独立线程并按阶段绑定后端/模型；失败状态与重试入口持久化。
- **审批与停止**：复用现有审批冒泡与按连接路由；停止父任务复用 `cancelThreadSessions` 级联；取消单阶段只停止对应线程与 Dispatch。
- **审查包**：审查阶段提示要求调用既有审查包能力；结果视图读取审查包与阶段状态，展示耗时与 token（来自既有用量聚合）。
- **未选方案**：新增独立常驻编排服务（违反简单优先与不新增后台服务）；自动选择最便宜/最强后端（违反「不替用户选后端」与非目标）；把阶段输出写入系统提示（违反 FR-003 与安全边界）。
- **产物与中继纪律（2026-12-28，借鉴 A2A Artifact 与 collaborative-task 实验扩展）**：`ui/src/collaboration.ts` 的 `CollaborationStageResult` 新增 `artifacts[]`（`CollaborationArtifact`：`artifactId/name/mediaType/sha256/bytes/producer/supersedes?`），以 `crypto.subtle.digest("SHA-256")` 从完整阶段输出计算；`artifactId = artifact:<name>:<sha256>`，`name` 固定为 `<role>.md`，`supersedes` 从既有运行记录中同 name 的最新 artifact 取。`buildStagePrompt` 接收来源归属并放进第 1 行（来源角色/线程/artifactId），正文仍走 `quoteUntrusted(truncateForHandoff(...))`。新增纯函数 `artifactsForStage` 过滤掉与接收方同 `runId + role` 的自有产物（回声抑制）；每个阶段的 `producer` 携带运行 id、阶段序号、角色、backendId 与 threadId（运行 id 即 `contextId`，threadId 为接收方自己的 id，来源 id 只写在归属说明里，不做跨线程写入）。
- **能力预检（FR-008）**：`runCollaborationTemplate` 在创建任何线程/worktree 之前调用 `backend_list`（仅 Tauri 可用时），要求每个阶段 backendId 命中配置、`isTrustedBackend`、非 terminal、非 ssh；不满足时抛错并带阶段角色/后端/原因。失败阶段只把该阶段标 `failed` 并结束线性流程；后续保持 `pending`，已完成阶段及其 `artifacts` 立即 `saveCollaborationRun` 保留（现有 `break` 语义保留）。

## 宪法检查

- [x] I. 规格先行：模板、创建、传递、审批、存储与结果已写入 `PRODUCT.md`（FR-001 至 FR-006）；阶段交付（FR-012 至 FR-015、NFR-005）已写入 `PRODUCT.md`。
- [x] II. 验证门禁：组件/Rust/端到端测试与 presubmit 覆盖（实现时补全）。
- [x] III. 安全边界：子阶段权限不放大、审批由用户回答、不传密钥、阶段输出不可信；改动捕获只读工作树内 `.worktrees` 下的路径，越界由既有 containment 校验拒绝，保留提交不推送、不改主分支。
- [x] IV. 补丁与依赖：不新增 goose 补丁与依赖；未选独立编排服务。改动统计、worktree 创建/删除命令均已存在，仅 `create_worktree_in` 增加一个可选 `start_from` 参数。
- [x] V. 许可证与来源：无外部源码复制。
- [x] VI. 界面与文案：文案走 `t()` 中英文成对，键盘与焦点可达；新增的改动摘要与保留结果文案须同样成对添加。
- [x] VII. 简单优先与可回滚：复用既有线程/worktree/审查包与既有 diff 统计命令；功能开关关闭即隐藏入口并回退。

**结论**：无违反。

## 复杂度跟踪

无。模板与执行复用既有线程、worktree、委派与存储模式，不新增依赖或后台服务；若实现时需要独立持久化文件，沿用 `persist::with_locked_file` 与版本化格式并记录在实现提交中。

## 风险

- 多阶段串行创建可能放大 worktree 与子进程数量：需要并发上限复用现有委派额度并测试清理。
- 阶段输出截断可能丢失关键上下文：需要在提示中说明可引用审查包/文件而不是无限粘贴。
- 与既有扇出的 worktree 清理交互：失败重试必须避免残留工作树。
- **保留提交会改变用户的 git 状态**：为避免丢失改动而提交的代为提交动作会在阶段分支上产生用户此前没有的提交。缓解：只提交不推送、只提交到 `siduo/<name>` 阶段分支不动主分支、提交信息标明来源阶段；FR-014 的「保留失败则不删并报错」保证任何无法安全保留的情况都不会静默丢数据。
- **审查阶段从执行阶段分支派生会放大分支数量**：每阶段多一个 `siduo/<name>` 分支，且不再与 base HEAD 同源。缓解：分支沿用既有命名与既有删除语义（只删工作树不删分支），并在结果中展示各阶段分支，便于用户自行清理。
- **改动统计与实际提交之间存在时间差**：捕获发生在阶段结束时，若此后用户手动改动工作树，统计会与最终状态不一致。缓解：统计标注捕获时点与基线，不宣称是「最终状态」。
- **老运行记录缺 `changes` 字段**：按无改动信息降级，不得崩溃。

## 测试

- UI：模板选择器后端过滤、未选禁用、共享工作区风险确认、阶段状态与结果视图、无障碍与 i18n（FR-001、FR-002、FR-006、NFR-003）。
- Rust/状态：模板存储版本化/大小上限/损坏与并发（FR-005、NFR-004）；阶段级联停止/单阶段取消（FR-004）；引用块与 2000 字符截断（FR-003、NFR-001）。
- 端到端：fake agent 三阶段模板跑通并产出审查包（FR-002、FR-006、SC-001）。
- 产物与预检：`ui/src/collaboration.test.ts` 覆盖 artifact 派生/版本链/发送者归属/回声抑制与阶段能力预检；`ui/src/state/store` 协作运行测试覆盖预检拒绝与失败后已完成阶段保留（FR-007、FR-008）。
- **阶段交付（FR-012 至 FR-015、NFR-005）**：
  - Rust：`create_worktree_in` 增加 `start_from` 后，工作树可从既有分支派生（`git worktree add -b <name> <path> <start_from>`）；`workspace_git_worktree_remove` 在「有未提交改动且未保留」时必须返回明确错误而不是删除；保留提交只落在阶段分支。
  - 状态层：`ui/src/state/collaborationRun.test.ts` 覆盖——执行阶段改动被写入阶段结果 `changes`（含未跟踪文件与增删行）；`status` 为 `none` / `unavailable` 时如实标注且不伪造数字；清理判定按「无改动 / 已提交 / 未提交未保留」三分支分别断言（前两者删工作树、第三者保留现场）；审查阶段工作树起点是执行阶段分支且两阶段工作树路径不同；清理执行阶段工作树不影响审查阶段产物。
  - UI：`ui/src/components/settings/CollaborationSettings.tsx` 的阶段结果展示改动摘要与保留结果，`ui/src/i18n.ts` 中英文成对，`i18n.test.ts` 通过。
  - 端到端：fake agent 三阶段用例中执行阶段真实写文件，断言审查阶段能读到被改文件内容（SC-005）与改动留存率 100%。

## 回滚

- 关闭多后端或本功能开关隐藏入口，既有新建会话路径不变。
- 删除模板存储文件与协作结果文件即可清除状态；不加 goose 补丁、无需重建 sidecar。
- **阶段交付批次回滚**：改动全部落在「阶段结果新增可选字段」与「删除前判定」两处，回滚方式是撤销判定逻辑、恢复原有无条件删除行为；`create_worktree_in` 的 `start_from` 为可选参数，撤销后既有 delegation 与 fan-out 调用不受影响。老运行记录缺 `changes` 字段时降级读取，不需要数据迁移。

## 修订记录（2027-01-01）

- 创建入口缺省态口径（AC-001）：产品口径定为「任一阶段未选后端时按钮为禁用态」，而不是「点击后报错」。AC 措辞补上禁用原因提示与可访问性要求（`aria-describedby`/可访问名称覆盖原因），与 `ui/src/components/CollaborationDialog.tsx:406-413` 现状（只按 `busy` 禁用、未选后端点击才报错）的差集仍记为缺口，代码另派；本轮只改规格，未删除或放宽任何 AC。

## 修订记录（2027-01-02）

- **缺陷（FR-013）**：`ui/src/state/store.ts` 的 `runCollaboration` 把阶段改动统计拼在助手输出**之后**（`previousOutput + "\n\n" + describeStageChange(...)`），而 `buildStagePrompt` 用 `truncateForHandoff` 从**头部**截到 `MAX_HANDOFF_CHARS = 2000`。执行阶段自述超过 2000 字时，末尾改动块被整体替换为 `[已截断]`，审查阶段只剩一段描述改动的文本；正文截在中间时还会把某行文件统计切成半截。
- **修订**：`ui/src/collaboration.ts` 新增 `stageHandoffText(previousOutput, change, max?)`——改动块排在交接文本**最前**并优先占用字符预算，超额时只截助手散文（保留 `[已截断]` 标记），文件统计行与「（未跟踪）」标注完整保留；改动块自身超预算时按整行丢弃（`keepWholeLines`），不把某行统计切成半截；`change` 缺失时行为与 `truncateForHandoff` 一致。`ui/src/state/store.ts` 改为调用它并删除尾部拼接。
- **测试**：`ui/src/collaboration.test.ts` 新增 `keeps the change block when a long stage narration is truncated (FR-013)`，断言超长散文被截断且 `[已截断]` 仍在，同时改动统计标题、两行文件统计（含未跟踪标注）与审查阶段提示内容均保留。
- 需求口径未变：`PRODUCT.md` 的 FR-013 / AC-017 措辞不改，本次仅补齐实现。
