# 多后端、共享资产与跨后端协作 — Tech

- 关联 `PRODUCT.md`：`docs/specs/multi-backend/PRODUCT.md`
- 关联设计叙述：`docs/superpowers/plans/2026-12-19-multi-backend-shared-assets-design.md`、`docs/superpowers/plans/2026-12-19-multi-backend-wizard-detail.md`
- 关联规格：`docs/specs/external-backend/`、`docs/specs/remote-workspace/`、`docs/specs/skill-layers/`

## 现状代码

- **单一运行时与单一桥**：`apps/desktop/src-tauri/src/bootstrap.rs:15` 的 `Bootstrap` 只返回一份 `acp_url`/`token`；`bootstrap.rs:356` 以 `state.set_proxy(Some(bridge))` 挂唯一 `AcpBridge`；`apps/desktop/src-tauri/src/acp_bridge.rs:52` 的 `Upstream` 已有 `Sidecar`/`ChildStdio`/`RemoteWs` 三种形态，`acp_bridge.rs:84` 的 `AcpBridge` 生命周期仍是全局唯一。`bootstrap.rs:95` 的 `RESTART_GATE` 让运行时命令全局一次只跑一个。
- **全局活动后端与全局 generation**：`ui/src/state/store.ts:1094` 的 `backendScope()` 取 `bootstrap.backendId`；`ui/src/state/store.ts:1103` 的 `resolveMcpServers` 依赖它；`ui/src/workspace.ts:28` 的 `scopedKey` 按后端分 localStorage 命名空间；`backend_select` 切换时清空连接、会话缓存、侧聊与待审批。
- **能力门禁**：`ui/src/backendCapabilities.ts` 以 `${backend_generation}:${id}` 记录探针（`probeKey` 约在 137 行），goose 专属能力按 `agentInfo.name === "goose"` 判定（见 `docs/compatibility/acp-backends.md` §3.1）。
- **MCP 存储与隔离**：`ui/src/mcp.ts:18` 的本地 MCP 配置存在版本化 localStorage `siduo.mcpServers`；`ui/src/mcp.ts:102` 的 `toAcpMcpServersForBackend` 只对 `bundled` 返回本地条目，其他后端返回空数组。`external-backend` FR-017 已要求“按后端显式确认”，缺数据模型、确认 UI、秘密注入与迁移。
- **技能与外部生态读取**：技能由 goose sidecar 发现（`docs/specs/skill-layers/PRODUCT.md`：项目 `.agents/skills`、插件、全局、内置四层）；`ui/src/skillLayers.ts:3` 只做来源分层。`apps/desktop/src-tauri/src/claude_agents.rs:170` 已读 `.claude/agents`，`apps/desktop/src-tauri/src/hooks_info.rs:45` 已读 `.claude/settings.json` 与插件 hooks。
- **2026-12-28 修订（backend-skills）**：`claude-code` 预设的技能设置页改由 Host 的 `native_skills.rs` 直接管理 `.claude/skills` 与 `~/.claude/skills`（列表/增删改/导入导出，受信任门禁与路径 containment），不再依赖 goose 的 `_goose/unstable/sources/*`；goose 预设仍走 goose 来源接口。完整行为见 `docs/specs/backend-skills/`。
- **2026-12-28 修订（host-apps）**：应用设置页在桌面版由 `native_apps.rs` 提供用户级应用库 `~/.siduo/library/apps`（JSON 元数据 + HTML），与 goose RPC 应用合并展示；非 goose 后端可使用 Host 应用库的导入/预览/导出/删除。完整行为见 `docs/specs/host-apps/`。
- **2026-12-28 修订（host-recipes）**：配方设置页在桌面版由 `native_recipes.rs` 提供用户级配方库 `~/.siduo/library/recipes`（YAML），与 goose RPC 配方合并展示；非 goose 后端可管理 Host 配方（新建/编辑/导入 YAML/删除），goose 仍是唯一执行者，「开始对话」仅在有 `recipes` 能力时出现。完整行为见 `docs/specs/host-recipes/`。
- **预设与探测**：`ui/src/backendPresets.ts` 与 `apps/desktop/src-tauri/src/backend_presets.rs` 维护 8 个镜像预设（Goose、Claude Code、Codex、Gemini CLI、Kimi Code CLI、Qwen Code、Qoder CLI、CodeBuddy Code）；`backend_probe_presets` 用 `%SystemRoot%\System32\where.exe` 查依赖（每 token 5 秒超时，OEM 代码页解码），`backend_resolve_preset` 把预设解析为可直接启动的命令。
- **桥与进程**：`acp_bridge.rs:520` 的 `relay_child_stdio` 承载 stdio 子进程转发；`backend.rs` 的 `StdioSupervisor` 管 Job Object、stderr 与清理；SSH 复用 `remote-workspace`。
- **依赖现状**：`apps/desktop/src-tauri/Cargo.toml` 目前没有 TOML 解析 crate，也没有浏览器打开插件；已有 `windows-sys`（用于 Windows API）与 `local_http.rs`（本机回环 HTTP）。
- **外部参照**：magpie、T3 Code、Orca（均为 MIT）的来源链接与核实日期见设计文档 §3.2 与本地参考报告；只借鉴设计不复制代码。

## 方案要点

### 2027-01-01 MCP 专项审计 P1 对齐（FR-013、FR-011）

对应 `docs/audit/2026-12-30-mcp-server-audit.md` 的 P1-1/P1-2/P1-3；行为口径见 `PRODUCT.md` AC-051/AC-052/AC-053。

- **P1-1 线程作用域（AC-051）**：`apps/desktop/src-tauri/src/acp_bridge/credential_pipeline.rs::inject_siduo_server` 对 `session/load`/`session/resume` 不再采信客户端 `_meta.siduo.threadId`，改为按 `params.sessionId` 在 `thread_store::load` 的 `threads.json` 中按 `acpSessionId` + `backendId` + `hostId` 反查线程（`session/new` 仍用 `_meta` 的预分配线程，因为线程记录尚未落盘）；`apps/desktop/src-tauri/src/siduo_mcp.rs::injection_entry` 仅在拿到合法线程作用域（`valid_thread_scope`）时才签发 `CallerScope::Bound` 令牌，否则返回 `None`——不注入、不发放；`CallerTokens::validate_request` 直接拒绝 `CallerScope::Unscoped`；`authorize_coordinator` 与 `tool_task_status` 的「`thread_id` 为空」分支收紧为 `is_master_scope`（`backend_id == "master"`，仅进程内测试/主票据路径可达），HTTP 入口 `siduo_mcp/http.rs` 一律以校验后的作用域分发。UI 侧 `ui/src/acp/connection.ts` 的 `loadSession`/`resumeSession` 增加第 4 参数 `siduoThreadId` 并写入 `_meta.siduo.threadId`，`ui/src/state/store.ts`（`loadSessionItems`、`openSession`）与 `ui/src/state/runtime/reconnect.ts`（`ReconnectHost.threadIdFor`）传入 `threadIdFor(sessionId, backendId)`。
- **P1-2 内置条目供给与保留 ID（AC-052）**：`siduo_mcp.rs::builtin_siduo_entry`/`is_builtin_siduo_entry` 定义唯一内置目标（`local`/`siduo`、`http`、`http://127.0.0.1/mcp`、`source = builtin`）；`mcp_registry.rs::ensure_builtin_siduo_entry` 在 `mcp_registry_list`、`mcp_registry_overview`、`mcp_grants_list`、`mcp_grant_set`、`mcp_registry_diagnose`、`repair_registry_health` 入口幂等补建；`validate_entry` 把 `server_id == "siduo"` 与 `source == "builtin"` 设为保留（仅规范内置条目可通过），`upsert_entry_mode` 拒绝改写内置条目目标；`ui/src/components/settings/McpRegistrySettings.tsx` 对 `source === "builtin"` 的条目显示「内置服务：由司舵注入（回环地址 + 短期令牌）」与指南版本/工具（`siduo_mcp_status`），隐藏编辑/删除/检查状态按钮，只保留授权开关（授权后 `siduo_stub_sync` 投影 stub 技能）。
- **P1-3 OAuth 令牌与目标绑定（AC-053）**：`mcp_registry.rs::target_fingerprint` 对 `(hostId, serverId, transport, url)` 做 SHA-256；`mcp_oauth.rs` 把 `target_hash` 作为凭据种类在换码成功后最后写入（失败回滚 token/refresh/expires_at 与哈希），`token_for_bridge_for_target`/`refresh_for_target` 只在传入哈希与存储一致时返回令牌，桥层 `credential_pipeline.rs` 与 `mcp_oauth_proxy.rs` 取令牌/刷新均带哈希；`upsert_entry_mode` 检测到 `url`/`transport`/`oauth` 变化时撤销 grant、作废代理目标（`mcp_oauth_proxy::invalidate`）并按 FR-034 清理该目标的 OAuth 令牌（失败落 `mcp_pending_cleanups.json` 待清理记录）；`delete_registry_entry_with_cleanup` 与撤销最后一个 grant 的 `clear_grant_and_maybe_tokens` 同样作废代理目标；`mcp_oauth_proxy::url_for` 按 `(host, server, target_hash)` 只保留一个目标，哈希变化或 `invalidate` 后旧代理 URL 立即失效（请求 404 且不命中当前令牌）。
- **测试**：`siduo_mcp::tests::siduo_injection_requires_thread_scope_and_unscoped_caller_is_denied`、`mcp_registry::tests::builtin_siduo_entry_is_provisioned_once_and_reserved`、`mcp_oauth::tests::bridge_token_for_target_requires_matching_oauth_target_hash`、`mcp_oauth::tests::store_tokens_with_target_binds_target_and_rolls_back_on_failure`、`mcp_registry::tests::editing_oauth_target_clears_tokens_and_persists_failed_cleanup`、`mcp_oauth_proxy::tests::target_changes_replace_the_proxy_url_and_invalidate_drops_it`、`acp_bridge::credential_pipeline::tests::oauth_token_only_resolves_for_the_fingerprinted_target`；UI `ui/src/acp/connection.test.ts`（`load`/`resume` 的 `_meta`）与 `ui/src/state/runtime/reconnect.test.ts`（恢复时传线程 ID）、`ui/src/components/settings/McpRegistrySettings.test.tsx`（内置条目只读行）。

### 2026-12-28 批次 6（FR-034 OAuth 单飞与清理可重试）

- `apps/desktop/src-tauri/src/mcp_oauth.rs`：per-`(hostId, serverId)` single-flight 刷新（异步与阻塞路径共享同一在途结果；记录刷新前的 refresh token，后写者不覆盖已更新的令牌；`store_tokens` 按 refresh → token → expires_at 顺序并处理失败回滚/清理半更新；提供 401 触发一次刷新重试的入口）；`clear_tokens` 返回失败项列表（`Result<(), String>` 或失败明细）。
- `apps/desktop/src-tauri/src/mcp_registry.rs::mcp_registry_delete`：先失效条目/授权再清理秘密与令牌，汇总清理失败返回可读错误（重试幂等）。
- 2026-12-29 批次 16（FR-034 清理跨重启）：待清理记录持久化到宿主数据目录（`mcp_pending_cleanups.json`，按 `(hostId, serverId)` 记录字段与 OAuth 标记，锁内加载/保存且失败不静默）；删除条目路径与撤销最后一个授权后 OAuth 令牌清理失败路径均写入待清理记录（grant 路径记录空字段 + OAuth 标记）；清理意图在动凭据前先落盘，成功后移除记录、全部清空时删除文件；损坏的 pending 文件按 persist 约定备份并记日志，不阻塞注册表删除。新增 Tauri 命令 `mcp_pending_cleanup_retry` 逐项幂等重试并汇总成功/失败（返回 `{ cleaned: [{hostId, serverId}], failed: [{hostId, serverId, error}] }`，不含秘密值；成功移除记录、失败保留并返回可读错误；pending 文件读写失败时命令返回可读错误）。测试：清理失败重试、重启后显式重试成功/仍失败、部分失败保留其他记录、损坏文件备份、单飞并发刷新、令牌写入顺序。（401 反应式刷新仍为文档边界，见 FR-034。）
- 2026-12-29 批次 17（FR-023/FR-027/FR-036 编排与桥 P2 收口）：`orchestration.rs` 的 `prune_file` 增加 `MAX_GATES = 100` 上限裁剪（超限时先移除最旧已解决决策门，仍超限再移除最旧未解决门；裁剪推进 `pruned_at_revision`）；`OrchestrationChanges` 的 reset 与增量载荷都带 `prunedAtRevision`，UI `orchestrationSubscription.ts` 在 reset 时采用该值、增量时取最大值（不再保留旧游标导致反复 reset）；`complete_dispatch_with_wake` 在 `failed` 时同样保存 `task.result`（失败结果文本不丢，重放返回首次结果）；`local_control.rs::EventLog::poll` 返回的 `seq` 改为最后一条实际返回事件的序号（被 `limit` 截断时客户端继续轮询不跳事件，无事件时仍为当前序号）；`acp_bridge.rs` 握手新增 `Origin` 校验（仅允许 Tauri WebView 源与 localhost/127.0.0.1/[::1]、可带端口，其他来源 403，无 Origin 仍走票据授权）。测试：orchestration 23 passed（新增 failed worker_done 结果保留、gates 裁剪与 reset prunedAtRevision）、local_control 22 passed（新增分页游标）、acp_bridge 70 passed/3 ignored（新增 Origin 策略与 403 握手）、UI orchestrationSubscription 5 passed。`docs/evaluation/m2-runs/*.log` 6 个日志已从索引清出（本地保留，已被 `.gitignore` 忽略）。
- 2026-12-29 批次 19（FR-017 审计统计持久化锁范围）：`audit.rs` 的 `record_method_inner` 在统计锁内只更新计数并释放；新增 `persist_lock` + `persist_stats`，在独立持久化锁下取最新快照并用 `with_file_locks` + `save_json_unlocked` 原子写入，不再在统计锁内序列化/写盘，且写者串行保证旧快照不覆盖新计数；新增 `concurrent_persisted_records_keep_the_full_total`（8 线程×25 次，重新加载总数 200）。
- 2026-12-29 批次 20（FR-030/FR-032/FR-037 运行时事件与线程锁）：`thread_store.rs` 新增 `with_locked_threads`（持 `threads.json` 文件锁读已提交版本并校验版本）；`orchestration.rs::claim_wake` 的 `parent_exists` 改用该锁内快照，不再未加锁读取线程索引；UI `useAppEffects.ts` 的 `useBackendStatusEvents` 同时订阅 `backend://runtime`，`store.ts` 新增 `applyRuntimeEvent`（活动后端忽略；池化非活动后端的 `exited` 事件调用 `handleClosedConnection` + markDiscarded + close 清理连接/缓存/会话状态，无连接时也清缓存与会话，并清 `connectingByBackend`），下次 `ensureFor`/委派唤醒按需重新 `backend_runtime_ensure`；新增 `multiRuntime.test.ts` 用例（池化 beta 断开后重新连接且活动 alpha 不受影响）。
- 2026-12-29 批次 25（FR-034 401 反应式刷新：宿主回环 OAuth MCP 代理）：新增 `apps/desktop/src-tauri/src/mcp_oauth_proxy.rs`（全局单例回环监听 127.0.0.1 随机端口、最多 256 目标/64 连接、路径 id 为 192-bit random_state；按 `(host,server,url)` 复用代理 URL；每请求 `token_for_bridge` 注入 Authorization、上游 401 时 `refresh_blocking` 单飞刷新并重试同一请求一次；stream 透传并 `Connection: close` 成帧；请求体支持 Content-Length 与 chunked，上限 16 MiB）。`mcp_secrets.rs::resolve_server` 对本地 oauth 条目改写 `url` 为代理 URL 并移除 Authorization header（令牌不再进入后端配置），远端 host 保持原 header 注入路径。测试：`mcp_oauth_proxy` 新增 401→刷新→重试 200、不刷新透传 401 不二次重试、无令牌 401、代理 URL；`mcp_secrets` 既有 oauth 测试改为断言回环代理 URL 与配置中无 bearer。
- 2026-12-29 批次 26（FR-023 编排裁剪悬空引用）：`orchestration.rs::prune_file` 在裁剪 messages/gates/tasks/dispatches 时记录本次实际删除的 `task_id`/`dispatch_id`，随后 `retain` 掉引用这些被删实体（本次裁剪）的消息与决策门；对从未存在的 id 的既有语义不变。悬空清除同样置 `removed_any` 并推进 `pruned_at_revision`，旧游标走 reset。测试 `prune_drops_messages_and_gates_with_dangling_references`。
- 2026-12-29 批次 27（FR-014 委派子线程 worktree 隔离）：`siduo_mcp.rs::tool_delegate_task` 新增 `isolation` 参数（`worktree` 默认 / `shared`）；本地父线程且父工作区为 git 仓库时先经 `workspace_trust::is_trusted(context.root/goose-home)` 校验信任，再用 `workspace::create_worktree_in` 创建独立 worktree 并写入子线程 `workspace`/`isolation: Worktree`；非 git 工作区默认回退 shared，显式 worktree 报错；未信任仓库 fail-closed；线程或任务落盘失败时经 `remove_worktree_in` 清理工作树与分支。`workspace_git_worktree_create` 复用 `create_worktree_in`。测试 `delegate_task_defaults_to_independent_worktrees_in_trusted_git_workspace`、`delegate_task_isolation_requires_git_and_honors_shared_opt_out`。
- 2026-12-29 批次 38（FR-016 并行扇出非 git 工作区回退与视图归属）：`ui/src/state/store.ts::submitFanout` 在未显式选择共享工作区且处于 Tauri 时，先调用既有只读命令 `workspace_git_worktrees` 探测活动工作区是否可使用 worktree；任何探测失败（非 git 仓库、git 不可用、远程工作区等）都改为以 `planFanout({ sharedWorkspace: true })` 生成共享工作区线程，不再调用 `workspace_git_worktree_create`，并在结束时提示回退原因与并发修改风险。池化多后端分支在发送 prompt 前仅当当前后端在所选后端内时，把当前视图切到当前后端对应的并行 lane（清空旧会话 items/usage/notice 并写入 `currentId`/`currentThreadId`），使该 lane 的流式回复进入当前视图（此前代码把 `currentId` 设为最后一条 lane 的 session 却保持旧后端为活动后端，导致视图与 session 归属错配、回复不可见）；并行扇出保持不调用 `backend_select`（满足 FR-019），当前后端未被选中时保持原视图，由提示文案引导「切换输入框的『后端』下拉可查看其他后端的线程」。测试 `multiRuntime.test.ts` 用例 `fans out sessions and prompts over distinct backend connections without switching`、`fans out in the shared workspace when the project is not a git repository` 增加当前会话断言；`ui/e2e/multi-backend.spec.ts` 并行用例验证不调用 `backend_select`。

### 2026-12-29 批次 40（FR-038 跨后端会话号路由）

- `ui/src/state/store.ts::openSession` 在加载前做归属校验：当会话号不在活动后端的 `sessions` 列表里、而 `threads.json` 中已有另一后端（`thread.backendId !== backendScope()`）绑定该 `acpSessionId` 时，经 `backend_select(该后端)` + `resetBackend()` 切到拥有者后端后再 `openSession(id)`；不向活动连接发起 `session/load`，也不在活动后端新建线程绑定。校验失败（读不到 `threads.json`）按原逻辑处理；会话号同时存在于活动后端 `sessions` 时不误判（允许不同后端合法同名）。
- 保留 `ensureThreadBinding` 的现有职责；其唯一调用方都在 `openSession` 内，已被上述入口守卫覆盖。
- 依据：2026-12-29 20:39 本机 `threads.json` 出现 `backendId=claude-code` 却带 goose 会话号（`20261227_2`/`20261229_15`）的错绑定记录；Claude Code 的 `session/load` 会把它传给 `claude -p --resume`，因不是 UUID/标题而报错（`--resume requires a valid session ID or session title when used with --print`）。

### 2026-12-29 批次 36（FR-035 Antigravity 原生技能目录）

- `adapter_facts.rs::ADAPTER_FACTS` 新增 `antigravity` 行：display_name `Antigravity CLI`、project_dir `.agents/skills`、global_dir `.gemini/config/skills`、projection 为空（Library 投影目标暂不启用）；`native_skills.rs::host_skill_targets("antigravity")` 随之派生，原生技能页可读写其项目/全局技能目录。依据：Antigravity 官方 Agent skills 文档（工作区 `.agents/skills/`，个人 `~/.gemini/config/skills/`）与本机 1.6.4 二进制含 `.gemini/config/skills` 字符串。`library.rs` 的已验证投影目标仍只有 goose（shared）与 claude-code。

### 2026-12-28 批次 6（FR-035 适配器事实表单真源）

- 新增 Rust 单一适配器/预设事实表（`adapter_facts.rs` 或 `native_skills.rs` 顶层导出），包含预设展示名、项目/全局技能目录与 Library 投影目标；`native_skills.rs::host_skill_targets`、`library.rs::VERIFIED_TARGETS` 由该表派生/校验一致。
- 新增/扩展 Tauri 命令导出 `host_skill_targets`（或等价 targets 列表）给 UI；`ui/src/nativeSkills.ts` 的 `nativeSkillBackendName`/目录表改为消费导出数据，缺失回退 raw preset。
- 抽出共享路径助手（重解析点判定、普通文件、根/目录 containment 解析）到 `fsutil` 或新模块并在 `native_skills`/`native_apps`/`native_recipes`/`claude_agents` 复用；同步 ADR 0010、`docs/compatibility/acp-backends.md` 事实表与相关 TECH。

### 2026-12-28 批次 5（FR-033 技能目录投影）

- `apps/desktop/src-tauri/src/library.rs`：技能目录枚举（`SKILL.md` + 普通附属文件/子目录，限制单文件/总大小/文件数/深度，跳过 symlink/junction/重解析点）；`plan_update_with_options`/`apply_plan_with_options`/`remove_skill` 按 manifest 逐文件哈希规划、写入、撤销与空目录清理；junction 不可用时回退复制完整目录。测试覆盖附属文件全量投影、撤销保留修改文件、链接与上限拒绝。

### 2026-12-28 批次 4（FR-031、FR-032）

- `ui/src/components/DelegationDispatcher.tsx`：轮询间隔降为 10s，保留 `orchestration://changed` 事件刷新；每次读取后用值比较（`delegatedSessions` 键值、`delegationAsks`/`delegationGates` 结构相等）决定是否调用 setter；`mapDelegationAsks` 改用 `Map<dispatchId, dispatch>` 索引（`ui/src/delegationRuntime.ts`）。
- `apps/desktop/src-tauri/src/bootstrap.rs`：`backend_runtime_ensure`/`backend_runtime_stop` 改为 `async` 命令，在 `tauri::async_runtime::spawn_blocking` 内通过 `AppHandle` 取得 `BackendState` 并执行原有启动/停止与事件逻辑，保持单飞锁与错误语义。
- 测试：UI 值门控与 Map 索引测试；Rust 既有 bootstrap 测试全绿并新增/确认异步命令编译与行为覆盖。

- 自动弹出前的只读探测复用 `backend_discover`（`where.exe` 依赖探测，不启动进程）：由启动流程在打开向导前调用，按 `group === "discovered"` 判定可新增；向导自身的检测步复用同一数据展示分组摘要。自动路径不写 profile、不改 `backends.json`。

- `pick_workspace_folder` 使用 `rfd::AsyncFileDialog` 在异步命令中等待，不再在线程上同步阻塞原生对话框；取消返回 `None`，界面据此解除 busy。

整体按四个平面落地，详见设计文档第 5 节；本节只记录实现接口与迁移路径。跨规格引用带规格前缀（如 `external-backend FR-017`）。

### 1. 运行时平面（FR-001、FR-005、FR-006、FR-017、NFR-002）

- 新增 `apps/desktop/src-tauri/src/backend_runtime.rs`：`BackendRuntime` 持有 profile、supervisor、独立 `AcpBridge`、`status`、`generation`、单调 `incarnation`、driver 与握手结果；`RuntimeRegistry` 以 `backendId` 索引并替换 `BackendState` 里的单一 proxy/port。内置 sidecar 作为 `bundled` 运行时保留原启动路径（FR-003）。
- 每个运行时启动独立回环桥与一次性票据；新增 Tauri 命令 `runtime_ensure`、`runtime_stop`、`runtime_list`，`bootstrap` 保留返回默认运行时端点以兼容现有启动流程。外部运行时按需启动并保持常驻，**不做空闲自动回收**，只提供显式 `runtime_stop`。
- `bootstrap.rs:95` 的全局 `RESTART_GATE` 改为 `HashMap<backendId, RestartGate>` 的按后端串行化：启动/重启/停止某个外部后端不得阻塞内置或其他后端。
- `backend_generation` 改为 `HashMap<backendId, u64>`；`ui/src/backendCapabilities.ts` 的探针键改为 `${backendId}:${generation}:${id}`；`backend://changed` 事件携带 `backendId` 与 `incarnation`。桥与运行时记录 `(backendId, incarnation, generation)`；重连/重启后旧连接、旧探针与旧回执按 incarnation/epoch fencing 拒绝（FR-005）。
- 存续与停止：`process_util.rs`/`backend_runtime.rs` 把进程状态报告为 `live | unverifiable | exited`，只有拿到 Job Object/子进程退出证据才是 `exited`；超时、静默、断连保持 `unverifiable`（`lost` 是停止/丢失原因，归入 `unverifiable`，不新增第四种 liveness）。停止失败返回结构化 `stop_unknown` 并显示在 UI，不得清状态或伪报成功。`status` 是运行时生命周期，`liveness` 描述进程/会话证据：`stopped` 只有在有退出证据时为 `exited`，否则 `unverifiable`；`error` 保留最后一次 `liveness`；`transportKind = "terminal"` 时 `acpUrl`/`ticket` 为空并使用 `terminalSessionId`。
- 桥内窄钩子（P2 引入，不做通用框架）：出站 `session/new`/`session/load` 中 `${secret:<name>}` 引用由 Rust 从凭据管理器解析替换；OAuth 型 HTTP MCP 的 Authorization header 在此按 grant 注入。解析/授权失败直接回错误响应，不记录秘密（FR-011、FR-017）。**凭据按 `hostId` 校验**：注入前比对 grant 的 `hostId` 与目标运行时 host，本机凭据不得注入远端 host（remote-workspace/SSH）——需要远端凭据时必须存在用户确认的 `credentialDelivery: { hostId, scopes }` 或在远端独立持有（NFR-001）。方法级审计记录 `backendId`、`method`、时间，不记 params（FR-017）；用量转发给既有 usage 视图（FR-019）。
- 能力门禁移除 `agentInfo.name === "goose"`：能力矩阵改为（a）标准 ACP 握手声明与 `-32601` 探测、（b）goose 扩展包按方法名探测、（c）司舵通用能力（Library、司舵 MCP、桥审计）恒可用。

### 2. 对话平面（FR-002、FR-004、FR-006、FR-007、FR-016、FR-018）

- 新增 `apps/desktop/src-tauri/src/thread_store.rs`：`threads.json` 位于应用数据目录，带版本号、大小上限与损坏备份/降级，经第 3 节的共享存储写入。记录 `SiduoThread { threadId, backendId, acpSessionId?, workspace, workspaceScope, hostId, title, relation, parentThreadId?, permissionMode?, isolation?, createdAt, updatedAt }`。
- `ui/src/state/store.ts` 从单一 `connection`/`currentId` 改为 `connections: Map<backendId, AcpConnection>` + 按 `threadId` 的 transcript；选择器统一由线程解析后端；`backendScope()` 废弃。审批、elicitation、错误、用量项都带 `backendId`/`threadId`；`ui/src/state/attention.ts` 的条目增加归属字段。审批通过连接路由回发起方，不依赖当前线程。
- 默认后端仍存 `backends.json` 的 `activeId`，新增独立命令 `backend_set_default(id)` 只改默认后端、不触发旧 `backend_select` 的清空语义；`MultiBackend` 关闭时行为等价今日单后端。
- FR-019（2026-12-24 修订）：输入框「后端」下拉接 `backend_select`（真切换）。多后端并发开启时 `backend_select` 走 `switch_runtime_preserving_runtimes`，不再有旧清空语义，规格对“不得触发 backend_select”的顾虑只适用于单后端模式；同值选择由 UI 短路（`backend_select` 对相同 id 仍会重启运行时）。`backend_set_default` 保留在设置页，只写 `activeId` 不切运行时——启动路径按 `activeId` 决定启动哪个后端，因此重启应用后默认后端生效。
- FR-022（2026-12-28 修复）：输入框的后端候选由 `ui/src/app/useBackendList.ts` 的 `useBackendList(enabled)` 提供。它在启用且处于 Tauri 时调用 `backend_list`，并把整个 `backendStatus` 对象作为 effect 依赖：每次 `backend://changed` 都由 `applyBackendStatus` 替换该对象，因此只改配置、不改运行时的保存/删除/改名也会重读列表，不再只依赖 `activeId`/`generation`。`backend_set_default` 在写完 `activeId` 后补发 `backend://changed`（与 `backend_save` 一致）；该事件只刷新列表、不重启运行时——`applyBackendStatus` 在 runtime key 不变时不做 reset。
- 停止语义：线程停止只发 `session/cancel`；父线程停止沿 `parentThreadId` 级联取消委派子线程。多后端并行扇出默认按后端各建线程并为每条线程创建独立 worktree（复用现有 worktree/会话分支能力，`docs/specs/session-branching/`），仅用户显式选择共享工作区时共用并提示并发修改风险（FR-016）。

### 3. 资产平面（FR-011、FR-012、FR-013）

- **并发持久化**：在 `apps/desktop/src-tauri/src/persist.rs` 提供共享存储辅助：每文件一把进程内互斥锁 + 单写者串行 + 临时文件写完再原子重命名 + 版本化 + 大小上限 + 损坏备份；`threads.json`、`orchestration.json`、`mcp-registry.json`、`mcp-grants.json` 与 manifest 都经它写入。消息先落盘再唤醒的写序在该层保证（NFR-008）。
- **MCP 注册表与 grant**：新增 `apps/desktop/src-tauri/src/mcp_registry.rs`（`mcp-registry.json`，按 host 存服务器定义、稀疏工作区覆盖与状态诊断）与 `mcp-grants.json`（`McpGrant { grantId, hostId, backendId, workspaceId?, serverId, trustedHash, credentialDelivery?, state }`；秘密与 OAuth 令牌只存 Windows 凭据管理器）。`trustedHash` 覆盖 `hostId + backendId + serverId + command/args + url + header 名称 + env 名称` 等非秘密目标，不含秘密值；秘密轮换不触发重新确认，目标变化触发。UI 侧 `ui/src/mcp.ts` 增加 `toAcpMcpServersForGrant(hostId, backendId, workspaceId?)`，秘密字段输出 `${secret:<name>}` 引用；工作区开关为稀疏覆盖（只存显式差异）。
- **旧数据迁移**：P2 首次启用时把 `siduo.mcpServers`（localStorage）一次性复制到 `mcp-registry.json` 的 `local` host，写迁移标记并保留 localStorage 原值作为回滚副本；同时为 `bundled` 写入对应的自动授予条目（等价保留现有“继承本地集合”行为，可显式撤销）。UI 之后以 Rust 注册表与 `toAcpMcpServersForGrant` 为唯一事实源，迁移失败不删除旧数据；迁移完成前 bundled 维持旧路径。
- **原生配置导入**：`mcp_registry.rs` 只读扫描 `~/.claude.json`、Codex `config.toml`、仓库 `.mcp.json`/`.cursor/mcp.json`。TOML 解析新增 `toml` crate（记为依赖变更并更新 `THIRD_PARTY_NOTICES.md`，见复杂度跟踪）；所有文件读取有 `MAX_JSON_BYTES` 类大小上限并按现有脱敏规则生成摘要；**仓库来源条目受 `workspace-trust` 门禁约束**：未信任工作区不自动扫描，只能用户显式触发，导入前要求逐条确认命令，默认标记不可信。Copy/Move 前备份被改文件到 `mcp-import-backups/`，Move 只删确认条目；司舵私密值永不写回 agent 配置文件。
- **OAuth**：新增 `apps/desktop/src-tauri/src/mcp_oauth.rs`：按 MCP 授权规范读取受保护资源/授权服务器元数据，使用 PKCE 与随机 `state`，在 `127.0.0.1` 随机端口回环回调（复用 `local_http` 能力，仅单次、限定路径、超时关闭），必要时动态客户端注册；服务器不允许回环回调时提供粘贴回调地址回退；令牌与刷新令牌存 Windows 凭据管理器，按过期时间提前刷新，长会话无法刷新时提示重新授权并在 UI 显示；打开系统浏览器通过已有 `windows-sys` 调 `ShellExecuteW`，不新增 opener 插件依赖。撤销即删除令牌并使新会话不再携带。确认页明确“注入后后端进程会在内存中收到令牌，司舵无法保证适配器不持久化”。
- **Library**：新增 `apps/desktop/src-tauri/src/library.rs` 与 UI `ui/src/library.ts`：规范技能存项目 `.siduo/library/skills/<name>/SKILL.md`（工作区库）与 `~/.siduo/library/skills/<name>/SKILL.md`（用户级全局库）；`library_skill_get/save/delete` 管理工作区库，`library_global_skill_list/get/save/delete/copy_to_workspace` 管理全局库并复制到当前工作区；编辑保留未知 frontmatter，工作区删除前按投影规则清理未改动副本；全局库不直接投影，需先复制到工作区。Library 面板计算并展示待投影更新，支持“投影全部待更新”与可选的“自动投影可安全更新的副本”（仍走 plan+digest，不覆盖用户修改/冲突副本，偏好存 localStorage `siduo.libraryAutoProject`）；投影目录表只启用已在 `docs/compatibility/acp-backends.md` 核实的后端目录（共享根与各后端自有目录）；绑定结构 `{ hostId, backendId, workspaceId?, delivery, state }`，复制到远端只带结构不带秘密。默认只复制；开启链接时在 Windows 使用目录 junction（`mklink /J` 等价 API），不可用回退复制，链接记录在 manifest 并经 containment 校验，与逃逸符号链接区分。更新执行第 3 节共享存储与计划流程：`plan_update` 生成 `No change/Will update/Will link/Left alone` + 原因 + 计划摘要；执行前复核哈希，不符报 `Changed since you reviewed it` 并中止该项；替换前备份到 `library-backups/`；只有“仅含司舵写入且哈希匹配已发布版本”的副本才可更新；不删除非司舵创建文件夹；共享根/仓库目录投影受工作区信任门禁约束。
- 技能开关：有原生开关的后端（如 Claude `skillOverrides`、Codex `skills.config`）走原生配置；没有的只在司舵技能菜单隐藏并标注。矩阵展示“来源 × 后端（可用/被覆盖/不支持/冲突/Left alone）”。现有 `skillLayers.ts` 复用来源分层。
- **司舵 MCP server**：新增 `apps/desktop/src-tauri/src/siduo_mcp.rs`（回环 HTTP + 本机票据）。工具：`list_backends`、`orchestrator_capabilities`、`delegate_task`、`task_status`、`task_cancel`、`task_ask`、`task_gate_create`、`task_gate_resolve`、`worker_done`、`thread_list`、`thread_read`、`thread_send`、`thread_interrupt`、`siduo_guide`。每个注入条目携带绑定 `(backendId, incarnation)` 的短期令牌；服务端按令牌解析调用者，只能读取/操作自身线程子树（沿 `parentThreadId`）；跨后端线程操作为单独授权位（默认关）或逐次 UI 确认，未授权线程不出现在任何列表/搜索结果。`list_backends` 与 `delegate_task` 的可选目标必须是已信任、启用且在资产页开启“允许被委派”（默认关闭）的后端与声明模型。权限审批（ACP `session/request_permission`）只由用户在 UI 回答，司舵 MCP 没有代答工具。`siduo_guide` 返回 Rust 侧版本化指南；stub 技能只投影给已授予司舵 MCP 的后端。

### 4. 协作平面（FR-013、FR-014、FR-015）

- **持久化编排（借鉴 Orca Orchestration；2026-12-28 按 A2A 任务语义修订为 v2）**：新增 `apps/desktop/src-tauri/src/orchestration.rs`（`orchestration.json`，经共享存储写入；`VERSION = 2`，读取到 v1 时显式迁移：缺少的 `contextId` 取 `parentThreadId ?? taskId`，`referenceTaskIds=[]`，各实体 `revision=0`，文件 `revision` 升到 1；v9 等未知版本仍报错）。模型：`Task { taskId, spec, status: pending|ready|dispatched|completed|failed|canceled|rejected|waiting_input|waiting_auth|blocked, contextId, referenceTaskIds[], revision, result?, blockedReason?, failureReason?, parentThreadId?, consecutiveFailures, currentDispatchId? }`（不含 Run 与依赖 DAG，后续再议）、`Dispatch { dispatchId, taskId, backendId, threadId, attempt, idempotencyKey, requested?, effective?, outcome?, revision }`、`Message { messageId, dispatchId?, taskId?, kind, body, answer?, answeredBy?, revision }`、`Gate { gateId, taskId, question, options, resolution?, answeredBy?, revision }`。终态为 `completed|failed|canceled|rejected`，不可再 `mark_ready`/派发/改写；`waiting_input|waiting_auth` 为中断态，可 `mark_ready` 继续；`blocked`（`unverifiable`/`circuit_open`）为可恢复等待态，可 `mark_ready` 或取消。`mark_ready` 只接受 `pending|waiting_input|waiting_auth|blocked`；需要重试或细化时新建 task，通过 `delegate_task` 的 `contextId`（缺省为父线程 id）与 `referenceTaskIds` 关联旧任务，旧 task 保持不变。完成权威来自当前 dispatch：`worker_done` 必须带匹配的 `taskId + dispatchId`，陈旧/重复回报返回错误；`outcome` 仅 `succeeded|failed`；回合结束仍无 `worker_done` 记 `failed (missing_worker_done)`，`unverifiable`（含 `lost`）不判失败而是 `blocked`；连续失败默认 3 次熔断为 `blocked`。`task_cancel` 把任务置为 `canceled` 终态，已终态再取消返回错误。`task_ask` 默认投递父线程（父线程不活跃或策略需人工时进 UI 待答卡片）；gate 由 coordinator 通过 `task_gate_create/task_gate_resolve` 管理，首答为准、重复不同答案报 `answer_conflict`；权限审批永不经过司舵 MCP。
- **任务级订阅读模型（FR-023）**：`orchestration.rs::mutate` 每次写入递增文件 `revision`，并按前后快照差异给变化的 Task/Dispatch/Message/Gate 打上该 revision；`prune_file` 实际删除条目时记录 `prunedAtRevision`。新增只读命令 `orchestration_changes(since)`：`since >= prunedAtRevision` 且 `since <= revision` 时只返回 revision 更大的实体，`removed` 时（`since < prunedAtRevision`）或 `since == 0` 返回 `reset: true` 与全量快照；`since > revision` 也按 reset 处理。`orchestration_list` 保持原返回形状并新增 `revision`。UI 侧 `ui/src/orchestrationSubscription.ts` 提供纯函数 `mergeOrchestrationChanges`，`DelegationDock`/`DelegationDispatcher` 首次取 `orchestration_list` 记录 revision，后续轮询或 `orchestration://changed` 先取 `orchestration_changes` 合并，reset 时回退全量；不新增网络服务或端口。
- **委派与唤醒**：`delegate_task` 校验目标后端已信任、启用、允许被委派、模型在声明列表、`permissionMode` 不宽于父线程；默认上限 8 子线程 / 2 层深度 / 4 并发。`thread_store::insert` 为 insert-only 写入：锁内校验 `validate_thread` 后，若同 id 已存在则返回 `线程已存在：<id>` 且不改动原线程，仅在不存在时追加；`thread_store::upsert` 保留原整条替换语义，只供 UI 的 `thread_upsert` 使用。`delegate_task` 先校验 `childThreadId`（沿用线程 id 规则，1–64 字符且仅字母/数字/点/下划线/连字符）并 insert-only 写入子线程，再调用 `create_dispatched_task`；后者失败时调用 `thread_store::delete` 补偿删除刚插入的子线程并返回原错误。默认 `mode: "async"`：落盘 Task/Dispatch 后立即返回；子线程完成后结果先持久化，再按父线程状态投递——父线程空闲时由司舵经其连接发一条 system 包装的 `session/prompt` 唤醒；父线程忙碌时排队到当前回合结束（与现有排队消息机制一致）；父线程已删除/归档时只保留可查询结果。同步模式必须带等待预算（默认 ≤ 30 秒），超时返回 pending 并继续后台；不得让 MCP 调用无限阻塞。启动回执区分 `requested`/`effective`。
- **权限与停止**：子线程审批以带子线程名的条目冒泡到父线程并在父连接回传；子线程对用户只读，消息通过 `thread_send` 发给父线程；停止父线程级联；停止结果按 `live/unverifiable/exited` 报告，无法证明退出返回 `stop_unknown` 而不清状态。
- 接力：新增 `ui/src/handoffSeed.ts`（纯函数，输入司舵 transcript，输出预算裁剪种子），由 UI 预览确认后通过 `session/new` + 首条 prompt 播种；任何自动错误/配额路径不得调用它。
- 血缘与并行扇出 UI 复用现有线程列表与侧聊组件；线程卡片显示后端徽标与 Task/Dispatch 状态。

### 5. 发现与向导（FR-008、FR-009、FR-010）

- 发现目录扩展 `backend_presets.rs`/`backendPresets.ts` 为 `DiscoveryCatalog`（镜像并有跨端一致性测试）：每项含 `minVersion`（最低要求版本，不是已安装版本）、`surface`、依赖、来源、认证提示与结构化核实信息 `verified: { status: "verified"|"user-installed"|"unverified", verifiedAt?: string }`。新增 `apps/desktop/src-tauri/src/backend_discovery.rs` 与命令 `backend_discover`（无参数，返回**扁平候选列表**，UI 按四组展示；每项含 `resolved`/`available`/`dependencies`/`minVersion`/`surface`/`authHint`/`sourceUrl`/`verified`/`group`）。探测只做 `where.exe`、固定目录文件存在性与 `.exe` 形态检查、以及现有 `resolve_npx`；并行执行、单候选 5 秒超时、不启动进程、不读配置内容、不访问网络。
- 向导组件：`ui/src/components/onboarding/BackendDiscoveryWizard.tsx` 与四步子组件、同目录测试；交互细则见 `docs/superpowers/plans/2026-12-19-multi-backend-wizard-detail.md`。状态机 `idle → scanning → results → confirming → done`，卡片子状态 `pending/submitting/confirmed/failed/skipped`；确认保存复用现有 `backend_save`/哈希确认逻辑。选择/确认卡片展示最低要求版本、形态建议与登录提示；完成步提供显式“测试连接（需确认后启动程序，复用 `backend_test`/`external-backend` FR-008 逻辑）”与“查看登录/安装指引”。
- 向导状态：`ui/src/onboarding.ts` 用 `createVersionedStorage` 存 `{ shown: boolean, shownAtVersion?: string }`；`App.tsx` 在窗口就绪、`MultiBackend` 开启且 `shown !== true` 时打开向导，**每台设备只自动展示一次**，升级版本不重复弹；跳过/关闭/关窗都写入 `shown: true`；设置页手动入口复用同一组件且关闭不改该状态。`ui/src/state/store.ts` 提供 `openDiscoveryWizard`/`closeDiscoveryWizard`/`markDiscoveryWizardSeen` action。
- 默认后端选择在完成步使用独立 `backend_set_default` 命令，不走旧的 `backend_select`。

### 6. 终端托管后端（FR-018，P5，可选）

- 新增 `apps/desktop/src-tauri/src/terminal_backend.rs` 与前端 `ui/src/backends/terminalAdapter.ts`：复用 `terminal.rs` 的 ConPTY，在 `BackendRuntime` 中提供 `transportKind: "terminal"` 的终端上游；每进程入 Job Object，遵守 NFR-002 三态存续与 `stop_unknown`。
- 界面同时提供清洗后的 transcript 与可见的原始终端视图；CLI 的权限/交互提示由用户在该终端视图输入回答，司舵不提供结构化审批卡也不代答；写入 PTY 时做换行保护，不断言能解析所有 CLI 的块边界。
- “在终端/对话中继续”只在目标后端与宿主支持原生续接或可导入时启用：复制为裁剪后的新会话并明确标注有损，原会话保留；不支持时禁用并说明原因。e2e 用 `ui/e2e/fake-agent.mjs --terminal` 模拟交互式 CLI。

### 7. 未选方案

- **保持单活动后端 + 仅后台委派**：无法并行查看与审批两个后端，切换仍清空，否决。
- **照搬 T3 做 provider-neutral 控制面**：放弃司舵自有 transcript、快照与 goose 补丁安全策略，否决。
- **内置模型网关（magpie 式）**：与多后端/共享资产无直接关系，且用户可用 goose 指外部网关，否决。
- **UI 直接连接各后端桥并持有远程 token**：违反现有 CSP 与密钥规则，维持 UI 只连本机桥；每运行时独立本机票据。
- **发现阶段直接调用候选 `--version` 或读认证文件**：违反命令确认边界，版本与登录状态留给确认后的测试连接。
- **照搬 Orca 的终端抓屏作为一等后端**：终端输出解析有损且无法提供结构化审批/脱敏，只作为 FR-018 的降级适配器并明确标注。
- **在司舵内做自动账号切换或第三方自动登录**：超出同意边界；只提供 OAuth 授权与显式“查看登录指引”。

### 8. 分期与依赖

- P0 地基（无用户可见变化）：runtime 抽象与按后端 gate、generation/incarnation、存续三态基础、共享持久化存储、线程索引与 store 绑定。
- P1：并发连接池、归属、`MultiBackend` 开关、能力驱动门禁、`backend_discover`（扁平列表含最低要求版本/形态建议/结构化核实）、`backend_set_default`、四步向导（每设备一次）。
- P2：`SharedLibrary` 开关、MCP host 注册表/旧数据迁移/原生配置导入（信任门禁+备份）/OAuth（含依赖变更）/秘密解析钩子、Library 投影计划/摘要/备份/junction 选项与矩阵、stub 技能与 `siduo_guide`。
- P3：`SiduoMcp` 开关、司舵 MCP server（调用者作用域令牌）、持久化 Task/Dispatch/Message/Gate 委派、worker 工具与异步唤醒、接力、并行扇出默认 worktree。
- P4：方法级审计与跨后端用量汇总。
- P5（可选、独立开关 `TerminalBackend`）：终端托管适配器与“在终端/对话中继续”。
- 各阶段开关默认关闭；关闭即回退到上一阶段行为，不删除数据。

## 宪法检查

- [x] I. 规格先行：用户可见行为（多后端、发现向导、共享资产、MCP 注册/OAuth、持久化编排、终端托管、用量汇总）已写入 `PRODUCT.md`。
- [x] II. 验证门禁：各 FR/NFR 有对应 AC；UI/Rust/e2e/真机验证列入测试节与 TASKS。
- [x] III. 安全边界：密钥与 OAuth 令牌只进凭据管理器并由 Rust 解析/注入；凭据绑定 host，本机秘密不注入远端；仓库配置导入/投影受工作区信任门禁与大小上限约束；司舵 MCP 按调用者作用域令牌授权；委派权限不放大；发现不执行进程、不读认证内容。
- [x] IV. 补丁与依赖：不改 goose 补丁；不引入数据库与通用中间件框架；新增 `toml` crate 仅用于解析 Codex `config.toml`（许可证 MIT/Apache-2.0，已记入复杂度跟踪并更新 `THIRD_PARTY_NOTICES.md`）；打开浏览器复用已有 `windows-sys` 的 `ShellExecuteW`，OAuth 回调复用 `local_http.rs`，不新增 opener 插件依赖。
- [x] V. 许可证与来源：设计借鉴 magpie、T3 Code 与 Orca（均为 MIT），只借鉴设计未复制代码；详细对比保存在本地 `参考/`，规格与 TECH 中外部事实带来源链接与核实日期（2026-12-19）。
- [x] VI. 界面与文案：向导（含最低要求版本/形态/登录提示与显式测试/指引动作）、资产矩阵（计划/摘要/冲突/诊断）、终端视图、审批归属文案走 `t()` 中英文成对；交互状态、键盘与焦点管理、主题变量纳入验收。
- [x] VII. 简单优先与可回滚：四个独立开关默认关闭；不做通用中间件框架、不新增数据库、不做可视化 DAG 与自动回收；回滚路径见下。

## 风险

- 多运行时带来进程、端口与恢复复杂度：外部运行时按需启动、每运行时独立 Job Object、显式停止、统一回收并断言残留为 0（AC-001、AC-019）。
- 多后端审批与错误归属混淆：所有待办项强制携带 `backendId`/`threadId`，审批按连接路由（AC-004）。
- 技能投影与其他工具（magpie、Orca、用户手工）互相覆盖：manifest 哈希所有权、冲突不覆盖、只删未改动自有文件、计划摘要与写前复核、备份目录（AC-012、AC-018）。
- 外部后端不继承 goose 补丁：桥内审计/秘密边界可补偿，但不假装沙箱；界面持续声明差异（AC-007、AC-018）。
- 司舵 MCP 越权：调用者作用域令牌 + 自身子树限制 + 跨后端单独授权/逐次确认 + 审计；未授权线程不出现在结果（AC-013）。
- 凭据跨主机泄漏：凭据绑定 hostId，本机秘密与令牌默认不离开本机，远端需显式 `credentialDelivery` 确认；确认页说明令牌会在后端进程内存中出现（AC-011、AC-018）。
- OAuth 流程失败或令牌过期：PKCE/state/随机端口/单次回调/超时关闭/粘贴回退/刷新与重新授权提示；令牌撤销即时生效；不记录令牌（AC-011、AC-017）。
- 不可信仓库配置与超大文件：工作区信任门禁、显式触发、逐条确认、`MAX_JSON_BYTES` 上限、脱敏摘要（AC-011、AC-018）。
- 并发写 JSON 损坏或乱序：共享存储单写者锁 + 原子重命名 + 写前落盘；按后端 RestartGate 避免跨后端阻塞（AC-019、AC-025）。
- 存续状态误判与残留：三态、`stop_unknown` 不清状态、消息只重放一次、`unverifiable`（含 `lost`）不判失败（AC-014、AC-019）。
- 委派失控与协议卡死：目标限制为已信任且显式允许被委派的后端与声明模型、权限不放大、上限、默认异步 + 有界同步等待 + 排队唤醒 + `missing_worker_done` 兜底；权限审批永不由 MCP 代答（AC-013、AC-014）。
- 终端托管有损：可见终端让用户回答提示、如实标注降级、`TerminalBackend` 默认关闭、排在 P5（AC-026）。
- 并行扇出冲突：多后端默认各自 worktree 隔离，共享工作区需显式选择并提示（AC-016）。
- 发现目录过期或探测超时：目录带核实日期与结构化核实信息，未核实不纳入或标 `unverified`；最低要求版本与已安装版本在 UI 上区分；单项超时不阻塞（AC-008、AC-020）。
- 单后端回归：P0 等价重构 + 每阶段开关默认关闭 + 延迟基准（AC-003、AC-023、AC-024）。

## 测试

- **Rust**（`cargo test`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`）：`backend_runtime` 多实例启停隔离、按后端 RestartGate、generation/incarnation 分桶与 fencing、三态存续与 `stop_unknown`、共享存储锁/原子写/损坏降级/大小上限、`threads.json`/`orchestration.json` 版本化与恢复、MCP 注册表/grant `trustedHash` 不含秘密与秘密轮换、`mcp_import` 信任门禁/大小上限/写前备份、`mcp_oauth` 授权/刷新/撤销/粘贴回退/失败拒绝、桥内 `${secret:…}` 与 OAuth 注入失败拒绝、凭据 host 校验拒绝本机凭据注入远端、`backend_discovery` 不启动进程/超时/最低要求版本与形态字段/扁平列表、`library` 计划摘要/写前复核/备份/未改动副本判断/junction 回退/只删自有未改文件与 containment、`orchestration` Task/Dispatch/Message/Gate 状态机/幂等/熔断/missing_worker_done/首答为准、司舵 MCP 调用者作用域令牌与跨后端拒绝、`siduo_guide`（AC-002、AC-005、AC-011、AC-012、AC-013、AC-014、AC-017、AC-019、AC-025）。
- **UI**（`npm --prefix ui test -- --run`、`npm --prefix ui run build`）：store 多连接与审批归属、能力驱动门禁、`backend_set_default` 不清空状态、输入框后端列表在仅保存/删除/设为默认后的刷新（`useBackendList`）、向导四步（含每设备一次展示、关闭/关窗计为已展示、最低要求版本/形态/登录提示、显式测试与指引）与键盘/无障碍、资产矩阵与计划摘要/冲突/诊断、委派状态/待答卡片/血缘、用量汇总 UI、i18n 扫描（AC-002、AC-004、AC-005、AC-009、AC-010、AC-014、AC-016、AC-022、AC-027）。
- **e2e**（`ui/e2e/`，扩展 `ui/e2e/fake-agent.mjs` 支持两个后端实例、固定发现探测表与 `--terminal` 模拟）：并行双后端与默认 worktree、委派工具往返（幂等/熔断/ask/gate/worker_done/异步唤醒排队/missing_worker_done）、权限冒泡、停止级联与存续三态、首次启动向导与跳过后升级/重启不再弹、发现阶段不启动进程、MCP 导入/OAuth 注入与 host 边界、技能更新计划/写前复核/junction 回退、终端托管可见终端与“继续”复制（AC-001、AC-008、AC-009、AC-010、AC-011、AC-012、AC-013、AC-014、AC-015、AC-016、AC-019、AC-020、AC-026）。
- **人工/真机**：Windows x64 上实测内置 goose + 一个外部 ACP（Claude Code 或 `goose acp`），记录切换/启动耗时与残留进程；走查首次启动与设置重开向导；走查 MCP OAuth 授权/刷新/撤销与技能更新计划（AC-007、AC-011、AC-012、AC-024）。
- **规格与一致性**：`npm run check:specs`、`scripts/check-redaction-parity.ps1`、`scripts/check-versions.ps1`、`THIRD_PARTY_NOTICES.md` 同步 `toml`；改 ACP 行为同步 `docs/compatibility/acp-backends.md`。

## 回滚

- 特性开关 `MultiBackend`、`SharedLibrary`、`SiduoMcp`、`TerminalBackend` 默认关闭；关闭任一开关回到上一阶段行为，保留已有 `backends.json`、线程索引、grant、注册表、编排状态、计划/备份与投影记录，不自动删除。
- 向导：已展示记录可在本地存储清除后重试；关闭只在每台设备首次自动弹出，不影响启动路径与设置；测试连接与登录指引不会自动执行。
- 技能投影：可“一键撤销全部投影”，按 manifest 只删司舵创建且未改动的文件/文件夹；用户改过的副本保持 Left alone；冲突文件从未被写入；替换前备份保留在 `library-backups/` 可手工恢复。
- MCP 注册表/grant/OAuth：撤销后新会话不再发送条目或注入令牌，条目与令牌随撤销清理；导入前的备份可恢复；旧 `siduo.mcpServers` localStorage 在迁移后保留作回滚副本；私密值从未写回 agent 配置文件；`toml` 依赖可随 P2 一起移除并还原锁文件。
- 持久化编排：关闭 `SiduoMcp` 后不再注入工具；已创建线程与 Task/Dispatch 记录保留可读；状态机文件版本化可忽略重建；三态与 `stop_unknown` 为只读报告，关开关不影响进程清理逻辑。
- 终端托管：关闭 `TerminalBackend` 后隐藏入口并停止拉起新 PTY；已运行的终端会话按普通终端处理。
- P0/P1 内部重构无数据格式变更；版本化文件在降级时可忽略并重建映射。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增每后端独立运行时/桥与按后端 gate（多进程与多回环端口） | 支持多个后端同时在线、独立故障隔离与启动不互相阻塞（FR-001、FR-006） | 单全局桥 + 全局 gate 会让所有后端串行、一个失败或重启拖垮全部，也无法满足线程级绑定（FR-002） |
| 新增 `persist.rs` 共享存储与多份版本化文件（threads/orchestration/mcp-registry/grants） | 线程身份、编排状态、MCP 注册与授权需要稳定记录并要求并发安全（FR-002、FR-011、FR-014、NFR-008） | 复用 `backends.json` 会混入不相关状态；localStorage 无法被 Rust 侧司舵 MCP 读写，也无法保证锁与原子写；不引入数据库 |
| 新增本机司舵 MCP server 与调用者作用域令牌 | 跨后端协作需要所有后端都能接入的协议面且必须防越权（FR-013、FR-014） | UI 直接拼装委派无法处理权限、审批冒泡、唤醒与级联停止；无作用域令牌会让任意外部后端读取所有线程 |
| 新增 `mcp_oauth.rs` 与 `toml` 依赖 | 用户登录一次 MCP、所有后端共用且不写进各家配置；读取 Codex `config.toml` 需要 TOML 解析（FR-011） | 让每个后端各自 OAuth 会分散写入令牌且难以撤销；手写 TOML 解析器比成熟小 crate 更易错；浏览器打开复用 `windows-sys` 避免新增插件 |
| 发现目录 + 固定候选目录扫描 | 降低添加外部后端的门槛（FR-008） | 仅靠 PATH `where.exe` 会漏掉 npm/nvm 等常见安装位置；让用户手填命令与路径违背目标 |
| 新增终端托管适配器（`terminal_backend.rs`，P5） | 让没有 ACP 实现的 CLI agent 也能以降级形态接入（FR-018） | 只服务有 ACP 适配器的 agent 会把多数 CLI 挡在门外；把 PTY 抓屏当一等能力又损失审批与脱敏，因此独立开关与明确降级 |
