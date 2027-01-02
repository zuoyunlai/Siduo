# 多后端、共享资产与跨后端协作

- ID：`multi-backend`
- 状态：已实现
- 关联计划：`docs/superpowers/plans/2026-12-19-multi-backend-shared-assets-design.md`、`docs/superpowers/plans/2026-12-19-multi-backend-wizard-detail.md`
- 关联任务：`docs/specs/multi-backend/TASKS.md`
- 关联规格：`docs/specs/external-backend/`、`docs/specs/remote-workspace/`、`docs/specs/skill-layers/`、`docs/specs/host-parity/PRODUCT.md`（待批准；保护矩阵口径将扩展为「后端 × 三层深度 × 宿主」维度，跨宿主对齐后逐后端档位由探测驱动）、`docs/specs/client-tiers/PRODUCT.md`（待批准；端分层不改变后端注册表语义）
- 关联决策：`docs/adr/0012-dual-host-parity-client-tiers.md`（提议；`allow` 自动放行判定依据锁死为后端标识，与宿主无关）

## 意图

现在的司舵一次只能绑定一个活动后端，切换会清空界面状态；技能与扩展是 goose 私有能力，换到外部 ACP 后端就全部隐藏；后端之间无法协作。本功能让多个后端同时存在并同时工作，让技能与 MCP 资产按后端共享，让后端之间可以互相委派与接力，并让所有已确认的后端在控制面拥有一等公民地位。设计同时吸收了 magpie、T3 Code 与 Orca 的可借鉴做法（来源与对比见本地参考报告与 TECH）。

## 目标

- 用户可以在同一工作区并行使用多个已确认后端（内置 goose 与外部/远程 ACP），线程级选择后端，不再全局切换后清空全部状态。
- 所有已确认后端在控制面权利对等：线程绑定、composer 选择、Library 资产、司舵 MCP、作为父线程委派或被委派、审批与用量归属规则一致；门禁按能力而不是按 agent 名称。
- 添加后端时自动发现本机已有 agent；首次启动自动弹出发现结果向导，四步引导添加。
- 一份资产（首期为 MCP 与技能）只维护一处，按后端显式授予或投影；准确展示每个后端实际可用的条目、来源与不可用原因。
- 后端之间可以互相协作：委派子线程为主，显式有损接力为辅，支持同题并行扇出。
- 原生没有 ACP 实现的 CLI agent 可以通过终端托管降级接入，并如实标注能力差异。
- 内置 goose 仍是出厂默认后端；单后端用户升级后无行为与性能回退。

## 非目标

- 不做模型网关或 provider/配额池化（可由用户把 goose 指向外部网关）。
- 不把司舵做成 provider-neutral 的纯控制面；司舵保留自有线程、transcript、goose 补丁与安全策略。
- 不实现自动降级到内置后端，不自动安装或自动升级外部 agent、技能或 MCP；不自动切换账号或替用户完成第三方登录（OAuth 授权由用户在浏览器完成）。
- 不提供沙箱；语义层只在后端请求审批或支持 hooks 时生效，进程层与事后层对本地子进程可达；不承诺强制拦截第三方后端进程内部的工具调用，也不承诺终端托管后端具备与结构化 ACP 后端相同的审批、脱敏与能力探测（2026-12-31 按 `tool-governance-gateway` 改写）。
- 首期不做 instructions、subagents 类资产，不做发现 SSH 远端主机上的后端，不做任务依赖 DAG 的可视化编排。
- 不提供自动后台运行时回收（只提供显式停止入口）。

## 功能需求

- **FR-021**：「选择目录」必须通过不阻塞界面的异步原生对话框完成；对话框关闭或取消后界面立即恢复可交互，不得出现选择器不弹出且切换器永久禁用的状态。
- **FR-001**：系统必须能够同时维持多个后端运行时（内置 goose 与已确认的外部/远程 ACP 后端）；每个运行时拥有独立的回环桥、端口、票据、状态、generation 与进程生命周期，停止或失败一个运行时不得影响其他运行时。
- **FR-002**：每个线程必须绑定且只绑定一个后端；`SiduoThread` 由司舵拥有并持久化在 Rust 侧版本化存储中，`acpSessionId` 是可替换的运行时绑定，并记录 `workspaceScope` 与 `hostId`；新建线程可以选择任一已确认后端；`activeId` 表示新线程的默认后端，用户可通过独立的“设为默认后端”操作改为任一已确认后端（不得触发旧 `backend_select` 的清空语义），出厂默认仍为 `bundled`。
- **FR-020**：输入框的「后端」下拉必须**切换当前后端**（`backend_select`，多后端并发开启时走保池切换，不清空其他后端的运行时，并发出 `backend://changed`），选择与当前 `activeId` 相同时不得产生任何调用；「设为默认后端」仍是独立操作，只影响新建线程，不中断当前连接。两个入口不得混用同一语义：下拉不写默认语义之外的内容，设置页的默认操作不切换运行时。（2026-12-24 修订：原设计把输入框下拉接到“设为默认”，实测用户必然将其理解为切换当前后端。）
- **FR-022**：输入框读取的后端列表必须随配置变更即时刷新：在设置或发现向导中新增、编辑、删除后端或修改默认后端后，即使当前运行时（`activeId`/`generation`）未变，「并行扇出后端」候选与「后端」下拉无需重启或切换当前连接即呈现最新配置；`backend_save`、`backend_delete`、`backend_select` 与 `backend_set_default` 都须发出 `backend://changed` 通知界面重读后端列表，且“设为默认”的通知不得触发当前运行时重建。
- **FR-023**：编排状态必须提供任务级只读订阅契约：`orchestration_list` 返回单调递增的 `revision`；`orchestration_changes(since)` 返回 `revision > since` 的任务、派发、消息与决策门增量；文件被裁剪（pruned）导致增量不可靠时返回 `reset: true` 与全量快照；客户端先取快照记录 revision，再按增量合并并去重，终态后可停止订阅；不得新增网络服务或监听端口。 `reset: true` 载荷必须同时携带 `prunedAtRevision`（触发裁剪的 revision），客户端 reset 时必须用它更新本地 `prunedAtRevision`，避免继续以旧游标请求而反复触发 reset；编排文件中的 `gates` 也必须有上限裁剪（`MAX_GATES`，超出时优先移除最旧的已解决决策门，仍超出再移除最旧的未解决门），裁剪发生时同样推进 `prunedAtRevision`。本次裁剪实际删除的任务或派发，其被引用关系必须一并清除：`messages` 引用被删任务或派发、`gates` 引用被删任务时同步移除对应条目，对从未存在 id 的既有语义不变；清除悬空引用同样视为裁剪并推进 `prunedAtRevision`。
- **FR-024**（2026-12-28 修订）：桥层 MCP 凭据注入必须绑定已确认目标：转发 `session/new`、`session/load`、`session/resume` 前，桥必须按注册表已确认条目校验请求中该 server 的实际目标（`transport` 类型、stdio 的 `command`/`args`、HTTP 的 `url`、`env` 与 `header` 名称集合），任一字段与注册表条目不一致即拒绝整个请求（fail-closed）且不注入任何秘密或 OAuth 令牌；`env`/header 只能引用条目声明的字段；OAuth `Authorization` 只注入 url 与条目一致的请求；ACP `McpServerStdio` 不携带 `cwd` 字段，请求缺省 `cwd` 可接受（按后端默认目录），若请求显式携带 `cwd` 则必须等于条目的 `cwd`；同一 host 内注册表 server 名称必须唯一，写入与解析时遇到同名重复条目须拒绝并给出可读错误（历史数据不自动改写）；`session/resume` 与 `session/new`、`session/load` 一致执行凭据解析与司舵 MCP 注入，注入幂等（已存在时不重复添加，只刷新当前令牌）。
- **FR-025**（2026-12-28 修订）：编排状态写入必须事务化：`orchestration.json` 的读-改-写闭包返回业务错误时不得落盘，也不得推进全局 `revision` 或任何实体 `revision`；只有成功完成的修改才持久化并递增 revision。
- **FR-026**（2026-12-28 修订）：ask/决策门的答复必须回传给 worker：`answer_message`（`orchestration_answer_ask` 与 `task_ask` 的答复落点）与 `resolve_gate`（`orchestration_answer_gate` / `task_gate_resolve` 的决议落点）在首次写入答案/决议的同一次编排写入中，必须持久化一条发给 worker 线程的唤醒消息（`kind="wake"`、`parentThreadId` 为该 dispatch 的线程、`deliveryState="pending"`、消息体含问题与答复并注明来源，答复正文视为不可信引用而非系统权威），由既有唤醒投递纪律（先持久化后投递、空闲立即发/忙碌排队）送达 worker 线程；重复提交相同答案不得重复生成唤醒，冲突答案仍报 `answer_conflict`；`task_status` 除 `task`/`dispatches` 外必须返回该任务的 `messages`（含 ask 与答复）与 `gates`（含决议）供 worker 与协调者查询。
- **FR-027**（2026-12-28 修订）：`worker_done` 的完成落盘与父线程唤醒必须原子：`complete_dispatch_with_wake` 在同一次编排写入中记录 dispatch outcome、更新 task 状态，并在需要投递（`delivery` 为 `prompt`/`queued`）时写入 `wake-<taskId>-<dispatchId>` 唤醒消息；任一失败整体不生效；对已完成的同一 `(taskId, dispatchId)` 重复调用 `worker_done` 必须幂等——返回既有 `task.status` 与既有唤醒（`replayed: true`），不重复写入、不报"重复的完成回报"错误，冲突的 `outcome` 以首次为准；同一 dispatch 的并发重复回报由编排锁串行化后同样按首次结果返回。 无论 `outcome` 为 `succeeded` 还是 `failed`，worker 返回的 `result` 文本都必须保留在 `task.result`（失败不得丢弃结果文本），唤醒正文同样引用该结果。
- **FR-028**（2026-12-28 修订）：司舵 MCP server 必须提供模型可直接调用的协议面：`tools/list` 每个工具带非空 `description` 与 `inputSchema`（`type:"object"`，声明参数名、类型、必填项与必要的枚举/数值范围/长度约束）；工具业务失败以 `result: { content:[{type:"text",text:...}], isError: true }` 返回，不得返回 JSON-RPC error；未知工具 `-32602`、未知方法 `-32601`、畸形 JSON `-32700`；`initialize` 按客户端 `params.protocolVersion` 协商（请求版本受支持时回显，否则回最新支持版本；当前支持 `2025-06-18`、`2025-03-26`、`2024-11-05`）；无 `id` 的 JSON-RPC 通知不得返回响应体（HTTP `202 Accepted`，空 body）；`ping` 返回空对象结果；`/mcp` 只接受 `POST`，其它方法返回 `405` 且带 `Allow: POST`，非 `/mcp` 路径返回 `404`。
- **FR-029**（2026-12-28 修订）：委派限额必须在编排写锁内执行：`create_dispatched_task_limited` 在创建任务的同一次编排写入中校验父线程的**非终态子任务数**（`max_children`）与**处于 `dispatched` 的并发子任务数**（`max_concurrency`），并发委派不得突破；深度按线程层级在派发前校验；超限返回既有错误语义且不落盘、不推进 revision；已完成/失败/取消/拒绝的子任务不再计入活跃子线程数。
- **FR-030**（2026-12-28 修订）：投递 claim 必须带租约：`claim_wake` 与 `claim_dispatch` 把 claim 记录在编排状态的内部租约簿记（id → claim 时间戳，不进入读模型载荷）；租约 `CLAIM_LEASE_SECS`（120 秒）内并发 claim 返回空，过期（或无时间戳的旧 claimed）且未超过最大尝试次数的 claim 可被重新认领并递增 attempts，超过上限则置 failed（dispatch 按既有逻辑同时标 outcome 并使任务失败）；`ack_wake`/`ack_dispatch` 只允许从 `claimed` 状态转移，进入 `delivered`/`queued`/`failed`/`query_only` 后任何 ack（含 `pending`）不得回退；UI 对 `orchestration_ack_dispatch("delivered")` 必须在 `conn.prompt` 被接受之后调用，prompt 失败不得标 delivered；`task_cancel` 成功后必须为 worker 线程持久化一条 `thread_interrupt` 消息（UI 以 `session/cancel` 中断其回合）。 `claim_wake` 判断父线程是否存在时必须持有 `threads.json` 文件锁读取已提交的线程索引快照，不得在未加锁状态下读取，避免与线程删除/写入并发产生错误的 `query_only` 判定。
- **FR-031**（2026-12-28 修订）：委派调度 UI 不得无条件写 store：`DelegationDispatcher` 每次读取编排与线程后，仅当 `delegatedSessions`（子线程标题映射）、`delegationAsks`、`delegationGates` 的值与当前状态不同才调用 setter（值比较，非引用比较）；`orchestration://changed` 事件驱动刷新，轮询间隔降频为兜底（≥10 秒）；`mapDelegationAsks` 必须用 `dispatchId` 的 Map 索引避免 O(m×n)，输出顺序与语义保持不变。
- **FR-032**（2026-12-28 修订）：`backend_runtime_ensure` 与 `backend_runtime_stop` 不得阻塞 Tauri 主线程：两者必须是异步命令，把启动/退避/停止等待等阻塞工作放到 `spawn_blocking`，保持现有的重启中单飞锁、退出检查、活动后端拒绝停止与 `backend://runtime` 事件语义，错误文案不变。 UI 必须订阅 `backend://runtime`：收到非活动（池化）后端的 `exited` 事件时，清理该后端的失效连接、协议缓存、运行中会话标记与未决请求，不改动活动后端和其他后端；下次需要该后端时按需重新 `backend_runtime_ensure` 建立连接。活动后端的运行时变化仍由 `backend://changed` 驱动。
- **FR-035**（2026-12-28 修订）：Host 适配器事实表必须单点维护：后端预设到技能目标目录（项目/全局）、展示名、原生开关与 Library 投影目标的映射只由 Rust 一份表定义；`library.rs` 的投影目标与 `native_skills.rs` 的预设目录由该表派生或由测试断言一致；UI 不再硬编码后端展示名或目录副本（改为消费 Rust 导出的 targets/scope 数据，缺失时优雅回退）；公共路径/重解析点助手（symlink/junction 判定、普通文件判定、目录包含与根解析等）抽到共享模块供 `native_skills`/`native_apps`/`native_recipes`/`claude_agents` 复用，不得各模块复制；ADR 0010、兼容性事实表与 TECH 同步为 goose 预设技能 CRUD 已由 Host 管理（不再写“goose 继续原来源接口”）。Antigravity CLI 的原生技能目录为项目 `.agents/skills`、全局 `~/.gemini/config/skills`（以官方 skills 文档核对）；其 Library 投影目标暂不启用（projection 为空），原生技能页可管理其项目/全局技能目录。
- **FR-036**（2026-12-29 修订）：本机回环 ACP 桥的 WebSocket 握手除一次性票据授权外，必须校验请求 `Origin`：仅接受 Tauri WebView 源（`tauri://localhost`、`http://tauri.localhost`、`https://tauri.localhost`）与本机回环 http(s) 源（`localhost`、`127.0.0.1`、`[::1]`，可带端口）；存在其他 `Origin` 时返回 403；不带 `Origin` 的本机客户端仍按票据授权（票据缺失或错误返回 403）。
- **FR-037**（2026-12-29 修订）：非活动后端的运行时退出事件必须可观测且可恢复：`backend://runtime` 的 `exited` 事件到达后，UI 丢弃该后端的池化连接（不触碰活动后端与其他后端），清理其缓存/会话语义状态，后续委派唤醒或使用该后端时重新 ensure 并建立新连接；若该后端正被活动线程使用，则由 `backend://changed` 与现有重连逻辑处理。
- **FR-038**（2026-12-29 修订）：会话号归属必须按后端校验：打开一个会话（`openSession`）时，若该 `acpSessionId` 不在当前后端的会话列表里、却已在 `threads.json` 中绑定到另一个后端，司舵不得用当前后端的连接加载它，也不得为它创建当前后端的线程绑定；必须切换到登记该会话的后端并在该后端打开（切换失败时给出可见错误）。若该会话号也出现在当前后端的会话列表中（合法的同名会话），按当前后端处理。此规则防止把 goose 的数字会话号传给 Claude Code（`claude -p --resume` 要求 UUID 或标题）并留下错绑定的 `threads.json` 记录。
- **FR-034**（2026-12-28 修订）：OAuth 令牌与凭据清理必须可靠、可重试且不丢并发刷新：`mcp_registry_delete` 等删除条目路径必须先使注册表条目/授权失效，再清理凭据管理器中该条目的秘密字段与 OAuth 令牌；任何清理失败不得被静默吞掉，必须汇总为可读错误返回（重试幂等，成功项不重复失败），错误与日志不得含秘密；`clear_tokens` 逐项清理并返回失败列表。OAuth 刷新（异步 `refresh_for` 与阻塞 `refresh_blocking`）必须按 `(hostId, serverId)` 单飞：同一服务器并发刷新只发生一次网络请求，其余等待同一结果；刷新前记录旧刷新令牌，若存储已被其它并发刷新替换为新值则不再以旧值覆盖，直接采用/返回最新令牌。`token`/`refresh`/`expires_at` 的写入必须避免半更新（先写轮换后的 refresh，再写 token，最后写 expires_at；任一步失败不得留下“新 token + 旧 expires_at”被误判过期的状态或丢失旧刷新令牌）。清理失败后的待清理记录必须持久化（按 (hostId, serverId) 记录待清理字段与 OAuth 标记，落在宿主数据目录），应用重启后仍可恢复；新增显式重试命令 `mcp_pending_cleanup_retry` 逐项重试并汇总结果（成功即从持久记录移除，失败保留并返回可读错误）。本地 host 的 OAuth HTTP MCP 条目必须经宿主回环代理注入凭据：桥层把会话请求中的 MCP 服务器 URL 改写为宿主回环代理地址（随机不可猜路径、仅监听 127.0.0.1），不得把 bearer 令牌写入后端配置；代理按当前令牌注入 Authorization（过期前按现有单飞逻辑刷新），上游返回 401 时执行一次单飞刷新并重试同一请求一次（第二次 401 直接透传、不循环）；代理请求体支持 Content-Length 与 chunked、响应按流式透传。远端 host 的 OAuth 条目仍在桥层注入 Authorization（远端不可复用本机回环代理，无反应式 401 刷新）。
- **FR-033**（2026-12-28 修订，补充 FR-012）：技能以整个目录为投影单位：`.siduo/library/skills/<name>/` 下的 `SKILL.md`、普通附属文件与子目录都进入计划与 manifest（按 `<name>/<相对路径>` 逐文件记录哈希），复制投影逐文件写入/更新/撤销；计划摘要包含全部文件；复制时遇到符号链接、junction、重解析点或超数量/超大小/越出技能目录的条目时跳过该技能/文件并给出原因，不跟随链接写入根外；撤销只删除 manifest 中哈希仍匹配的文件并清理因此变空的目录，用户新增或修改的附属文件保留并计数；junction 创建失败回退复制时同样复制完整目录。
- **FR-003**：只配置内置后端、或 `MultiBackend` 关闭时，系统启动路径、sidecar 参数、进程列表、会话/工作区列表与现有行为一致；`backend_select` 的现有清空语义在单后端模式下保持。
- **FR-004**：所有待审批请求、结构化提问、错误、用量与注意力项必须携带 `backendId` 与线程标识；审批只能回传给发起请求的连接；停止线程只取消该会话，停止父线程默认级联停止其委派子线程。
- **FR-005**：能力判定、探针与 generation 必须按 `(backendId, generation)` 隔离；每个运行时实例必须有单调 `incarnation`/epoch，重连、重启后旧连接、旧探针与旧回执必须被 fencing 拒绝；功能门禁必须按后端握手声明与实际能力探测决定，不得按 `agentInfo.name` 硬编码；任何后端声明或探测到与 goose 扩展相同的方法时，对应入口必须可用。
- **FR-006**：某个外部后端启动失败、崩溃或断开时，只影响其运行时与该后端的线程并给出可见原因；不得自动启动或切回内置 sidecar，其他后端线程继续工作。
- **FR-007**：任何已确认并启用的后端在控制面拥有同等权利与义务：可作为委派父线程与子线程，可被授予 Library 资产与司舵 MCP，适用相同的审批、用量与错误归属规则；外部后端的保护差异（不继承 goose 工作区信任、命令策略、工具输出脱敏等补丁）必须在连接确认页与线程页 100% 可见地提示，明确哪些由司舵桥保障、哪些不保障。
- **FR-008**：添加后端页面或发现向导必须能自动发现本机已有的后端候选，并返回扁平候选列表（每项仅含本机探测元数据与状态），由 UI 按四组展示（已配置/本机已发现/需要依赖/未找到）；发现目录每项必须包含最低要求版本（不是已安装版本）与形态建议（结构化/终端托管/两者皆可），每项的核实信息必须为结构化字段（核实状态 `verified/user-installed/unverified` 与核实日期）；扫描只做无执行、无副作用的本地探测，不启动候选进程、不读取认证或配置文件内容、不访问网络、不写 `backends.json`。
- **FR-009**：`MultiBackend` 开启且本设备从未展示过发现向导时，首次启动必须先做一次只读探测：存在可新增候选（未配置且依赖齐备）才以模态向导呈现；没有可新增候选（全部已配置、依赖缺失或未找到）时静默记录“已展示”，不弹出向导；探测失败不弹出不记录，保留下次启动重试。本次启动若已弹出首次运行设置（provider 配置引导），发现向导顺延到下次启动，不再紧随其后弹出。用户跳过、点击关闭或直接关闭窗口的任一种方式都必须记录版本化“已展示”状态，此后重启与升级版本都不再自动弹出（新增候选只在设置页提示）；设置 → 后端必须能手动重开同一向导，手动重开关闭时不改变该状态；检测步必须按“已配置 / 可新增 / 需要依赖 / 未找到”分组给出摘要而非只给候选总数；无可新增候选时检测步提供直接关闭的终态，不进入空的选择步；向导关闭或跳过不得启动进程或修改配置。
- **FR-010**：发现向导必须按“检测 → 选择 → 确认 → 完成”四步工作：检测步逐行显示候选状态与进度并设置单项超时；选择步按固定分组展示并支持勾选/禁用/空态，同时显示形态建议、最低要求版本与登录提示；确认步对每个勾选后端逐卡展示可执行路径、参数、工作目录、认证、最低要求版本、形态建议与风险提示，用户确认后才写入 profile 与 `trusted_hash`，失败卡片可重试或跳过；完成步展示摘要、允许选择默认后端，并提供显式的“测试连接（会启动程序，需确认）”与“查看登录/安装指引”动作，不自动安装或登录。
- **FR-011**：MCP 配置必须以每个 host（本机或远端 profile）一份集中注册表管理，并按后端与工作区稀疏开关分发：外部/远程后端默认不收到任何条目，只收到逐条勾选并确认过的授予；内置后端在迁移时把本机注册表中的现有本地条目自动授予 `bundled`（等价保留现有继承行为，可显式撤销）；除该迁移自动授予外，任何后端未授予条目不得出现在请求中；授予需展示命令/URL/参数摘要并记录确认哈希（覆盖 host、backend、服务器标识、命令参数、URL、header 名称等非秘密目标；不含秘密值，秘密轮换不触发重新确认），目标变化需重新确认；支持从各 agent 原生配置（Claude `~/.claude.json`、Codex `config.toml`、仓库 `.mcp.json`/`.cursor/mcp.json`）由用户显式操作扫描并合并展示，仓库来源受工作区信任门禁约束、默认标记不可信且摘要脱敏，所有外部文件读取有大小上限，Copy/Move 前备份被改文件且只改确认条目；需要 OAuth 的 HTTP MCP 由司舵在系统浏览器完成一次授权（仅本机随机回环端口回调，校验 `state` 与 PKCE，必要时动态客户端注册；服务器不允许回环回调时允许用户粘贴回调地址），令牌存 Windows 凭据管理器并自动刷新，长会话过期时优先刷新否则提示重新授权，按授予在桥内注入 Authorization header，撤销即删除令牌并让新会话不再携带；凭据必须绑定 `hostId`：本机秘密与 OAuth 令牌不得注入远端 host 的请求，远端 host 需要凭据时必须用户显式确认“发送到该 host”或在远端持有凭据；含秘密的 `env`/header 值只存 Windows 凭据管理器，UI 只发送 `${secret:<name>}` 引用，由 Rust 桥在转发 `session/new`/`session/load` 前解析为真实值，私密值不得写入 WebView、日志、grant 文件或任何 agent 配置文件（注入后后端进程会在内存中收到令牌，确认页必须说明这一点）；未授予条目不得出现在任何请求中；注册表必须给出每项状态诊断（需登录、命令未找到、无法连接、启动错误）；现有 localStorage 中的本地 MCP 配置必须可一次性迁移到本机 host 注册表并保留回滚副本。 OAuth 令牌与目标绑定修订（2027-01-01，对齐同一审计 P1-3）：授权得到的 access/refresh 令牌必须与条目目标指纹（`hostId`、`serverId`、`transport`、`url`）一并持久化，桥层与宿主回环代理取令牌前必须校验该指纹与当前条目一致，不一致按需重新授权而不是外发；条目 `url`/`transport`/`oauth` 变化时该目标的令牌立即失效（状态回写「需重新登录」）并作废对应回环代理目标，旧代理地址此后不得命中当前令牌，也不得把当前令牌转发到旧目标或新目标；每个 `(hostId, serverId)` 在代理表中只保留一个目标。
- **FR-012**：司舵 Library 必须能把规范技能投影到各后端原生发现目录并维护 manifest；投影默认只复制，链接（`Will link`）是默认关闭的可选项，在 Windows 上使用目录 junction 并在不可用时回退复制，司舵创建的链接必须记录在 manifest 并接受 containment 校验；投影到仓库目录受工作区信任门禁约束；共享根与各后端原生目录的覆盖关系必须先记录在 `docs/compatibility/acp-backends.md` 事实基线，未核实目录不得启用；投影更新必须先生成可审阅计划（每个目标标注 No change / Will update / Will link / Left alone 及原因，并给出计划摘要），写前复核目标自计划后未被改动，否则该项中止并报告；替换前备份到专门备份目录；只删除自己创建且未被改动的文件/文件夹，遇到用户自有同名文件、已修改副本或不是司舵创建的文件夹不覆盖、不删除并提示冲突或 Left alone；“未改动副本”的判定必须严格（仅含司舵写入的文件且哈希与已发布版本一致）；资产绑定必须带 host 与可选 sparse 工作区维度，复制到远端只带结构不带秘密；资产矩阵必须按“技能 × 后端”展示来源与状态；关闭某后端技能时优先使用该后端原生开关，没有原生开关的只从司舵菜单隐藏并如实标注。
- **FR-013**：系统必须提供一个本机司舵 MCP server；任何后端（含内置 goose）默认都不注入，仅在资产页显式授予后注入并交付本机 MCP 条目，且每个注入条目绑定 `(backendId, runtime incarnation)` 的短期令牌；调用者只能访问自身线程子树（沿 `parentThreadId`），跨后端 `thread_read`/`thread_send`/`thread_interrupt` 需单独显式授予或逐次用户确认，未授权线程不得出现在返回中；`runtime_ensure` 与注入必须校验 `trusted_hash`；工具面至少包含 `list_backends`、`orchestrator_capabilities`、`delegate_task`、`task_status`、`task_cancel`、`task_ask`、`task_gate_create`、`task_gate_resolve`、`worker_done`、`thread_list`、`thread_read`、`thread_send`、`thread_interrupt` 与 `siduo_guide`；`list_backends` 与委派目标只包含已信任、启用且用户在资产页显式开启“允许被委派”（默认关闭）的后端及其声明的模型；系统必须按 FR-012 的投影与更新规则只向已授予司舵 MCP 的后端分发司舵能力 stub 技能（短 `SKILL.md` 只指向 `siduo_guide`）；权限审批只能由用户在 UI 回答，任何司舵 MCP 工具不得代答。 线程作用域与内置条目修订（2027-01-01，对齐 [`2026-12-30-mcp-server-audit.md`](../../audit/2026-12-30-mcp-server-audit.md) P1-1/P1-2）：注入的调用者令牌必须绑定线程作用域——`session/new` 由客户端 `_meta.siduo.threadId` 指明预分配线程，`session/load`/`session/resume` 的线程身份以 Rust `threads.json` 按 `sessionId`（含 `backendId`、`hostId`）反查为准、不信任渲染端自报；解析不出合法线程作用域时该次注入 fail-closed（不注入、不发放令牌），无作用域的调用者令牌请求任何工具一律被拒，`task_status` 与协调者判定的「无作用域」分支只允许主票据（`backend_id = "master"`）通过，不得再出现「`thread_id = None` 即全权限」；内置司舵 MCP 条目由系统自动供给为 `local`/`siduo`（`source = builtin`、`transport = http`、`url = http://127.0.0.1/mcp`），在资产页固定展示并只保留授权开关（不可编辑、不可删除、不可单条诊断），`siduo` 为保留 ID：非内置条目不得占用该 ID 或声明 `source = builtin`，内置条目目标不可被改写；撤销授权后不再注入。
- **FR-014**：委派必须采用持久化任务模型：Task（状态至少 `pending/ready/dispatched/completed/failed/canceled/rejected/waiting_input/waiting_auth/blocked`；每个 Task 带 `contextId`（缺省为父线程 id 或 taskId）、`referenceTaskIds[]` 与单调 `revision`；首期不含 Run 实体与依赖 DAG，后续再议）、Dispatch（一次尝试，带幂等键，完成权威来自当前 dispatch，完成回报必须同时携带 `taskId` 与 `dispatchId`，陈旧或重复回报被拒绝）、Message/决策门（`task_ask` 提问与 gate 阻塞/决议，首个决议为准，冲突答案报 `answer_conflict`；`task_ask` 默认投递父线程，父线程不活跃或策略要求人工时在司舵 UI 显示待答卡片；权限审批永远不经过司舵 MCP 代答）；worker 完成必须调用 `worker_done` 给出明确 `outcome`（`succeeded` 只表示完成，不表示结果正确；`failed` 表示无法完成）；回合结束仍未收到 `worker_done` 时该 Dispatch 记失败（`missing_worker_done`），进程状态为 `unverifiable`（含 `lost` 停止原因）时不判失败而标记 `blocked` 等待重试或人工；连续失败达到默认 3 次必须熔断为可见状态；`delegate_task` 在目标后端创建独立委派子线程并保留原生历史，委派子线程 id 必须唯一：调用方传入的 `childThreadId` 若与任何已有线程冲突必须拒绝且不得修改该线程的任何字段（含 `parentThreadId`/`backendId`/`workspace`/`workspaceScope`/`hostId`/`permissionMode`/`isolation`/`acpSessionId`），委托创建的子线程写入必须为 insert-only（禁止覆盖已有线程身份字段）；子线程创建失败或任务落盘失败时不得留下孤儿线程；默认异步返回（立即返回 `taskId`/`dispatchId`），完成后先持久化再投递：父线程空闲时由司舵合成一条 system 包装的 `session/prompt` 唤醒，忙碌时排队到回合结束，父线程删除或归档时只保留可查询结果；同步模式必须带等待预算（默认不超过 30 秒），超时返回 pending 并继续后台运行；启动回执必须区分 `requested` 与 `effective`；子线程权限不得宽于父线程，审批冒泡到父线程并带子线程名；子线程对用户只读；子线程数量、深度与并发有默认上限（8 / 2 / 4）且可配置。任务状态语义（2026-12-28 修订，借鉴 a2aproject/A2A）：终态为 `completed / failed / canceled / rejected`，进入后不可重启、不可改写、不可再派发；`waiting_input / waiting_auth` 为中断态；`blocked`（`circuit_open` / `unverifiable`）是可恢复等待态，不是终态；`mark_ready` 只接受 `pending / waiting_input / waiting_auth / blocked`；需要继续会细化时必须新建 task，沿用同一 `contextId` 并写入 `referenceTaskIds`（可由 `delegate_task` 的 `contextId` / `referenceTaskIds` 参数传入），不得重启旧 task；`task_cancel` 把任务置为终态 `canceled`，已终态任务再次取消返回错误。 委派子线程隔离（2026-12-29 修订）：`delegate_task` 支持可选 `isolation`（`worktree` / `shared`）。本地受信任 git 仓库的默认委派必须为每个子线程创建独立 worktree（`workspace` 指向 `<父工作区>/.worktrees/<名称>`，`isolation` 记录该 worktree 路径），不覆盖父线程工作区；非 git 工作区或远端 host 的默认委派回退到父线程工作区并记录 shared；显式 `isolation: worktree` 在工作区不是 git 仓库时必须报错而非静默共享；工作区未信任或 worktree 创建失败必须 fail-closed 返回错误，且不得留下线程/任务/工作树孤儿；显式 `isolation: shared` 始终使用父线程工作区。
- **FR-015**：跨后端接力必须由用户显式触发：展示从司舵 transcript 生成的预算裁剪可移植种子预览，在目标后端新建线程后标注“有损”与来源线程并保留源线程；任何错误、断开、配额耗尽或超时都不得自动触发接力或自动切回内置。
- **FR-016**：新建线程时必须支持多选多个后端并行扇出：每个后端生成自己的线程并默认各自独立的 worktree 隔离（只有用户显式选择时才共享同一工作区），各自使用所选后端与模型，互不影响。并行扇出隔离修订（2026-12-29）：当活动工作区不是 git 仓库或无法使用 worktree（git 不可用/远程工作区）时，默认并行扇出不得因无法创建工作树而报错中止，必须回退为所有并行线程共享同一工作区，并在界面明确提示未能使用独立 worktree 及并发修改风险；工作区为 git 仓库时仍默认各自独立 worktree。并行扇出视图修订（2026-12-29）：并行扇出不切换当前连接；发送后若当前后端在所选后端内，当前视图必须切到当前后端的并行线程（清空上一会话的转录），该线程的流式回复必须可见；当前后端未被选中时不把视图指向其他后端的会话（保持原视图），提示文案须说明可用输入框「后端」下拉切换查看其他后端的线程。
- **FR-017**：Rust 桥必须对每个后端的 ACP 转发提供方法级审计记录（仅 `backendId`、方法名与时间，不含参数与秘密），并对 `session/new`/`session/load` 中的秘密引用与 OAuth 授权注入做解析；解析或授权失败必须拒绝请求并给出可见错误，不得放行原始引用或占位符，也不得记录秘密值。 方法级审计统计的持久化必须避免在全局统计锁内做磁盘 I/O：统计锁内只更新计数并取快照，释放后再按独立持久化锁串行写入，较旧的快照不得覆盖较新的计数；并发记录后持久化的方法计数总和必须等于全部记录数且不回退。
- **FR-018**：系统必须支持 terminal-backed 后端适配器：在没有结构化 ACP 实现时，由 Rust 在受管 PTY 中启动用户确认的 CLI agent，并提供清洗后的对话转录与**可见的原始终端视图**；CLI 的权限/交互提示由用户在该终端视图直接回答，不得假装结构化审批；能力层级必须区分为“结构化（ACP）> 终端托管”，界面必须如实标注终端托管不支持的能力（审批卡、能力探测、工具卡等）；必须支持同一后端会话在结构化对话与终端之间“继续”（复制对话到新会话，原会话保留，裁剪历史并标注有损；仅在目标后端与宿主支持原生续接或可导入时可用，不支持禁用并说明）；适配器必须受 NFR-002 生命周期与特性开关 `TerminalBackend` 控制，默认关闭。
- **FR-019**：系统必须按后端汇总来自 ACP `usage_update` 与自定义用量通知的 token 与成本到现有用量视图，并提供方法级审计统计的查看（不含参数与秘密）；缺少数据的后端必须显示不可用，不得估算为真实用量。
- **FR-039**（2026-12-31 修订）：保护矩阵必须按「四类后端 × 三层（语义 / 进程 / 事后）」展示可达深度（完整 / 部分 / 仅事后兜底 / 未拦截 / 不可用 / 未探测），数据源为 `tool-governance-gateway` 的矩阵且每格取值来自该后端最近一次能力探测，不得由后端类型推导兜底；外部与终端托管后端的保护提示必须写明「哪些由司舵桥裁决、哪些取决于后端是否请求审批或支持 hooks、哪些不保障」，不得使用「不继承补丁」这类单一结论代替逐层说明，也不得把仅事后兜底呈现为已拦截。
- **FR-040**（2026-12-31 修订）：跨后端治理审计必须可查看：决策级事件（`ruleId`、`intentHash`、`tier`、`outcome`）与既有方法级审计、用量视图在同一入口呈现（只含规则 ID 与哈希，不含命令原文、参数与秘密）；保护报告导出入口见 `tool-governance-gateway` FR-013，本规格不新增第二个导出入口。
- **FR-041**（2026-12-31 修订）：线程创建与恢复时的 provider / 模型下发必须绑定到该线程所属后端：每次 `session/new`、`session/load`、`session/resume` 只能使用该后端 `configOptions` 里列出的 provider 与模型值，默认 provider / 模型（`siduo-*` 私有 id 与带显示后缀的模型 id 同）不得跨后端泄漏（语义与验收见 [`external-backend` FR-021 / AC-022](../external-backend/PRODUCT.md)）。
- **NFR-001**：安全边界只能收紧不能放宽：密钥与 OAuth 令牌只进 Windows 凭据管理器；token、env 值、HTTP header 秘密、OAuth 令牌与配置文件内容不得进入 WebView、localStorage、`backends.json`、grant/registry/manifest 文件、agent 配置文件、日志或会话记录；凭据绑定 `hostId`，本机秘密与令牌默认不离开本机，注入远端 host 必须单独显式确认；外部/远程后端只收到显式授予的 MCP 与司舵 MCP；Library 投影与所有路径参数必须做工作区/家目录 containment，拒绝 `..` 穿越与符号链接逃逸（司舵自建链接需在 manifest 登记并校验）；本地路径只在本机界面显示；外部文件读取有大小上限。
- **NFR-002**：每个司舵拥有的外部子进程必须放入 Job Object，同一 profile 最多一个活动子进程；进程存续必须区分 `live`、`unverifiable`、`exited` 三态，只有拿到退出证据才算 `exited`，超时、静默或连接中断不得当作退出证明；停止失败必须返回可见的 `stop_unknown` 错误，不得伪报成功；运行时停止、切换或退出后残留子进程数为 0；委派/唤醒消息必须先持久化后唤醒且重启后只重放一次，不得重复投递；发现阶段不得启动候选进程（测试连接仅在用户确认后）；命令以参数数组启动，禁止 shell 拼接，拒绝控制字符。
- **NFR-003**：发现、向导与外部运行时启动不得阻塞窗口创建或延迟内置 sidecar 原有启动路径；单个候选探测超时为 5 秒并在超时内返回；扫描期间窗口保持可交互。
- **NFR-004**：只支持 Windows x64，不引入跨平台分支；可执行路径与参数以数组传递，不经过 shell。
- **NFR-005**：所有新增用户可见文案走 `ui/src/i18n.ts` 的 `t()` 且中英文成对；向导与资产页面满足键盘可达、焦点陷阱与恢复、`aria-live` 播报与主题变量，不硬编码颜色。
- **NFR-006**：差异化推荐能力 `MultiBackend`、`SharedLibrary`（及作为其前置的 `ExternalBackend`）在用户未显式设置时默认开启，使多后端与共享资产在默认路径可见（2026-12-24 修订，见 `differentiation-visibility`）；`SiduoMcp`、`TerminalBackend` 保持默认关闭。任一开关关闭后恢复上一阶段行为且不删除已有配置、线程与资产；关闭状态下内置后端的启动参数与既有设置不得改变。
- **NFR-007**：单后端体验不得退化：同模型同网络条件下提示延迟相对改造前增幅不超过 20%，现有 UI、Rust 与 e2e 回归用例全部通过。
- **NFR-008**：线程索引、grant、MCP 注册表、编排状态、资产绑定与 manifest 等持久化数据必须带 host 与工作区维度（稀疏存储）、使用版本化格式并设大小上限，经单写者锁或等价串行化写入并原子替换（临时文件 + 重命名），读取损坏文件不崩溃且按既有策略备份或降级；复制资产到远端不携带秘密；不同后端与不同 host 的会话与工作区命名空间不得串号。

## 验收标准

- **AC-029**（FR-021）：点击「选择目录…」后无论是否选择目录，调用都返回并解除禁用；取消时工作区保持不变且无错误。
- **AC-030**（FR-022）：初始只有内置后端时，在设置或向导中确认新增外部后端（当前连接仍为内置）后，「并行扇出后端」浮层立即列出新增后端且不产生 `backend_select`；改名、删除或设为默认后，输入框候选/默认值同步更新；`backend_set_default` 发出 `backend://changed` 但当前连接与线程不被重置。
- **AC-031**（FR-023）：保存一个 Task 后 `orchestration_list` 带 `revision`；再次修改同一任务后 `orchestration_changes(旧 revision)` 只返回变化实体且不带未变任务；传入过期 revision 时返回 `reset: true` 与全量；合并后的任务列表与 `orchestration_list` 逐项一致。 reset 载荷带 `prunedAtRevision`，客户端 reset 后本地 `prunedAtRevision` 更新为该值，后续增量请求不再因旧游标反复 reset；gate 数量超过上限时被裁剪（最旧已解决优先），未解决门尽量保留，裁剪后旧 `since` 的增量请求返回 reset；裁剪后引用本次被删任务或派发的消息与引用本次被删任务的决策门不再出现在快照或增量中，且 `prunedAtRevision` 随之推进。
- **AC-032**（FR-014）：已完成/失败/取消/拒绝的任务不可再 mark_ready 或派发；取消任务得到终态 `canceled` 且再次取消报错；`blocked` 任务可重新 ready 或取消；waiting_input/waiting_auth 可按中断态恢复；新细化任务携带 `contextId` 与 `referenceTaskIds` 且旧任务保持不变。
- **AC-033**（FR-024）：同一已授权 server 名称被请求改成不同 `command`/`args`/`cwd`/`url` 或新增未声明的 `env`/header 字段时，桥拒绝该请求且不注入凭据（OAuth 同源）；`session/resume` 携带 `${secret:...}` 被解析为真实值并注入、OAuth 条目同样注入；同名重复条目解析被拒并报错。
- **AC-034**（FR-025）：对已终态任务 `mark_ready`、重复幂等键等失败调用不修改 `orchestration.json`（含 `revision`），成功调用才递增；`orchestration_changes` 的 revision 单调不受失败调用影响。
- **AC-035**（FR-026）：worker 调 `task_ask` / gate 后，用户或协调者首次回答/决议会产生一条 `parentThreadId` 为 worker 线程的 `pending` wake，重复相同答案不产生第二条，冲突答案报 `answer_conflict`；`task_status` 返回该任务的 `messages` 与 `gates`（含答案/决议）；未授权线程查询仍被拒。
- **AC-036**（FR-027）：`worker_done` 成功后同时存在 completed/failed 状态与一条 `wake-<taskId>-<dispatchId>` 消息（`delivery` 为 prompt/queued 时）；同一 dispatch 重复 `worker_done` 返回 `replayed: true`、既有状态与既有 `wakePrompt`，不新增第二条唤醒；不同 `outcome` 重放仍返回首次结果；用单测锁定完成与唤醒在同一次编排写入内完成。 `failed` 的 `worker_done` 同样保留 `result` 文本（`task.result` 与唤醒正文可见），重复回报仍返回首次结果。
- **AC-037**（FR-028）：`tools/list` 返回 14 个工具，每个带非空描述和 `inputSchema.type=="object"`，有参数工具声明全部参数与 `required`，无参工具 `properties` 为空；业务失败（如未授权/校验失败）返回 `result.isError==true` 且无 JSON-RPC error；`initialize` 对受支持版本回显、对未知版本回最新；无 `id` 通知返回 HTTP 202 空 body；`GET /mcp` 405 且带 `Allow: POST`；未知方法 `-32601`；畸形 JSON `-32700`；`ping` 返回 `{}`。
- **AC-038**（FR-029）：父线程已有 N 个非终态子任务时第 N+1 个委派在锁内被拒（并发调用同样），失败不落盘、不推进 revision；子任务完成/取消后槽位释放；`dispatched` 并发数独立于子任务总数校验；深度超限仍被拒。
- **AC-039**（FR-030）：claim 后租约内重复 claim 返回空；租约过期后可重领且 attempts+1，超过最大尝试失败；终态后 ack(`pending`) 返回空且状态不回退；dispatch 的 delivered ack 位于 `conn.prompt` 接受之后（UI 测试断言顺序，prompt 失败不 delivered）；`task_cancel` 生成指向 worker 线程的 pending `thread_interrupt`，重复取消仍报错。 `claim_wake` 的父线程存在性判断在持有 `threads.json` 文件锁时读取（并发删除/新增线程时与已提交索引一致）。
- **AC-040**（FR-031）：两次读取得到相同的提示/门禁/子线程标题时第二次不触发 store 写入（值门控测试断言 setter 调用次数或状态引用不变）；内容变化时才写入；`mapDelegationAsks` 用含多个 message 与 dispatch 的夹具验证结果与线性查找一致；调度器轮询间隔 ≥10 秒且事件监听保留。
- **AC-041**（FR-032）：`backend_runtime_ensure`/`backend_runtime_stop` 为 async command（`#[tauri::command(async)]` 或 async fn）并通过 `spawn_blocking` 执行阻塞部分；现有后端运行时测试全绿，活动后端停止拒绝与重启中拒绝的错误不变。
- **AC-044**（FR-035）：Rust 预设事实表与 `VERIFIED_TARGETS` 投影目标/目录一致，覆盖每个预设的项目/全局目录；新增预设只改 Rust 表数据时导出 targets 自动包含且 UI 展示名/目录无需改代码（UI 测试断言消费导出数据而非 switch 硬编码）；路径助手单测覆盖 symlink/junction/Windows reparse 与越界拒绝，`native_skills`/`native_apps`/`native_recipes`/`claude_agents` 均调用共享助手；ADR 0010 与兼容性事实表无“goose 继续原来源接口”的过时表述。
- **AC-045**（FR-036）：桥接握手测试断言：Tauri 源与本机回环源（含端口）允许、其他来源（如 `https://evil.example`）返回 403、无 `Origin` 时票据正确仍可连接、票据错误仍返回 403。
- **AC-046**（FR-037）：对池化的非活动后端派发委派唤醒并断开其连接，`applyRuntimeEvent({backendId, liveness:"exited"})` 关闭其失效连接；再次向该后端派发唤醒时重新调用 `backend_runtime_ensure` 并建立新连接；活动后端收到事件时连接保持不受影响。
- **AC-047**（FR-038）：活动后端为 A、`threads.json` 中会话号 `X` 只绑定在后端 B 且 A 的会话列表不含 `X` 时，`openSession(X)` 调用 `backend_select(B)` 并在 B 上加载 `X`，A 上不发起加载、不创建 `backendId=A` 且 `acpSessionId=X` 的线程记录；若 A 的会话列表也包含 `X`，保持 A 不变并在 A 上加载；B 的会话列表包含 `X` 时同样不误判。
- **AC-050**（FR-041）：本机默认 provider / 模型为 `siduo-deepseek` / `deepseek-flash[1M]`，在后端 B 上新建或恢复线程时，发往 B 的请求里不出现这两个值；B 只上报自己的 provider 与模型时使用 B 的值；切回内置后仍按既有规则回放默认值。
- **AC-051**（FR-013）：`session/load`/`session/resume` 时渲染端即使不带 `_meta.siduo.threadId`，桥层也按 `sessionId` 从 `threads.json` 解析线程并签发带该 `threadId` 的调用者令牌，恢复后的会话里 `thread_list`/`thread_read`/`thread_send`/`thread_interrupt` 与 `task_status` 可用；解析不出线程时该请求不注入司舵条目；无作用域的绑定令牌请求任一工具均被拒；无作用域时 `task_status` 读不到他人顶层任务、`task_gate_create`/`task_gate_resolve`/`task_cancel` 只对主票据放行（`siduo_injection_requires_thread_scope_and_unscoped_caller_is_denied`；UI 侧 `connection.test.ts` 断言 `load`/`resume` 的第 4 参数写入 `_meta.siduo.threadId`、`reconnect.test.ts` 断言重连恢复传线程 ID）。
- **AC-052**（FR-013）：打开资产页（`mcp_registry_list`/`mcp_registry_overview`/`mcp_grants_list`/`mcp_grant_set`）即在 `local` host 补建唯一的内置 `siduo` 条目，重复调用不产生第二条；内置行显示「内置服务：由司舵注入（回环地址 + 短期令牌）」与指南版本/工具清单，只有授权开关，没有编辑/删除/检查状态按钮；保存 `serverId = "siduo"` 或 `source = "builtin"` 的非内置条目被拒（提示为保留标识），改写内置条目目标被拒；未授权时请求不含 `siduo` 条目，授权后 `session/new|load|resume` 带上该条目，撤销后不再出现（`builtin_siduo_entry_is_provisioned_once_and_reserved`、`McpRegistrySettings.test.tsx`）。
- **AC-053**（FR-011）：把 OAuth 条目 `url` 改到另一主机后，旧代理 URL 立即失效且不再命中当前令牌；令牌按目标指纹存储，`token_for_bridge_for_target` 只在指纹与当前条目一致时返回令牌（`bridge_token_for_target_requires_matching_oauth_target_hash`、`oauth_token_only_resolves_for_the_fingerprinted_target`）；改 `url`/`transport`/`oauth` 时撤销 grant 并清理令牌，清理失败落待清理记录且可 `mcp_pending_cleanup_retry`（`editing_oauth_target_clears_tokens_and_persists_failed_cleanup`）；换码成功后写令牌失败时回滚 token/refresh/expires_at 与目标哈希（`store_tokens_with_target_binds_target_and_rolls_back_on_failure`）；每个 `(hostId, serverId)` 只保留一个代理目标（`target_changes_replace_the_proxy_url_and_invalidate_drops_it`）。
- **AC-043**（FR-034）：删除条目时模拟某项秘密清理失败 → 命令返回可读错误且条目/授权已失效，重试清理成功；`clear_tokens` 某字段失败被返回；并发两次刷新只发一次 HTTP 请求（mock/本地端点计数），未持有最新 refresh 的旧刷新不覆盖新值；token 写入顺序与失败场景断言不会留下被误判过期的半更新状态；待清理记录持久化后模拟重启（清空进程内状态/重新加载记录）再调用 `mcp_pending_cleanup_retry` 可完成清理并移除记录，失败注入时记录保留且返回可读错误。 本地 OAuth MCP 条目的会话配置 URL 为宿主回环代理地址且不含 bearer 令牌；代理模拟上游首次 401 后触发刷新并以新令牌重试一次得到 200（不刷新时透传 401 且只尝试一次）；代理缺失 id 返回 404。
- **AC-042**（FR-033）：技能目录含 `SKILL.md`、`references/a.md`、`scripts/run.ps1` 时，复制投影将三个文件全部写入且 manifest 记录三项哈希；修改 `references/a.md` 后撤销保留该文件并计入 retained_modified，其余未改动文件被删除且空目录被清理；目录内出现符号链接/junction 或超限文件时被跳过或拒绝且不向根外写入；junction 不可用回退复制同样写入全部文件。
- **AC-001**（FR-001）：两个后端各开一个线程并行流式生成，输出与审批互不干扰；停止其中一个运行时或线程后，另一个继续正常完成；每运行时端口与票据不同。
- **AC-002**（FR-002）：新建线程可选择任一已确认后端；通过独立“设为默认后端”操作改为外部后端后新建线程默认使用它且当前线程状态不被清空；重启后线程索引恢复 `threadId → (backendId, acpSessionId, workspaceScope, hostId)` 且不串号。
- **AC-028**（FR-020）：在输入框下拉选择另一个后端后，`backend_select` 被调用、当前连接切到目标后端、其他后端线程的运行时保留；选择与当前相同的后端时不产生任何 `backend_select` / `backend_set_default` 调用；设置页“设为默认后端”只写盘、不产生 `backend_select`。
- **AC-003**（FR-003）：`MultiBackend` 关闭或仅配置内置后端时，启动日志与进程列表与改造前一致；切换后端的清空行为与会话列表与改造前一致。
- **AC-004**（FR-004）：两个后端同时发起审批与错误时，界面与通知均带后端与线程归属，批准只回到发起连接；停止父线程后其委派子线程全部停止。
- **AC-005**（FR-005）：递增后端 A 的 generation 或重启 A（incarnation 变化）后，旧连接与旧回执被 fencing 拒绝，B 的能力探针、门禁与线程不受影响；接入一个非 goose 但声明/探测到相同扩展方法的测试后端时，对应入口按能力出现而非按名称出现。
- **AC-006**（FR-006）：杀死外部后端子进程或断开其连接后，仅其运行时与该后端线程进入 `error` 并显示原因；不启动内置 sidecar、不切换默认后端，其他后端线程继续工作。
- **AC-007**（FR-007）：外部后端可作为委派父线程向另一后端委派，也可作为子线程被委派，并可被授予 Library 资产与司舵 MCP；其流程与内置 goose 的对应流程一致；连接确认页与线程页均显示其保护差异提示（明确“不继承 goose 补丁”），提示缺失用例数为 0。
- **AC-008**（FR-008）：打开后端页或向导触发 `backend_discover`，返回扁平候选列表并由 UI 按四组展示，每项含解析摘要、依赖、最低要求版本、形态建议、结构化核实状态与日期、认证提示；扫描期间进程启动数为 0、无网络访问、无 `backends.json` 写入；超时候选被单独标记且不阻塞其他候选。
- **AC-009**（FR-009）：`MultiBackend` 开启且本设备未展示过时：探测存在可新增候选则首次启动弹出向导，无可新增候选（例如全部已配置）则不弹出并写入已展示记录，探测失败则两者都不做、下次启动重试；检测步显示分组摘要；手动重开的向导在无可新增候选时检测步提供直接关闭的终态；跳过、点关闭或直接关窗后写入版本化已展示记录，重启与升级版本都不再自动弹出；设置 → 后端 → “运行发现向导”可重开同一向导，关闭后已展示记录不变；跳过不写 profile、不启动进程、不改默认后端。
- **AC-010**（FR-010）：在固定探测表下走完四步向导：检测进度与超时灰显正确；选择分组、计数、禁用态、空态、形态建议、最低要求版本与登录提示正确；确认卡片展示路径/参数/工作目录/认证/最低要求版本/形态建议/风险提示，确认后才写 profile 与 `trusted_hash`，失败卡片可重试或跳过，已确认卡片不可撤销；完成步摘要、默认后端选择与显式“测试连接/查看登录安装指引”动作生效且不自动安装或登录；键盘 `Tab`/`Enter`/`Esc` 与焦点管理可完成全流程。
- **AC-011**（FR-011）：MCP 注册表按 host 管理并支持对后端与稀疏工作区开关；从原生配置 Copy/Move 前生成备份且只改确认条目，仓库来源条目在未信任工作区不可导入且默认标记不可信，超大文件被拒绝并提示；需要 OAuth 的服务器按本机回环回调 + `state`/PKCE 授权一次后注入 header，令牌过期可刷新，服务器不支持回环回调时粘贴回调可用，撤销后新会话不再带令牌；本机凭据不注入远端 host 请求，远端需显式确认；授予含秘密条目后 `session/new` 含条目且秘密为真实值；除 bundled 的迁移自动授予外，未授予条目不出现在任何请求，显式撤销 bundled 条目后同样不再出现；WebView、localStorage、日志、`backends.json`/grant 文件与 agent 配置文件中扫描不到秘密明文或司舵授予的秘密值，`trusted_hash` 不含秘密值且秘密轮换不触发重新确认；旧 localStorage MCP 条目迁移后可在本机注册表看到且保留回滚副本；诊断状态正确。
- **AC-012**（FR-012）：投影与更新先给出计划与摘要；目标在计划后被修改时该项中止并报 Changed；替换前生成备份；仅“未改动副本”被更新；默认复制，开启链接时使用 junction/回退并在不可用时回退复制；投影到仓库目录在未信任工作区被拒；未在事实基线核实的目录不可启用；撤销只删除自己写入且未改动的文件/文件夹，用户自有/已修改文件与不是司舵创建的文件夹保留并提示冲突或 Left alone；矩阵正确显示来源与状态；无原生开关的后端被如实标注且仅从司舵菜单隐藏；复制绑定到远端不带秘密。
- **AC-013**（FR-013）：默认状态下任何后端都未收到司舵 MCP；授予后仅注入绑定 `(backendId, incarnation)` 的短期令牌，工具列表包含必需工具与 `siduo_guide`；调用者只能看到自身子树线程，未单独授予跨后端权限时跨后端读取/发送被拒绝且不泄露标题；stub 技能只投影给已授予司舵 MCP 的后端且内容指向当前版本指南；`list_backends` 与委派目标只含已信任、启用且开启“允许被委派”的后端；未授予的后端调用不到工具；权限审批无法通过任何司舵 MCP 工具代答。
- **AC-014**（FR-014）：父线程以默认异步调用 `delegate_task` 委托外部后端并立即拿到 taskId/dispatchId，子线程调用 `worker_done` 后结果持久化并在父线程空闲时经合成 `session/prompt` 唤醒/忙碌时排队/父线程已删时仅可查询；同步调用超过等待预算返回 pending 并继续运行；Task/Dispatch 状态按 `pending` → `ready` → `dispatched` → `completed|failed` 变化，陈旧或重复 `dispatchId` 的回报被拒绝；回合结束无 `worker_done` 记 `missing_worker_done` 失败，`unverifiable`（含 `lost`）标 `blocked`；连续 3 次失败触发熔断；`task_ask`/gate 首答为准、冲突报 `answer_conflict`；启动回执区分 `requested`/`effective`；权限宽于父线程被拒；子线程审批出现在父线程并带子线程名；超过上限被拒；调用方传入与已有线程冲突的 `childThreadId` 时委派被拒绝且原线程各字段不变、无新增任务/派发；同一 `childThreadId` 并发委派至多一个成功；重复 id 的 insert-only 子线程写入报错；默认委派在受信任 git 工作区为子线程创建独立 worktree（不同子线程路径不同、父线程工作区不变），非 git 工作区默认回退 shared，显式 worktree 在非 git 工作区报错且不落库，未受信任 git 工作区默认委派被拒且无线程/任务，显式 shared 不创建 worktree。且原线程不变；任务创建失败不残留子线程；停止父线程后子线程与子进程无残留。
- **AC-015**（FR-015）：接力必须经过预览与用户确认；新线程标注有损与来源线程，源线程保留；断开、报错、配额耗尽场景下均无自动接力或自动降级到内置后端。
- **AC-016**（FR-016）：新线程多选两个后端发送同一提示，默认生成两条线程并各自拥有独立 worktree（工作目录不同且互不覆盖）；显式选择共享工作区时两条线程共享同一工作区并给出并发修改提示；非 git 工作区（或 worktree 不可用）的默认并行扇出不报错，生成两条共享同一工作区的线程并提示回退原因与并发修改风险，且不调用 `workspace_git_worktree_create`；并行扇出不调用 `backend_select`；当前后端在所选后端内时，发送后当前会话属于当前后端的并行线程（转录已清空且回复流式进入当前视图）；提示包含切换后端查看其他线程的说明。
- **AC-017**（FR-017）：每个后端的审计记录只含 `backendId`、方法名与时间，不含参数与秘密；秘密引用或 OAuth 注入解析失败时 `session/new` 被拒绝并显示错误，原始 `${secret:…}` 文本或占位符未被转发，错误日志不含令牌值。 并发多线程（8×25 次）写同一后端的持久化审计后，重新加载的计数总和等于全部记录数（200）；单条记录路径在统计锁外完成磁盘写入。
- **AC-018**（NFR-001）：投影与路径参数拒绝 `..` 穿越与符号链接逃逸，司舵自建链接经 manifest 校验；扫描产物与日志、localStorage、UI 状态、grant 文件、agent 配置文件中不含 token、env 值、OAuth 令牌或配置文件内容；本地路径只在本机界面显示；外部文件读取超限时拒绝并提示。
- **AC-019**（NFR-002）：进程存续按 `live`/`unverifiable`/`exited` 三态报告，模拟静默、超时与连接中断不被判为 `exited`；停止无法证明退出时返回可见 `stop_unknown` 而不是成功；委派消息先持久化后唤醒且重启后只重放一次；运行时停止、切换、退出后残留子进程数为 0；同一 profile 不允许第二个子进程；发现阶段不产生候选子进程；命令以参数数组启动且拒绝控制字符。
- **AC-020**（NFR-003）：一个候选模拟 5 秒超时时，窗口保持可交互且总扫描受单项超时约束；向导与运行时启动不阻塞窗口创建，内置 sidecar 原有启动路径不被延迟。
- **AC-021**（NFR-004）：代码不含非 Windows x64 分支；带空格与引号的可执行路径与参数以数组传递、不经过 shell。
- **AC-022**（NFR-005）：`i18n.test.ts` 通过且新增文案中英文成对；向导对话框具备焦点陷阱、键盘操作与 `aria-live` 播报断言；样式只使用主题变量。
- **AC-023**（NFR-006）：全新安装未设置开关时 `MultiBackend`、`SharedLibrary`、`ExternalBackend` 为开启；`SiduoMcp`、`TerminalBackend` 默认关闭；显式关闭任一开关后回到对应旧视图且不删除已有配置、线程与资产；关闭状态下内置后端的启动参数与设置不变；版本 1 的功能开关存储升级到版本 2 时三个推荐开关迁移为开启，版本 2 的显式关闭保持关闭。
- **AC-024**（NFR-007）：同模型同网络条件下单后端提示延迟相对改造前增幅不超过 20%；单后端 UI、Rust 与 e2e 回归用例全部通过。
- **AC-025**（NFR-008）：两个后端存在同名会话与同名工作区、以及同一后端在本地与远端 host 上时列表与状态不串号；复制资产到远端不含秘密；线程索引、grant、注册表、编排状态、绑定与 manifest 使用版本化格式并有大小上限；并发读写经串行化与原子替换，读取损坏文件不崩溃且按既有策略备份或降级。
- **AC-026**（FR-018）：terminal-backed 适配器在受管 PTY 中启动已确认的 CLI agent，进程受 Job Object 生命周期管理；界面提供可见原始终端视图，CLI 权限/交互提示由用户在该视图回答；界面如实标注不支持的结构化能力（审批卡、能力探测、工具卡）；“在终端/对话中继续”在支持的后端上复制对话到新会话并标注有损、原会话不变，不支持时禁用并说明；`TerminalBackend` 关闭时入口隐藏。
- **AC-027**（FR-019）：两个后端各自上报 `usage_update` 后，跨后端用量视图按后端汇总的 token/成本与各后端上报总计一致；缺少 `usage_update` 的后端显示“无用量数据”而不是估算值；方法级审计统计只含方法名与计数，不含参数与秘密。
- **AC-048**（FR-039）：内置、外部 stdio、远端与终端托管四类后端在矩阵中逐层显示；外部后端显示「语义层取决于是否请求审批/支持 hooks」、终端托管显示「语义层不可用、仅事后兜底」、远端显示「仅审批裁决与审计」；新增后端在首次探测完成前显示「未探测」；在界面与文档中检索「不继承补丁」作为唯一结论的表述为 0；连接确认页与线程页的提示与矩阵逐格一致。
- **AC-049**（FR-040）：同一批跨后端决策在治理审计视图中可按后端与规则 ID 过滤，展示 `ruleId`/`intentHash`/`tier`/`outcome`；视图与导出内容扫描不到命令原文、参数与秘密；不存在第二个报告导出入口。

## 成功标准

- **SC-001**：双后端并行与归属相关 e2e 用例通过率 100%，审批归属错配数为 0。
- **SC-002**：单候选 5 秒超时条件下，本机发现扫描 p95 ≤ 5 秒，扫描期间进程启动数为 0。
- **SC-003**：秘密扫描（WebView、localStorage、日志、`backends.json`、grant/registry/manifest 文件、agent 配置文件）中明文泄漏数为 0。
- **SC-004**：技能投影撤销后残留文件数为 0，用户自有文件被覆盖数为 0；计划被改动后仍写入目标的情况数为 0。
- **SC-005**：委派、接力与并行扇出 e2e 通过率 100%，退出后残留子进程数为 0。
- **SC-006**：单后端回归测试通过率 100%，提示延迟增幅 ≤ 20%。
- **SC-007**：向导键盘路径与 i18n 检查通过率 100%；首次启动与设置重开两条入口经人工走查确认 `[非构建型]`。
- **SC-008**：存续三态与终端托管相关 e2e 通过率 100%，把超时/静默误判为 `exited` 的用例数为 0。
- **SC-009**：司舵 MCP 越权访问用例拒绝率 100%，未授权跨后端线程读取数为 0；跨后端用量汇总与各后端 `usage_update` 总计一致率 100%。

## 不变量

- 同一线程只能绑定一个后端；任何时刻同一后端配置最多一个活动子进程；一个后端的失败永远不得自动启动或切换到内置 sidecar。
- 密钥与 OAuth 令牌只进 Windows 凭据管理器；token、env 值、HTTP header 秘密、OAuth 令牌不得进入 WebView 状态、localStorage、`backends.json`、grant/registry/manifest 文件、agent 配置文件、日志或会话记录；凭据绑定 host，本机秘密默认不离开本机。
- 外部/远程后端只能收到用户显式确认的 MCP 条目与司舵 MCP 授权；本地 MCP 命令、env、headers 与路径默认不离开本机；OAuth 令牌由 Rust 持有并按授予注入，不写入任何 agent 配置文件（注入后后端进程内存中持有令牌，必须在确认页说明）。
- 司舵 MCP 的调用者令牌永远绑定线程作用域：缺失作用域即拒绝（不注入、不放行），不存在「无作用域 = 全权限」的隐式通配；OAuth 令牌永远绑定其授权目标，目标变化即失效。
- 委派子线程权限不得宽于父线程；委派目标只能是已信任、启用且显式允许被委派的后端配置及该后端声明的模型；完成归属只认当前 dispatch 与匹配的 `taskId + dispatchId`，陈旧或重复回报不得改变状态；权限审批永远由用户在 UI 回答。
- Library 投影只写 manifest 记录的文件、只删自己创建且未被改动的文件/文件夹，不覆盖用户文件，不删除不是司舵创建的文件夹，不携带秘密；更新必须执行与计划摘要一致的已审阅计划并在目标变化时中止；未核实目录不得启用。
- 跨后端与跨 host 的数据流动（MCP 授予、技能投影、委派任务、接力种子）必须显式且用户可见；复制到远端不带秘密；接力永不自动触发。
- 所有已确认后端在控制面权利对等，功能门禁按能力而非 agent 名称；安全差异必须如实展示，不得声称外部后端继承 goose 补丁；终端托管后端必须如实标注能力降级。
- 保护矩阵按后端 × 三层呈现；同一后端在不同层的深度可以不同，任何位置不得用单一结论（如「不保障」「已治理」）代替逐层事实。
- 进程存续只有在拿到退出证据时才是 `exited`；超时、静默或断连不得当作退出证明；停止无法证明结果时必须返回可见错误。
- 发现与向导只做无执行探测，不启动候选进程、不读认证内容、不自动写配置；保存 profile 仍必须经过命令确认与 `trusted_hash`；测试连接与登录/安装指引必须由用户显式触发；自动向导每台设备只自动展示一次。
- 单后端用户与 `MultiBackend` 关闭时，现有启动路径、设置与性能不退化。
- 任务终态（completed / failed / canceled / rejected）不可重启、不可改写；需要继续或细化必须在同一 `contextId` 下新建 task 并填写 `referenceTaskIds`；取消产生终态 `canceled`；`blocked` 仅表示可恢复的等待（熔断/不可验证），不具备终态含义。

## 假设

- 目标外部智能体实现 ACP 协议 v1，至少支持 `initialize`、`session/new`、`session/load`、`session/prompt`、`session/cancel` 与权限请求；没有 ACP 实现的 CLI agent 只能以终端托管形态接入，输出解析与历史导入是有损的，交互提示依赖可见终端。
- 外部后端的安装、登录与认证由用户自行管理；司舵不打包、不自动安装或自动登录它们；OAuth MCP 服务器的授权优先支持本机回环回调，不允许回环回调时由用户粘贴回调地址；令牌注入后后端进程会在内存中收到它，司舵无法保证适配器不持久化。
- 首次发现目录以 Goose、Claude Code、Codex、Gemini CLI 为基础，并纳入 2026-12-28 依官方 ACP 文档核对的用户自装型国内 CLI（Kimi Code CLI、Qwen Code、Qoder CLI、CodeBuddy Code）；其余适配器及其最低版本、形态建议先核实再纳入；最低版本是目录要求，已安装版本在用户确认后的测试连接中核实。
- 技能投影目标目录遵循各后端公开的发现约定（共享根 `.agents/skills` 与各后端自有目录）；未在 `docs/compatibility/acp-backends.md` 核实的目录不启用。
- 目标平台 Windows x64；不做跨平台分支；目录链接通过 junction 实现并在不可用时回退复制。
- 用户理解外部后端以当前用户权限运行，且不继承司舵的 goose 补丁行为。

## 修订记录

- 非目标按 `tool-governance-gateway` 改写：不提供沙箱，但语义层在「后端请求审批或支持 hooks」时生效，进程层与事后层对本地子进程可达（FR-039 逐层呈现）。新增保护矩阵按层展示（FR-039）与跨后端治理审计视图（FR-040）；审计与用量口径与 FR-019 合并呈现，不再单列第二个导出入口。
- 2026-12-31（评审定稿）：矩阵取值改为「每后端最近一次能力探测」，新增「未拦截 / 未探测」两档，取消统一降级；提示文案继续按层三段式。
- 2027-01-01（MCP 专项审计 P1 对齐）：FR-013 补线程作用域与内置条目口径（`session/load|resume` 由 Rust 解析线程、无作用域 fail-closed、`siduo` 保留 ID 与自动供给），FR-011 补 OAuth 令牌与目标指纹绑定及代理目标作废；新增 AC-051/AC-052/AC-053 与对应不变量。实现与测试位置见 `TECH.md`。
