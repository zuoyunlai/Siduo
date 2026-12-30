# 任务简报与审查包 — Tech

- 关联 `PRODUCT.md`：`docs/specs/task-review-package/PRODUCT.md`

## 现状代码

- `apps/desktop/src-tauri/src/review_package.rs`：审查包构建、引用校验、id 清洗、截断与写文件命令；验收单复用其审查目录写入守卫与 git 事实。
- `apps/desktop/src-tauri/src/acceptance_sheet.rs`：验收单聚合、未验证项推导、SHA-256 指纹与写文件命令。
- `apps/desktop/src-tauri/src/main.rs`：注册审查包命令。
- `ui/src/ledger.ts`：账本解析，保留可选的简报路径与 base/head。
- `ui/src/useLedger.ts`：账本读取的共享钩子。
- `ui/src/components/TaskLedger.tsx`：查看简报与生成审查包入口。
- `ui/src/acceptance.ts`：把当前会话的工具调用、用量、模型与审批轨迹映射为验收单证据载荷。
- `ui/src/approvalTrace.ts`：本次应用运行内的有界审批轨迹环形缓冲（仅元数据，不落盘）。
- `ui/src/components/SubagentPanel.tsx`：子代理进度旁的账本摘要。
- `apps/desktop/src-tauri/skills/sdd.md`、`apps/desktop/src-tauri/skills/plan.md`：技能文档中的简报与审查包约定（2026-12-25 由司舵随包投放，经 `skill_pack.rs` 写入 goose 配置目录 `skills/`；不再由 goose 补丁承载）。
- `apps/desktop/src-tauri/src/skill_pack.rs` 与 `apps/desktop/src-tauri/src/main.rs`：启动时把 7 个内置技能同步到 goose 配置目录与已配置外部后端的全局技能目录（`adapter_facts::global_dir`，跳过 goose 预设），按 `.siduo-manifest.json` 记录所有权；`goose.rs` 的 `SKILL_BOOTSTRAP` 提供全局技能引导（FR-014、FR-015）。
- `ui/src/useLedger.ts`、`ui/src/components/TaskLedger.tsx`：账本加载完成状态与桌面端空态提示（FR-016）。

## 方案要点

- 审查包按固定模板拼接提交列表、变更统计与差异；只对差异段施加字节上限并在字符边界截断（FR-002、NFR-001）。
- 引用校验限定 4 到 40 位十六进制；git 以参数数组调用并设置禁用交互与系统配置（FR-005）。
- git 读取统一经 `platform::git_command`（`-c core.fsmonitor=false`、`-c log.showSignature=false`、`GIT_CONFIG_NOSYSTEM=1`）；`log` 显式 `--no-show-signature`，`diff`/`diff --stat` 加 `--no-ext-diff --no-textconv`，阻断仓库级 `gpg.program`/textconv 驱动执行（FR-002，2026-12-28）。两个写命令入口（`write_review_package`、`write_acceptance_sheet`）在 `require_local_scope` 后调用 `workspace_trust::require_trusted`，未信任工作区在运行 git 与写文件之前即被拒绝（FR-002）。
- 任务 id 清洗保留 `[A-Za-z0-9._-]`，其余替换为 `-`，空值回退为 `task`（FR-004）。
- 写文件前创建工作区下的审查目录，返回相对路径与是否截断（FR-002、FR-003）。
- 简报路径经现有工作区文件读取命令读取，越界由该命令拒绝（FR-007）。
- 共享钩子把账本读取从账本组件抽到一处，供任务账本与子代理面板复用（FR-008）。
- 任务账本与子代理面板（含其中的 SDD 任务摘要）与聊天内容同宽并保留 `mb-2` 间距：接受可选 `contentWidth`，有值时对根 `details` 施加 `max-width` 并保持 `mx-auto` 居中，与「本轮改动」折叠块同一模式；缺省仍为全宽。缺 base/head 的任务入口保持可见但禁用并写明缺失原因，替代旧的“直接隐藏入口”。
- 未选方案：在应用内维护或回写账本；账本归模型所有，应用回写会造成双向写入冲突。
- 验收单命令 `write_acceptance_sheet` 先 `require_local_scope`，再进入 `write_acceptance_sheet_at`：从工作区 `.siduo/sdd/ledger.json` 只读定位任务并取 base/head，要求两者为十六进制 commit id；简报经 `workspace::read_text_file` 读取（`resolve_within` + `open_file_within`，拒绝越界与符号链接，读取失败整体报错）；git 事实复用 `review_package`（提交、统计、截断标志），完整 diff 不嵌入验收单（FR-009、FR-010）。
- 验收单写入 `.siduo/sdd/reviews/<safe_task_id>.evidence.md`，与审查包共享同一套目录守卫（逐级拒绝符号链接/junction、`open_dir_guard`、原子写）与 id 清洗，因此不会覆盖 `.review.md`（FR-009、FR-012）。
- 任务简报正文按原文嵌入验收单（超长截断），仅把围栏代码块之外的 Markdown 标题统一降两级，避免简报的 `#`/`##` 打乱验收单大纲；代码围栏内原样保留。
- 执行事实只接收元数据：工具标题、状态、toolKind、结构化 outcome 的 code/retryable；不接收工具输出正文、rawInput 或附件内容。标题等元数据经现有 `redaction::redact_if_secret` 规则脱敏，压平换行并按 200 字符截断，表格单元格转义竖线。审批轨迹由 store 在审批请求被允许/拒绝/取消的解析点写入内存环形缓冲（最多 200 条），按当前会话与后端过滤；验收单最多列 100 条（FR-010、FR-012、NFR-004）。
- 未验证清单由 Rust 统一推导：无简报、账本结论未独立核验、提交/统计/diff 截断、正文超限、工具/审批列表截断、无测试类命令观测（按工具标题关键词匹配，明确标注为启发式）、工具失败/未完成、缺少结构化 outcome、无退出码、审批轨迹范围、执行事实仅当前会话且未按任务切分（可能含同会话其他任务的调用）、变更仅含 base..head、用量缺失。`unverified` 返回条数供界面提示（FR-011）。
- 指纹使用现有 `sha2` crate：对 `## 生成指纹` 之前正文的 UTF-8 字节计算 SHA-256，指纹段再写应用版本（`CARGO_PKG_VERSION`）、后端、模型与生成时间；明确标注“完整性摘要，不是签名”（NFR-003）。
- 审批轨迹在 `store.ts` 的四个解析点记录：`answerPermissionForSession`（允许/拒绝/取消）、`resolvePermissionsForSession`、`resolveAllPermissions` 与 `cancelBackendRequests`（取消）。
- 未选方案：纯前端拼接后调用通用写文件；会绕开既有审查目录安全校验，也把路径校验、截断与指纹重新散落到 UI。被拒绝的持久化方案：把审批轨迹写入磁盘或账本，扩大敏感记录面且超出原型范围。
- 产物描述（FR-013）：`review_package::write_review_artifact` 在完成既有目录守卫与符号链接检查后，先读取目标现有内容（若存在且非链接）计算旧版本摘要，再原子写入新内容并计算新摘要；`ArtifactRef` 由 `name + sha256` 派生 `artifactId`（`artifact:<name>:<sha256>`），`supersedes` 取旧内容对应的同格式 id。`ReviewPackageResult` 与 `AcceptanceSheetResult` 新增 `artifact` 字段，原 `path/bytes/truncated/unverified/fingerprint` 不变；`sha2` 复用既有依赖，不新增存储文件。
- 批次 26（FR-013 版本链锁与去自指）：`artifact_ref` 仅在上一版内容与本次不同时才产生 `supersedes`，相同内容省略（避免自指）；`write_review_artifact` 把符号链接检查、读取上一版、比较与写入放进 `persist::with_file_locks(&[target])` 同一文件锁内，内容相同不重写文件。测试 `unchanged_content_does_not_rewrite_or_self_supersede`、`concurrent_writes_to_the_same_artifact_lock_and_never_self_supersede`；`ensure_review_directory` 的 `fs::create_dir` 容忍并发 `AlreadyExists` 并重新校验该路径仍是非链接目录。
- 触发修复（FR-014）：`SKILL_BOOTSTRAP` 增加 sdd 触发句并升到 `SIDUO_BOOTSTRAP: v5`；`sdd.md` 的 description 增加任务账本、任务简报、审查包、验收单关键词；`plan.md` 把加载 `sdd`、维护账本与写简报列为多任务实现计划的明确要求。
- 外部后端投递（FR-015）：`skill_pack::sync_bundled_skills_for_external_backends(home, presets)` 复用既有“缺失 / 与内置一致 / 由司舵写入且未改”三类可写判定，把 7 个内置技能写入每个已配置外部后端预设的全局技能目录（`adapter_facts::global_dir`），跳过 goose 预设；沿用目标目录内 `.siduo-manifest.json` 记录哈希，用户修改或自建的同名技能保留不动；启动时对 `backends.profiles` 的预设去重后同步，失败仅写日志不阻断启动。
- 空态（FR-016）：`useLedger` 返回 `loaded` 标记；`TaskLedger` 在桌面端（`isTauri()`）读取完成后确认账本缺失或 `tasks` 为空时渲染可见空态（含 `.siduo/sdd/ledger.json` 与 `sdd` 技能说明），不调用任何写命令；账本存在或解析失败时行为不变。

## 宪法检查

- [x] I. 规格先行：简报查看、审查包生成、验收单与摘要展示已写入 PRODUCT。
- [x] II. 验证门禁：Rust 单测、组件测试与 presubmit 覆盖。
- [x] III. 安全边界：引用与路径校验先行，审查包与验收单限制在工作区内，验收单不写工具输出正文。
- [x] IV. 补丁与依赖：文档补丁最小，不新增依赖。
- [x] V. 许可证与来源：未复制外部源码。
- [x] VI. 界面与文案：新增文案走 `t()`，中英文成对。
- [x] VII. 简单优先与可回滚：复用账本与文件读取命令；移除入口即回退。

**结论**：无违反。

## 风险

- 超大仓库的 git 差异仍可能耗时，需靠字节上限与错误处理兜底。
- 任务 id 清洗规则若过宽可能产生同名文件，需要文档约定。
- 账本由模型写入，字段缺失时界面要优雅降级。
- 验收单可能给评审者“已证明正确”的错觉：文案固定声明“不是正确性证明”，所有缺口进入未验证清单；没有观测到的内容保持“未知”。
- 审批轨迹仅覆盖本次应用运行内通过审批卡处理的请求，应用重启前的审批未知；执行事实仅覆盖生成时的当前会话转录。
- 测试类命令按标题关键词启发式识别，可能漏判；验收单不把启发式结论当作测试通过证明。
- 任务简报由 agent 撰写，可能照着容易验收的标准写；验收单保留原始简报并提示未独立核验。

## 测试

- `review_package.rs` 内联测试：构建内容、非法引用、非 git 目录、截断、id 清洗、写文件（FR-002 至 FR-006、NFR-001）。
- `review_package.rs` 内联测试：恶意仓库 `log.showSignature`/`gpg.program` 与 textconv 驱动不执行（marker 不生成）；`workspace_trust.rs` 结构测试断言两个写命令的 `require_trusted` 先于动作（FR-002、AC-018）。
- `ui/src/ledger.test.ts`：简报字段保留与缺失兼容（FR-001）。
- `TaskLedger.test.tsx`：查看简报、生成审查包与截断提示（FR-001 至 FR-003）。
- `SubagentPanel.test.tsx`：账本摘要（FR-008）。
- `acceptance_sheet.rs` 内联测试：六段内容、指纹可重算、缺失简报/审批/outcome 的未验证项、越界简报拒绝且不写文件、id 清洗、`.review.md` 不被覆盖、工具/审批/简报/正文截断、缺少 base/head 与账本缺失的错误路径（FR-009 至 FR-012、NFR-003、NFR-004）。
- `ui/src/acceptance.test.ts` 与 `approvalTrace.test.ts`：工具项映射（不携带输出正文）、未验证审批轨迹过滤、模型/用量/后端采集与环形缓冲上限。
- `TaskLedger.test.tsx`：生成验收单成功显示路径与未验证项数量，失败显示错误与原因（FR-009、FR-011）。
- 产物描述（FR-013）：`review_package.rs` / `acceptance_sheet.rs` 测试断言 `artifact.sha256` 与磁盘内容一致、内容变化后 `artifactId` 变化且 `supersedes` 指向旧 id、首次生成无 `supersedes`。
- 触发与投递（FR-014、FR-015）：`goose.rs` 测试断言 `AGENTS.md` 含 sdd 触发句与唯一 `SIDUO_BOOTSTRAP: v5`；`skill_pack.rs` 测试断言 `sdd`/`plan` 技能关键词、外部后端全局目录写入、用户修改的同名技能不被覆盖、goose 预设不创建 `.agents/skills`、重复同步幂等。
- 空态（FR-016）：`TaskLedger.test.tsx` 断言账本缺失与空 `tasks` 时显示空态文案、账本存在时不显示空态、非桌面环境不读取也不渲染空态。
- `scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat` 与 UI 构建（SC-002）。

## 回滚

- 移除任务账本中的“生成验收单”入口即可隐藏验收单，命令保留但不再调用；审批轨迹仅内存存在，重启即清空。
- 移除任务账本与子代理面板中的入口即可隐藏功能，命令保留但不再调用。
- 审查包与验收单为普通 Markdown 文件，删除 `.siduo/sdd/reviews/` 即清理。
- 账本字段为可选，移除后旧账本仍可解析。
- 回退触发修复：恢复 `goose.rs` 的 `SKILL_BOOTSTRAP` 文案与版本、`skills/sdd.md` 与 `skills/plan.md` 的说明即可；空态与外部投影同理，删去调用即可恢复旧行为。外部后端全局目录内由司舵写入的技能带 `.siduo-manifest.json`，删除该目录下对应技能与清单文件即清理。

## 复杂度跟踪

不新增运行时依赖、后台服务、配置项或持久化存储。

被拒绝的更简单方案与理由：

- 纯前端拼接 + 通用写文件：会绕开审查目录的符号链接/junction 守卫，并把路径校验、截断、指纹散落到 UI；复用审查包写入守卫并新增一个聚合命令改动面更小。
- 审批轨迹持久化到磁盘：扩大敏感记录面，超出只读原型范围；改为内存有界环形缓冲并把“重启前审批未知”写进未验证清单。
- 在应用内新建独立评测/账本服务：不需要，现有账本、转录、用量与审查包命令已覆盖数据来源。
