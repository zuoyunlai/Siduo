# 司舵全仓审计报告（2026-12-28）

- 审计对象：`G:\Siduo` @ `main ab42edb`（2026-12-28，v0.6.0 之后；A2A 语义编排刚落地）
- 关联修订台账：[`remediation-ledger-2026-12-28.md`](remediation-ledger-2026-12-28.md)（阶段 1 条目的规格、修复、测试与完整验证记录）
- 审计方式：六条只读深读线并行（ACP 桥接 / 编排与司舵 MCP / 安全边界 / UI 架构 / Host 资产层 / 治理门禁）+ 主控逐条抽检关键证据；与 `full-repo-audit-2026-12-24.md`、`2026-12-27-code-audit-report.md`、`remediation-ledger-2026-12-27.md` 对账去重
- 代码规模：Rust 87 文件约 6.9 万行；UI 282 个非测试文件约 6.7 万行；`patches/goose/*.patch` 53 个；`docs/specs/` 67 个目录（含 `_template`）；`docs/adr/` 10 份
- 约束：全程只读，未修改源码；不跑完整 `presubmit`、`cargo build`、e2e、goose 补丁重构建（详见 §8）
- 说明：审计期间工作区出现另一会话的 `logging-resilience` 改动（`logging.rs`、`docs/specs/README.md`、`docs/specs/logging-resilience/` 等），与本审计无关联、未纳入结论；该改动随后由另一会话提交为 `39a457d fix(logging): stderr 管道关闭时不再 panic 阻断 ACP 握手`，不影响本次审计基线

## 0. 结论摘要

**工程基础很强，但尚未达到"最优化"。** 司舵已经是一个优秀的"多后端 ACP 桌面控制台"，还不是成熟的"多 Agent 协议平台"。最优先的矛盾不是继续加功能面，而是四件事：**安全边界、编排事务语义、MCP 协议面、补丁预算度量**。

| 维度 | 判断 | 说明 |
|---|---|---|
| 工程与测试基线 | 强 | 规格先行、门禁密；UI 277 个测试文件、Rust 测试 1000+（`#[test]` 1022 处计数）、e2e 54；12-27 审计的 2 个 P1 与多数 P2 已收口 |
| 单机多后端架构 | 较强 | 每后端独立 `AcpBridge` + `RuntimeRegistry`；前端按 `backendId:sessionId` 隔离；桥接层职责清楚 |
| 多 Agent 协作闭环 | 不足 | 仍是"单向任务派发"：答复无回传通路、完成与唤醒非原子、claim 无租约、MCP 工具面几乎无 schema |
| 协议合规 / 互操作 | 分层看 | ACP 是强项但 `session/resume` 有漏口；MCP server 不合规；**A2A 仅借鉴语义，无线协议、对外互操作 = 0** |
| 安全边界 | 单点很强、整体有洞 | 路径/凭据/脱敏体系成熟，但本次发现 3 个条件触发的高危缺陷 |
| 治理与度量 | 有门禁，目标未真考核 | 补丁预算不检验 ≥30%/≥50% 目标，维护类别可无证据"洗"出预算 |

### 最该先做的 5 件事

1. 修 3 个 P0：Git 仓库配置执行、团队资产导入 containment 起点错误、委派 `childThreadId` 接管已有线程。
2. 把编排写路径做成真正事务：失败不落盘、`worker_done` 与 wake 同一次 mutate、限额入锁、claim 租约与回收、ask/gate 答复回传 worker。
3. 补齐 MCP server 协议面：真实 `inputSchema`、`isError` 语义、版本协商；否则模型无法可靠调用委派工具。
4. 桥层覆盖与脱敏一致性：`resume` 纳入凭据改写/注入、WS 分片重组后再脱敏、cancel 代际保护、控制请求统一超时。
5. 治理硬约束：冻结 2026-12-24 补丁基线并直接校验下降比例；复杂度跟踪与 eval 接真门禁。

## 1. 协议架构现状（ACP / MCP / A2A）

- **ACP（主力协议）**：统一桥已承担票据鉴权、方法级审计、审批归属、显示脱敏、MCP 凭据注入，是产品核心资产。缺口：`session/resume` 未进凭据改写白名单（`mcp_secrets.rs:179,211`）；WS 续帧绕过服务端脱敏（`acp_bridge/ws_protocol.rs:173-180,451-456`）；标准更新 `current_mode_update` 被丢弃、`session_info_update` 仅处理 goose 扩展（`connectionNotifications.ts:45-59`）。
- **MCP**：Host 注册表 + 逐后端授权 + 桥内凭据解析方向正确；但司舵 MCP server 工具描述为 `inputSchema: {}`（`siduo_mcp.rs:325-336`），业务错误返回 JSON-RPC `-32602`（`:405-411`）而非 `result.isError`，`initialize` 固定回 `2025-06-18`、notification 也会回包。模型/客户端无法按 MCP 规范正确调用委派工具（目前只能靠阅读 `siduo_guide` 文本）。
- **A2A**：`orchestration.rs` VERSION=2 引入终态不可变、`contextId`/`referenceTaskIds`、实体 `revision` 增量读模型、`ArtifactRef` 版本链，方向正确；但全仓无 Agent Card、`message/send`、`tasks/get` 等 A2A 端点，规格亦明确"不引入 A2A 协议栈"（`docs/specs/multi-backend/TECH.md:62`）。**对外只能称"A2A 对齐的任务语义"，不能宣称 A2A 兼容**；若需互操作，应做一个 A2A 协议适配器挂到现有编排服务上（Agent Card + 任务提交/订阅），而不是重写核心引擎。
- **深度契约协商（ADR 0009）**：目前是"被动展示"而非真协商——`activated` 从未由 sidecar 发出，`required` 仅出现在诊断快照，`sinceContract` 不参与判定，`unsupportedRequired` 只进测试/诊断，不在运行时阻断或提示（`backendContract.ts:138-156`；`patches/goose/0078-deep-contract-handshake.patch`）。要么改名"能力投影"，要么上移为真正的运行时契约并强制 required。

## 2. 验证记录

| 命令 / 检查 | 结果 |
| --- | --- |
| `node scripts/check-specs.mjs` | exit 0，`specs ok (0 findings)` |
| `node scripts/check-backend-contract.mjs` | exit 0，`7 deep capabilities, 53 patches attributed (39 private in-process)` |
| `powershell -File scripts/check-patch-weight.ps1` | `result=REPORT_ONLY`；`patches=53 added=15593 removed=1143`；私有进程内 `39` 个 / `+15332` / `−1064`；触内层 `22`（41.5%）；top5 占 55.5% |
| `git grep` 证据抽检 | 逐条核对 P0/P1 行号（见 §7 核证台账） |
| 未运行 | 完整 `presubmit.ps1`、`cargo test/clippy/fmt`、`npm test`、e2e、`check-patch-compat -Pinned`、`test-goose-patches -Full`、`cargo deny` |

> 备注：12-27 台账自述完整 presubmit 因应用运行/Chrome/网络限制未执行；本轮同样未跑，需在收口时补跑。

## 3. 分维度评分（定性）

| 角度 | 评级 | 依据 |
|---|---|---|
| 架构清晰度 | B+ | 分层方向正确（Host 资产层 / 桥基线 / 深度契约 / 外部后端）；但存在两套编排账本、适配器事实表三处分裂、store.ts 4999 行 God store |
| 正确性与健壮性 | B- | 存储原子写强；编排写路径非事务、限额锁外校验、claim 无租约、cancel 竞态 |
| 安全与隐私 | B | 路径/凭据/脱敏主体硬；有 2 个跨信任边界的高危（Git 配置执行、团队资产 containment）与 MCP 凭据 name-only 绑定、WS 分片绕过脱敏 |
| 性能与资源 | B- | 桥热路径逐消息全量写审计 JSON、重载 registry；流式回复带动 App 顶层重渲染；轮询无条件写 store |
| 协议合规与扩展性 | C+ | ACP 桥仅覆盖 new/load；MCP server 不合规；A2A 无 wire；契约协商为展示层计算 |
| 可维护性与测试 | B+ | 测试厚、门禁多；复杂度跟踪只验非空、eval 未接 CI、文档多处漂移、补丁预算可自我达标 |
| 治理与度量 | C+ | 补丁预算与 ADR 目标脱钩、维护类别可洗预算、`docs/audit` 多轮报告并行 |

## 4. 问题清单

### 4.1 P0（3 条，条件触发但越信任边界）

#### P0-1 未信任仓库通过 Git 配置执行任意程序
- 位置：`apps/desktop/src-tauri/src/platform.rs:133-142`、`workspace.rs:2407-2414`、`review_package.rs:131-141,333-344`、`acceptance_sheet.rs:286-295`；入口 `ui/src/components/GitPanel.tsx:54`
- 机制：`git_command()` 只加了 `-c core.fsmonitor=false` + `GIT_CONFIG_NOSYSTEM=1`。仓库 `.git/config` 设置 `log.showSignature=true` 与 `gpg.program=<程序>`，打开 Git 面板执行的 `git log`（`workspace.rs:2412` 仅 `log --max-count <n> <format> --`）会运行该程序；`review_package.rs:133` 的 `git log` 同理。审查包 `git diff --no-color --no-ext-diff`（`:140`）缺少 `--no-textconv`，`.gitattributes` 的 textconv 驱动可执行；`write_review_package` / `write_acceptance_sheet` 不查信任门禁。
- 影响：未信任或受污染仓库，只要打开 Git 面板/生成审查包/验收单即可任意代码执行，绕过"不加载未信任工作区内容"的承诺。
- 修复：`git_command()` 追加 `-c log.showSignature=false`（阻断仓库配置驱动）；所有 `git log` 显式 `--no-show-signature`；所有 `git diff` 加 `--no-textconv --no-ext-diff`；两个写命令最先 `require_trusted`；补恶意 repo config 的 marker 负测。

#### P0-2 团队资产导入 containment 起点错误
- 位置：`apps/desktop/src-tauri/src/team_assets.rs:354-392`（检查循环）、`:460-498`（写入与备份）
- 机制：资产 path 是相对 `.siduo/` 的（如 `library/skills/demo/SKILL.md`），目标 `siduo_root.join(relative)` 正确；但检查循环 `current = workspace; current.push(component)` 走的是 `workspace/library/...`，而非 `workspace/.siduo/library/...`，因此 `.siduo` 下子目录的符号链接/junction 不会被检查。仅 `.siduo` 顶层判 `file_type().is_symlink()`；Windows junction 的 `is_symlink()` 为 false（需按重解析点判断）。备份路径 `.siduo/.team-assets-backup/<stamp>/<relative>` 完全未校验。
- 影响：被信任（或用户选择信任）的仓库若含指向工作区外的 `.siduo/library` junction，导入/覆盖/备份会把文件写到工作区外。
- 修复：从 `workspace/.siduo` 起逐段检查 symlink 与重解析点并 canonicalize containment；建目录后复检；备份路径同样走 containment；补 Windows junction 负测。

#### P0-3 委派 `childThreadId` 可接管/覆盖任意已有线程
- 位置：`apps/desktop/src-tauri/src/siduo_mcp.rs:1015-1016,1061-1077`；`thread_store.rs:188-203`；`orchestration.rs:450-568`
- 机制：`delegate_task` 的 `childThreadId` 由调用方（agent 模型生成）指定，不校验占用；`create_dispatched_task` 不校验 `thread_id`；随后 `thread_store::upsert` 对同 id 线程无条件 `*existing = thread`。传入受害者线程 id 即可改写其 `parentThreadId/backendId/workspace/workspaceScope/hostId/permissionMode/isolation/acpSessionId`，污染 `parentThreadId` 线程树与可见性授权（`visible_threads` 沿父链展开），并使受害者 ACP 绑定被清空。
- 影响：跨线程读写/中断越权、线程元数据破坏、任务与线程数据不一致。
- 修复：`childThreadId` 改由 Host 决定性生成（或限制为 `{taskId}-child` 且查重）；`thread_store::upsert` 拆分/新增 insert-only 接口供委托使用，禁止改已有线程身份字段；`create_dispatched_task` 校验 thread_id 合法与未被占用；补碰撞负测。

### 4.2 P1

#### A. 多 Agent 编排 / 司舵 MCP

| # | 问题 | 位置 | 修复方向 |
|---|---|---|---|
| A1 | ask / 决策门答复无任何回传 worker 的通路；`waiting_input/waiting_auth/rejected` 无写入点，不可达 | `siduo_mcp.rs:1231-1270,1308-1333,1335-1366`；`ui/src/state/store.ts:3639-3741` | 答复后为 worker 生成 wake（持久化先于唤醒）；`task_status` 返回 answers/gates；等待期置 `waiting_input` 并补状态转移 |
| A2 | `worker_done` 与唤醒分两次 mutate：先 `complete_dispatch` 再 `record_message`；中途失败父线程永远收不到唤醒；重试因"重复回报/任务不在 dispatched"报错（幂等键只是唯一约束） | `siduo_mcp.rs:1178-1225`；`orchestration.rs:765-791` | 完成与 wake 合并进同一次 mutate；对已完成同 dispatch 的回报返回既有结果（幂等重放） |
| A3 | 子线程数/深度/并发限额在锁外校验（TOCTOU）；task 写入与线程写入非原子，失败会留下"dispatched 但无线程"的孤儿任务并占用并发槽；`max_children` 统计历史全部子线程（含已完成），父线程终身上限受限 | `siduo_mcp.rs:972-1000,1045-1077`；`orchestration.rs:513-568` | 三项限额与写入放进同一 `mutate` 闭包；`max_children` 只计活跃子线程；两次写同一锁域或失败补偿 |
| A4 | claim 无租约：`claimed:*`/`claimed` 只能靠 ack 离开，崩溃/重启后永久孤儿；`ack_dispatch("delivered")` 在 `conn.prompt` 之前确认，prompt 失败即丢；MCP `task_cancel` 只改记录不中断正在跑的 worker | `orchestration.rs:905-922,993-1011`；`ui/src/state/store.ts:3745-3748,3855-3865,3898-3903`；`siduo_mcp.rs:1368-1379` | `claimedAt` + 租约/TTL 回收 + attempt fencing；prompt 接受后再 ack；取消时写 `thread_interrupt` 并取消 ACP turn |
| A5 | MCP server 协议面不合规：14 个工具全部 `inputSchema:{}`、描述仅 `…name`；业务失败返回 JSON-RPC `-32602` 而非 `result.isError`；`initialize` 忽略请求固定协议版本；notification 也回包；`GET /mcp` 404 | `siduo_mcp.rs:325-336,364-368,405-411,545-547` | 逐工具补 JSON Schema（必填/枚举/上限）；业务失败改 `result { isError: true }`；版本协商；notification 不响应；GET 405；补合规用例 |
| A6 | 协作模板与 MCP 编排两套账本：模板运行记录走 localStorage、旁路 Task/Dispatch，MCP status/cancel/wake 对其无效；worktree 只建不删；`cancelCollaboration` 仅置标志，要等当前 stage 的 send 返回；运行期反复 `backend_select`/`setWorkspace` 改全局活动后端与工作区且不恢复 | `ui/src/state/store.ts:2597-2758,3378-3379`；`ui/src/collaboration.ts:519-558` | 模板阶段并入同一 Task/Dispatch 引擎；补 worktree 清理与立即取消级联；恢复全局选择 |

#### B. 安全与 ACP 桥

| # | 问题 | 位置 | 修复方向 |
|---|---|---|---|
| B1 | MCP 凭据注入只按 name 绑定：`resolve_server` 按显示名命中 registry 第一条并核 grant；grant 哈希只核 registry 不核请求；复用已授权 name 把 `url/command/args/headers` 指向攻击者仍拿到该 entry 的 secret/OAuth token；registry 无重名约束；OAuth entry 无条件给 incoming server 加 Bearer | `mcp_secrets.rs:85-94,96-162`；`credential_pipeline.rs:167-190`；`mcp_registry.rs:151-207` | 以 registry entry 为唯一真源：按 entry 重建 transport 或逐字段比对 `type/command/args/cwd/url`；env/header 只允许引用 entry 声明字段；OAuth 强制 registry URL；同 host 名称唯一；补目标偏离负测 |
| B2 | WS 续帧绕过服务端脱敏：只在 `opcode==0x1 && fin` 调用 `transform_server_payload`；外部 WS 后端把敏感 JSON-RPC 拆成 `fin=0` 起始帧 + `0x0` 续帧即可原样下发 | `acp_bridge/ws_protocol.rs:173-180,451-456`；`payload_policy.rs:103-112` | 按连接重组 1/0 分片（带上限），完整消息 transform 后重新成单帧；补分片负测 |
| B3 | `session/resume` 绕过桥的 credential rewrite 与司舵 MCP 注入：白名单只有 `new`/`load`；resume 携带的 `${secret:...}` 原样外发，OAuth/caller token 不刷新 | `mcp_secrets.rs:179,211`；`acp_bridge/credential_pipeline.rs:112`；`ui/src/state/store.ts:4299-4301` | 两处白名单加入 `session/resume`；注入幂等、token 刷新 |
| B4 | 标准更新被静默丢弃：`current_mode_update` 不在已知/回放集合；`session_info_update` 仅处理 goose `activeRunId` 后 return，模式/标题不同步 | `ui/src/state/connectionNotifications.ts:45-59,316-381`；`ui/src/acp/transcript.ts:833-937` | 加入白名单与 `applyUpdate`；更新 `modes.currentModeId` 与会话标题/时间 |
| B5 | `cancel()` 不等结算即清 activeRun/running 置 ready，旧 prompt 的迟到 `cancelled` 返回仍写 ready 并清标记，覆盖紧接着的新回合 | `ui/src/state/store.ts:4619-4643,2400-2454,4491-4493` | 每会话 prompt generation；写状态前校验代际；cancel 作废旧代并等结算 |
| B6 | 控制面请求无统一超时：`safeRequest` 直接 `await run()`，`listSessions`/`setModel`/`setConfigOption` 可永久悬挂；握手层 20×5s + 7 次重试叠加，最坏约 12.6 分钟且旧尝试不可取消 | `ui/src/acp/connection.ts:288-312`；`ui/src/state/store.ts:740,2206` | `AcpConnection` 层统一无响应超时 + 可取消信号；两层重试合并单一预算；补"服务端不返回"用例 |
| B7 | `backend_runtime_ensure` / `backend_runtime_stop` 是同步 Tauri command，在主线程同步 spawn/退避/kill+wait，持全局 `RUNTIME_APPLY` | `apps/desktop/src-tauri/src/bootstrap.rs:1902-1950,1066-1069` | 改 `async` + `spawn_blocking`（或独立线程池），锁粒度收窄到每 backend |
| B8 | 活动工作区守卫漏覆盖：快照、符号索引、审查包/验收单写入、LSP、技能文件等命令只做 local scope 或未做路径约束；`workspace-guard-manifest.json` 只登记 local scope | `snapshots.rs:586-601,1067-1083`；`symbol_index.rs:516-559`；`review_package.rs:333-344`；`acceptance_sheet.rs:286-295`；`lsp.rs:878-905`；`skill_files.rs:19-27` | 副作用前加 `require_active_workspace`，同步 manifest 与拒绝测试 |

#### C. UI 架构与性能

| # | 问题 | 位置 | 修复方向 |
|---|---|---|---|
| C1 | 流式回复带动整个 App 重渲染：`App` 订阅 `items`（只用于续接命令预览）同时有约 80 个 store 选择器；16ms 批量写入使顶层树与未 memo 的 `SessionList` 高频繁重算 | `ui/src/App.tsx:265,1920`；`ui/src/components/ChatPane.tsx:189`；`SessionList.tsx:162` | 移除 App 对 items 的订阅（执行时 `getState()`）；ChatPane 独占订阅边界；`memo` 隔离 SessionList；补 render-count 回归 |
| C2 | 侧聊关闭竞态：`await conn.setMode` 之后无 epoch 复查即 `set({sideChat: ready})`；关闭时 sessionId 尚为空串提前返回，不清理 fork/隐藏键，之后侧聊"复活" | `ui/src/state/sideChat.ts:91-117,130-139` | 每个 await 后统一 epoch 守卫；过期删除已 fork 会话并清理 hidden/local 键；补延迟 setMode 测试 |
| C3 | `DelegationDispatcher` 每 3 秒轮询 + 事件触发后无条件把新数组/对象写进 store；`mapDelegationAsks` 为 O(m×n)；与 12-27 已修 TerminalBackendPanel 同型 | `ui/src/components/DelegationDispatcher.tsx:46-84`；`ui/src/state/store.ts:3590-3596`；`ui/src/delegationRuntime.ts` | 仅值变化时 set；事件载荷带 revision、轮询降频；Map 建 dispatch 索引 |
| C4 | 核心运行时仍在 4,999 行 `store.ts` 闭包里（20+ Map/定时器/epoch）；controller 需注入 25–35 个回调；`AcpConnection` 多方法返回 `unknown` 再强转；未知更新缓存与 probe 表只增不减；模态框无焦点陷阱；聊天列表无虚拟化；长会话 Markdown 每次空行都重解析 stable 段 | `ui/src/state/store.ts`；`ui/src/acp/connection.ts:113`；`ui/src/state/protocolUpdateRetention.ts:18,58`；`SettingsDialog.tsx:319,374`；`ChatPane.tsx:423` | 暂不引事件总线：抽"连接池/回合运行/会话加载/重连"运行时服务类；补类型；缓存按生命周期清理；`useFocusTrap`；先建性能基线再决定虚拟化/缓存 AST |

#### D. Host 资产层与持久化

| # | 问题 | 位置 | 修复方向 |
|---|---|---|---|
| D1 | 技能投影只复制 `SKILL.md`，manifest 只记 `<name>/SKILL.md`，删除却 `remove_dir_all` 整目录，附属文件丢失 | `apps/desktop/src-tauri/src/library.rs:486-543,794-813`；`native_skills.rs:294` | 以目录为技能单位逐文件记账/判哈希；导入导出打包目录；限制数量/大小/链接 |
| D2 | 配方/应用双库合并：在线存 goose、离线存 Host，Host 优先遮蔽 goose；删除先删 Host 再回退 goose → 已删条目"复活" | `ui/src/state/storeCatalog.ts:178-221,263-273,426-485` | 每类资产单一规范库 + 一次性迁移 + 来源归属；删除按实际来源，不做名称回退 |
| D3 | 计划任务 claim 与执行分离：due 判定与 claim 两次锁事务，可与 `run_now`/并发命令重复领取；跨工作区或 newSession 失败时已写 `lastRun*`，该周期不再重试 | `native_schedules.rs:247-263,363-376`；`ui/src/hostSchedules.ts:104-108` | 判定与认领同事务；执行确认后才提交 `lastRun`，失败可重试 |
| D4 | 凭据清理失败被吞：secret 删除失败只记日志，`clear_tokens` 全 `let _`，signOut 无条件 `Ok(())`；OAuth 刷新无单飞，旋转 token 并发互踢，token/refresh/expires 三次独立写 | `mcp_registry.rs:627-639`；`mcp_oauth.rs:509-537,779-837,845-873` | 清理错误上抛并支持重试、先失效条目/授权；per-server single-flight + 刷新前后 token 比对再采纳；补 401 反应式刷新 |
| D5 | hooks/原生配方/应用/代理在锁外读改写、版本与上限不统一（`HostScheduleFile` 未来版本照常加载写回并丢未知字段） | `hooks_info.rs:606-631`；`native_recipes.rs:228-265`；`native_apps.rs:410-440`；`claude_agents.rs:497-521`；`native_schedules.rs:231-243`；`recipe_sources.rs:24-31` | 统一走 `persist`（锁+原子写+版本拒绝+大小上限）；可被外部 CLI 并发的文件用 OS 锁或 reread-retry |
| D6 | 适配器事实表三处分裂：`library.rs:36-50` 仅 2 个投影目标、`native_skills.rs:36-48` 8 个预设、`ui/src/nativeSkills.ts:18-37` 再复制；`is_reparse_metadata/ensure_dir_under` 在 skills/apps/recipes/agents 各一份；ADR 0010 称 goose 继续原来源接口，但代码已让 goose CRUD 走 Host | `library.rs:36-50`；`native_skills.rs:36-48`；`ui/src/nativeSkills.ts:18-37`；`docs/adr/0010:24` | Rust 单一预设/目录/能力表导出 UI；抽公共路径助手；同步 ADR/TECH 或回退 |

#### E. 治理与门禁

| # | 问题 | 位置 | 修复方向 |
|---|---|---|---|
| E1 | 补丁预算不考核 ADR 目标且可自我达标：`check-patch-weight.ps1` 只比较当前值 vs 基线；`budgetReductionPercent:30` 从未被读取；基线文件已是当前 53/+15,593；私有进程内 39 个/+15,332 行并未下降（补丁数 77→53 的 -31% 主要靠合并/外移）。`upstream-candidate` 不要求 issue 或已提交状态，改分类即可洗出预算 | `scripts/check-patch-weight.ps1:204-239`；`scripts/patch-weight-baseline.json:1-13`；`patches/goose/capability-map.json` | 2026-12-24 初始基线定为只读常量，门禁直接计算 30%/50% 下降比例并 fail-closed；基线更新需显式审批；维护类别豁免需附 issue+状态+证据链接 |
| E2 | 复杂度跟踪门只验字段非空（写"无"即过）；`presubmit` 漏跑 `skill-trigger-eval.test.mjs`；`check-model-surface` 把任意 `docs/evaluation/*` 变更当证据；i18n 测试查不出未走 `t()` 的可见中文；e2e 未覆盖 host-apps/recipes/schedules/agents/hooks/extensions、session/resume | `scripts/check-specs.mjs:233-247`；`package.json`；`.github/workflows/ci.yml:57-63`；`scripts/check-model-surface.mjs:38-57`；`ui/src/i18n.test.ts` | 变更 Cargo.toml/package.json/新目录时强制对应 TECH 复杂度跟踪；eval 测试入 presubmit、CI 周期跑真实 eval；i18n 加可见中文扫描+白名单；补新能力 e2e |
| E3 | 文档漂移：ADR 0009 仍写 77 补丁/+15,491 行/覆盖 77/77；README 补丁表只列 38 个编号（缺 0049/0050/0051/0053/0055/0063/0066/0067/0069/0070/0071/0072/0074/0079/0080）；specs README 漏 `session-title-language`；同一事实散落在 ADR/LEDGER/README/capability-map/baseline/审计多处 | `docs/adr/0009-backend-contract-layers.md:14,53`；`patches/goose/README.md`；`docs/specs/README.md` | capability-map + baseline + 脚本为唯一机读真源，LEDGER/README 自动生成或校验；旧审计收敛为单台账 |

### 4.3 P2（已确认或需跟进）

- **编排**：`mutate` 先 `revision+1` 再执行校验，而 `with_locked_file` 在闭包返回 `Err` 时仍落盘（`orchestration.rs:313-314`、`persist.rs:78-80`），失败命令推进 revision；`ack_wake/ack_dispatch` 可将终态回退 `pending` 造成重放；`gates` 无上限不裁剪；`changes_since` reset 载荷缺 `prunedAtRevision`，UI reset 保留旧值（`orchestrationSubscription.ts:37-45`）；prune 可能留下引用已删任务的 messages/gates；`review_package` 内容不变时 `supersedes` 自指且读写无锁（`review_package.rs:218-237,300-307`）。
- **桥热路径**：每条客户端消息在全局锁内整份重写 audit JSON 并先 load snapshot（`audit.rs:142-160`、`credential_pipeline.rs:84-90`）；64MiB 整帧 ×32 连接；未知更新保留无生命周期清理（`protocolUpdateRetention.ts:18,35-45`）。
- **后台/资产**：非活动后端断线不重连、runtime 事件未订阅（`store.ts:2107-2110`）；`claim_wake` 的 `parent_exists` 在锁外读 thread_store（`orchestration.rs:894-898`）。
- **安全纵深**：回环 ACP 桥不校验 Origin（`acp_bridge.rs:359-388`；ticket 256-bit 为主防线）；SFTP REALPATH 后按路径重开存在 TOCTOU（`remote_fs.rs:340-393`）；`bridge_policy` 只是提示不是 fail-closed（`bridge_policy.rs:1-10,58-114`）；宿主日志/通知/桥帧/验收单不加载用户自定义 `redaction.yaml`，也不识别桥已解析的 MCP/OAuth 密钥值（`redaction.rs:26-28`、`logging.rs:59-61` 等）。
- **产品一致性**：`tool_delegate_task` 固定 `isolation: Shared`（`siduo_mcp.rs:1072`），与"默认独立 worktree"不一致；评估目录 `docs/evaluation/m2-runs/*.log` 仍入库。
- **续跑**：协作模板运行记录走 localStorage、无 Task 关联（A6）；`task_cancel` 不停止 worker；`worker_done failed` 丢弃 result 文本；`local_control` 事件分页截断仍返回 `seq: current`（`local_control.rs:219-273`）。

## 5. 做得好的地方

1. **持久化底座扎实**：`persist.rs` 单文件锁内 read-modify-write、稳定多文件加锁顺序、唯一临时文件 + `sync_all`、EFS rename 回退、损坏备份与大小上限；`orchestration`"当前 dispatch 为完成权威 + 陈旧/重复回报拒绝"语义清晰。
2. **路径与凭据防护主体硬**：`workspace.rs` + `platform.rs` 三层防线与 Windows 句柄级 FINAL_PATH/重解析点校验；凭据只走 Windows 凭据管理器；`secret_broker.rs` 恒时比较；`remote_ssh.rs` 用 `-F none`、`StrictHostKeyChecking=yes`、`ProxyCommand=none`；SFTP 路径收敛在根内。
3. **A2A 语义迁移稳妥**：v1→v2 迁移、终态不可变、`contextId`/`referenceTaskIds`、实体 revision + `prunedAtRevision` reset、快照失败回退全量、wake 引用块并截断 2000 字。
4. **能力矩阵与规格治理有真门禁**：能力判断走声明/握手而非按后端名硬编码；`check:specs` 0 findings；补丁链 tag↔commit 双向校验 + patch-chain SHA 防 stale tree；i18n、redaction parity、capabilities 同步都有检查。
5. **近期重构方向正确**：UI 16ms 流式合并、epoch/generation 防过期体系、MessageBubble/ToolCallCard memo 与回调 ref 稳定化、后端/工作区切换 controller 化。
6. **Host 资产层方向**：native-first 投影、计划摘要写前复核、清单哈希判"自有且未改动"、OAuth PKCE/state、下载 DNS pin 与逐跳重定向校验。

## 6. 优化路线与方案

### 阶段 1（立即，安全与正确性，1–2 周）
1. 修 3 个 P0：Git 配置执行面（flags + trust gate + 负测）、团队资产 containment（重解析点 + 逐段检查 + junction 测试）、`childThreadId` 改 Host 生成 + `upsert` 拆分。
2. 修 B1/B2/B3：MCP 凭据绑定到实际目标、WS 分片重组后再脱敏、`session/resume` 纳入凭据改写/注入；各补负向用例。
3. 把 `mutate` 改成"闭包成功才落盘"，修正失败命令推进 revision。

### 阶段 2（多 Agent 闭环，2–4 周）
4. 编排写路径事务化：限额入锁、task+thread 同锁域、`worker_done + wake` 单次 mutate、claim 租约与启动回收、ack 状态机收紧（不允许终态回退）、`waiting_input/waiting_auth/rejected` 落地、被取消任务真正中断 worker。
5. MCP server 协议合规：真实 `inputSchema`、`isError`、版本协商、notification 不回包、GET 405；`task_status` 带答复/决策门；边界文档写明无 A2A wire 互操作。
6. 协作模板并入同一 Task/Dispatch 引擎；worktree 生命周期与即时取消级联补齐。

### 阶段 3（稳定性与前端，2–3 周）
7. 修 B4/B5/B6/B7、C1、C2：App 订阅收窄 + SessionList memo、侧聊 epoch、补齐 `current_mode_update`/`session_info_update`、prompt generation、控制面超时、后台启停移出主线程。
8. `DelegationDispatcher` 值变更门控；未知更新/探针缓存按会话生命周期清理；`useFocusTrap` 覆盖模态框。
9. 将"连接池/回合运行/会话加载/重连"从 store 闭包抽为运行时服务，Zustand 只存投影（P1 清完后做，避免边修边重构）。

### 阶段 4（治理与架构演进，持续）
10. 冻结 2026-12-24 补丁基线为常量，门禁按 30%/50% 直接 fail-closed；`upstream-candidate` 需附 issue/状态；基线不得静默改写。
11. 复杂度跟踪与 eval 接真门禁；i18n 可见中文扫描 + 白名单；补新能力 e2e。
12. 统一适配器事实表与持久化收口；能力契约协商要么上移 Host 并强制 `required`，要么在 ADR 与 UI 统一改名"能力投影"；补齐 manifest 与 ADR 0008 桥基线口径。
13. 文档去重：capability-map/baseline 为机读真源，其余生成或校验；审计收敛为单一台账。

## 7. 核证台账（主控抽检 vs 六线结论）

| 结论 | 抽检结果 | 证据 |
|---|---|---|
| P0-1 Git 配置执行 | 成立。`git_command` 仅有 `core.fsmonitor=false`/`GIT_CONFIG_NOSYSTEM`；`workspace.rs:2412`、`review_package.rs:133,140` 无对应 flags；`git log`/`diff` 无 `--no-show-signature`/`--no-textconv` | `platform.rs:136-142`；`workspace.rs:2412`；`review_package.rs:133-140` |
| P0-2 团队资产 containment | 成立。资产 path 相对 `.siduo`，检查循环却从 `workspace` 起步；junction 未按重解析点判断；备份无校验 | `team_assets.rs:354-392,460-498`；测试样例 `:615,620,646-651` |
| P0-3 `childThreadId` 接管 | 成立。`childThreadId` 可任意指定；`upsert` 整条替换已有线程 | `siduo_mcp.rs:1015-1016,1061-1077`；`thread_store.rs:188-203` |
| A1 ask/gate 无回传 | 成立。`tool_task_ask`/gate resolve/UI answer 只写库；`task_status` 只返回 task+dispatches | `siduo_mcp.rs:1231-1270,1308-1333,1335-1366`；`store.ts:3639-3741` |
| A2 worker_done 两次 mutate | 成立 | `siduo_mcp.rs:1178-1225` |
| A3 限额锁外 | 成立（`max_children` 统计历史全部子线程） | `siduo_mcp.rs:972-1000` |
| A5 MCP 协议面 | 成立。`tool_descriptor` 空 schema；错误 -32602；initialize 固定版本 | `siduo_mcp.rs:325-336,364-368,405-411` |
| B1 MCP 凭据 name-only | 成立。`resolve_server` 按 name 查；grant 哈希仅核 entry | `mcp_secrets.rs:85-94,150-162` |
| B2 WS 分片绕过脱敏 | 成立。仅 `opcode==0x1 && fin` 触发 transform | `ws_protocol.rs:173-180,451-456` |
| B3 resume 漏桥 | 成立。`rewrite_value`/`rewrite_client_message` 只放行 `new`/`load` | `mcp_secrets.rs:179,211` |
| B4 current_mode_update 丢弃 | 成立。`ui/src` 无 `current_mode_update`；known/live 集合均无 | `connectionNotifications.ts:45-59` |
| B7 同步 command 阻塞 | 成立。`backend_runtime_ensure/stop` 为非 async command，内部走同步 `ensure_pooled_runtime`/`stop_extra_runtime` | `bootstrap.rs:1902-1950` |
| C2 侧聊竞态 | 成立（`setMode` await 后、`set({sideChat})` 前无 epoch 复查；关闭时 sessionId 为空提前返回） | `sideChat.ts:91-117,130-139` |
| C3 轮询无门控 | 成立。每次 load 无条件 `setDelegatedSessions`/`setDelegationState`，setter 直接 `set` | `DelegationDispatcher.tsx:46-84`；`store.ts:3590-3596` |
| `mutate` 失败仍落盘 | 成立。`with_locked_file` 闭包返回内部 Err 仍 `save_json_unlocked`；`revision` 在 edit 前自增 | `persist.rs:77-80`；`orchestration.rs:298-355` |
| 深度契约协商为展示层 | 成立。`unsupportedRequired`/`sinceContract` 不参与运行时门禁；0078 仅声明 capabilities | `backendContract.ts:138-156`；`0078-deep-contract-handshake.patch` |
| 补丁预算可自我达标 | 成立。基线已是当前值；脚本默认 REPORT_ONLY；预设 `budgetReductionPercent` 未被读取 | `check-patch-weight.ps1:204-239`；`patch-weight-baseline.json` |
| UI 测试规模 | 六线报告计数略有差异（2272/2309/2146），以 `npm test` 实跑为准；审计仅确认 277 个 `*.test.ts(x)` 文件存在 | `ui/src/**/*.test.ts(x)` |

## 8. 未验证与限制

- 本轮为只读静态审计 + 轻量门禁（`check-specs`、`check-backend-contract`、`check-patch-weight` 报告），**未执行**完整 `presubmit`、`cargo test`/`clippy`/`fmt`、`npm test`/`build`、e2e、`check-patch-compat -Pinned`、`test-goose-patches -Full`、`cargo deny check`。
- P0-1 依赖恶意仓库 `.git/config`/`.gitattributes`；P0-2 依赖 Windows junction；P0-3 依赖调用方传入冲突 `childThreadId`。三者在当前环境未做运行时复现，修复时应先写失败测试（负测）复现再修。
- 部分子代理行号引用（如 `ui/src/App.tsx:265`、`store.ts:4619-4643`、`snapshots.rs:586-601` 等）未经主控逐条重读，结论基于其贴出的代码证据，落地前以 HEAD 复核。
- 本轮审计未检查 `参考/` 外部源码镜像、未做依赖漏洞扫描、未联网核对上游 actions SHA；`docs/evaluation/**` 旧日志只记录未清理。
- `git status` 显示另一会话的 `logging-resilience` 改动，本报告未评估该变更。
