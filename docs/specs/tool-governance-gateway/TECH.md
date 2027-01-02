# 工具调用治理网关 — Tech

- 关联 `PRODUCT.md`：`docs/specs/tool-governance-gateway/PRODUCT.md`
- 关联决策：`docs/adr/0011-tool-invocation-governance-gateway.md`
- 关联计划：`docs/superpowers/plans/2026-12-30-tool-invocation-governance-gateway.md`（§3 架构、§4 三层、§5 策略、§8 审计与报告）

## 现状代码

- 桥与上游：`apps/desktop/src-tauri/src/acp_bridge.rs:71`（`Upstream::{Sidecar, ChildStdio, RemoteWs}`）、`acp_bridge.rs:113`（回环 ACP 桥）；四条管道为上行请求、下行响应、审批双向与观察事件。
- 帧处理：`apps/desktop/src-tauri/src/acp_bridge/payload_policy.rs`（`transform_server_payload`，现只做帧脱敏；策略裁决在 `governance::bridge::screen`）；`payload_policy.rs` 的契约测试改为从 `ui/src/backendContract.json` 取版本与能力 ID，不再硬编码 `7` 或 `1.0.0`。
- 审批裁决：`apps/desktop/src-tauri/src/governance/bridge.rs`（`_meta.siduo.governance` 注解、移除 `allow_always`、`forbidden` 自动应答上游、`blocked` 通知）；`bridge_policy.rs` 与其 18 条常量已删除。
- 凭据注入：`apps/desktop/src-tauri/src/acp_bridge/credential_pipeline.rs:273`（`apply_bridge_credentials`）、`mcp_secrets.rs`、`mcp_registry.rs`、`mcp_oauth_proxy.rs:1`、`secret_broker.rs:114`；`goose.rs:931-933` 只向 sidecar 注入 `SIDUO_SECRET_BROKER_*`。
- 进程控制：`platform::job_for` / `platform::job_for_handle` 是唯一 Job 创建点（stdio 后端、内置 sidecar、SSH/SFTP、ConPTY 终端都走它），携带 `KILL_ON_JOB_CLOSE` 与 `ACTIVE_PROCESS` / `PROCESS_MEMORY` 限额；`terminal.rs` 自建 Job 已删除；`platform::spawn` 非受限路径仍用 `std::process::Command`，受限令牌路径用 `CreateProcessAsUserW`；`platform.rs:139`（`git_command`，已固定 `-c core.fsmonitor=false`、`-c log.showSignature=false`、`GIT_CONFIG_NOSYSTEM=1`）。
- 路径围栏：`platform.rs:300`（`open_file_within`）、`platform.rs:323`（`open_dir_guard`）、`workspace_trust.rs::normalize_key`。
- 事后层：`snapshots.rs:17`（100 上限与 `SNAPSHOT_LOCK`）、`ui/src/snapshots.ts:23`（回合触发，本身后端无关）、`snapshot_plan_undo` / `snapshot_undo`。
- 审计：`apps/desktop/src-tauri/src/audit.rs`（方法计数）、`audit_log.rs`（宿主事件，JSONL，见 `patches/goose/LEDGER.md` 2026-12-30 第 5 条）。
- 保护矩阵与审批显示：`ui/src/components/BackendProtectionNotice.tsx`（按层重写，档位来自 `ui/src/protectionMatrix.ts`；共用渲染见 `ui/src/components/ProtectionMatrix.tsx`）、`ui/src/components/PermissionDialog.tsx`（优先 `_meta.siduo.governance.reasonKey`，回退旧 `bridgePolicy`）、`ui/src/bridgePolicyNotice.ts`、`ui/src/governanceReport.ts`（报告 Markdown 渲染）、`ui/src/backendContract.json`。
- hooks：`hooks_info.rs`（读项目/用户 `.claude/settings.json`，`native_hook_add` / `native_hook_delete` 做项目级写回，另有 `upsert_host_hook` / `remove_host_hook` 只维护宿主自己的 `PreToolUse` HTTP 动作，`main.rs:554-556`）；`siduo_mcp.rs:47`（14 个工具、一次性 caller token、`CALLER_TOKEN_TTL_SECS` 10 分钟、`CallerScope`）；`governance/hooks.rs` 在 `siduo_mcp/http.rs` 的既有监听上处理 `POST /governance/hooks/pretooluse`（按回合票据授权，先于 `/mcp` 的票证校验）。
- 终端托管：`terminal_backend.rs`（结构化能力全 false）、`terminal.rs`。

## 方案要点

### 1. 模块位置与边界（FR-001、NFR-002）

新增宿主内模块 `apps/desktop/src-tauri/src/governance/`，不新增进程、不新开监听端点：

- `intent.rs`：把四类后端的工具调用归一化为 `{backendId, sessionId, tool, command: Vec<Segment>, paths: Vec<PathBuf>}`。
- `policy.rs`：规则文件解析、内置规则集（`builtin_rules.json`）、求值器（纯函数）。输入意图、输出 `Decision { decision, rule_id, reason_key, matched }`。
- `config.rs`：`governance.json` 的配置级开关（`semantic.mode = enforce | compare`），默认 `enforce`，坏配置不降级。
- `bridge.rs`：把决策翻译成桥动作（注解 / 移除 `allow_always` / 向上游写应答 / `blocked` 通知）。
- `fence.rs`：路径围栏，复用 `platform.rs:300` / `:323` 的句柄规范路径校验，收敛为一个入口。
- `credential.rs`：凭据网关（细节见 `docs/specs/backend-credential-broker/TECH.md`）。
- `proc.rs`：单一 `job_for(child)` 工厂 + 限额 + 受限令牌开关。
- `audit.rs`：治理审计流 `governance-audit.jsonl`。
- `report.rs`：保护报告生成（Tauri 命令 `governance_report`）。

网关是桥的策略依赖，不是桥的替代：桥保持「唯一入口 + 唯一票证」不变量。裁决是纯函数，**执行裁决不是**——`forbidden` / `allow` 需要桥代客户端向上游写一条应答，由桥在既有审批双向管道内完成（复用 server request id 跟踪与写端）；网关不持有管道写端。这条分工写在本节也是为了避免实现时把「写应答」塞进求值器。

### 2. 三层落地（FR-002 至 FR-011）

- 语义层：桥在转发 `session/request_permission` 后调用 `policy::evaluate`。`forbidden` → 回复 `reject_*` 选项并在 `_meta.siduo.governance` 写 `{ruleId, reasonKey}`；`prompt` → 透传界面并移除 `allow_always`（沿用 `bridge_policy.rs:176` 的做法）；`allow` → 仅 `Upstream::Sidecar` 自动选 `allow_once`，`ChildStdio` / `RemoteWs` 降级为 `prompt`。`bridge::annotate` 只在「`decision == allow` 且 `transport == sidebar`」时保留 `allow_always`，其余一律移除：外部后端会缓存持久授权，此后不再上报审批，等于绕过宿主裁决。**`allow` 自动选择从 G4 生效**：`0006` 的 sidecar 求值器仍在时，桥代答会覆盖 sidecar 的 `prompt`（双重裁决），G1–G3 阶段桥对 `allow` 只透传不代答。上游 `options` 无 `reject_*` 时（FR-008）由桥回 JSON-RPC error 并推 `blocked` 通知。
- CLI hooks：宿主为支持 hooks 的后端写 `PreToolUse`；回调地址复用 `siduo_mcp` 既有回环监听的独立秘密路径（`POST /governance/hooks/pretooluse`），scope 校验沿用 `CallerScope` 的秘密票据体系。**票据作用域＝会话 + 回合**（FR-009 定稿）：`governance/hooks.rs` 维护 `(backendId, sessionId, turn)` → 票据映射，同一回合内重复调用直接放行到求值器（不消费票据），回合切换时整表轮换并作废旧票据；**校验失败一律返回 `deny`**（`outcome=denied`，附 `reasonKey=governance.hook.ticket-invalid`），不做「校验不过就放行」。回合开始处的重写点：回合首帧（`session/prompt` 上行）前调用 `hooks::rotate_turn` 并重写项目 `.claude/settings.json` 的 hook 命令行；求值复用 `policy::evaluate`，hook JSON → `ToolIntent` 走 `intent::from_hook_payload`，写 `tier=semantic`、`actor=rule`、`transport` 为该 backend 传输的审计事件。hook 不可用即语义层不可用，矩阵不升格。
- 进程层：先合并 `platform.rs:699` 与 `terminal.rs:839` 为 `platform::job_for(child)`，再加 `JOB_OBJECT_LIMIT_ACTIVE_PROCESS` / `JOB_OBJECT_LIMIT_PROCESS_MEMORY` / `JOB_OBJECT_UILIMIT_*`，不设 `BREAKAWAY_OK`；sidecar 默认不设内存上限。受限令牌（`DISABLE_MAX_PRIVILEGE | LUA_TOKEN`、去 Administrators）走「高级」开关、默认关（定稿）。目录 ACL 不进本版本（定稿），不建实验位、不留开关。
- 事后层：快照触发点保持「回合」；为终端托管补一条回合外触发点（G3a）。越界检测在快照 diff 中识别 reparse point 且目标在信任根之外时标记并提示回滚。

### 3. 求值语义与规则数据（FR-004、FR-005、FR-006）

- 规则 v2：在既有 `{prefix, decision, note}` 上增加 `version`、`id`、`match.tool`（`shell|mcp|write|edit|terminal|any`）、`match.command`（命令位置连续子序列）、`match.pathPrefix`、`reasonKey`；缺省 `version` 视为 v1 按既有语义读取，未知版本读取 v1 并记一次警告（不阻断）。
- 内置规则集：把 `bridge_policy.rs:61` 的 18 条与 git/find/robocopy 结构化检查搬成规则文件的数据项，`reasonKey` 走 `t()`；删除第二套匹配代码。
- fail-closed：文件缺失视为空；存在但不可读 / 超 64 KiB / 解析失败 → 全部工具调用 `forbidden` + `policy-load-error`；单条坏规则跳过。超时（50 ms，内存求值）→ `forbidden` + `governance-timeout`，禁止用 `prompt` 兜底。
- 迁移顺序（避免双重裁决）：宿主求值 + 旁路比对（只记录不裁决，比对两方差异）→ 切为宿主裁决 → 删除补丁求值 → 删 `bridge_policy` 常量。旁路差异归零需连续 1 周，属待验证前提，不得先当作验收前提。
- 一致性门禁：新增 `scripts/check-policy-parity.mjs`，断言同一 YAML 向量集在宿主实现与（若仍存在的）侧车实现结果一致、`bridge_policy` 内置规则与宿主内置规则集同源、删除后侧车不再有求值入口。共享夹具以 `docs/goose/backport-candidates/vectors-11399/*.yaml` 五个向量为基线，另按 18 条 DIRECT 命令、git 8 类结构检查、`find -exec`、robocopy `/MIR` 补齐等价向量；五个向量不足以证明等价。

### 4. 审计与报告（FR-012、FR-013、NFR-003）

- `governance-audit.jsonl`：追加写、单文件上限与轮转、损坏不影响启动；字段 `{ts, backendId, transport, tier, kind: decision|blocked|snapshot|rollback|redaction|unavailable, ruleId, intentHash, outcome, actor}`；`actor` 按「谁最终裁决」在 `bridge::screen` 产出决策时即刻确定，不需要在 client→server 泵里回填应答 id：`host` 只给桥自己应答的 `allow`（`mode=enforce` + `Transport::Sidecar` + 命中 `allow_once`）；`rule` 给桥代写的拒绝（`forbidden` + `enforce`）与 compare 模式的诊断记录；其余一律 `human`——包括**非 sidecar 传输上的 `allow`** 与远端/关闭层上只能告警的 `forbidden`，因为请求被转交审批弹窗，宿主并不观察用户点了哪个按钮。`intentHash` 用 `fsutil::fnv_hex` 同族短哈希。不写命令原文/文件内容/prompt/凭据。旧行没有 `actor` 时报告归入「未知」而不丢弃。
- `audit.rs` 与 `audit_log.rs` 保留，报告层做统一视图，不迁移既有数据。
- 两种数据来源的时间范围不同，报告必须写清：决策统计/裁决来源读 `governance-audit.jsonl`（跨进程、轮转后仍可读），拦截样本来自 `audit::SAMPLES`（进程内 `VecDeque`，最多 5 条，重启即空）。因此样本小节标题为「被阻止样本（本次进程，最多 5 条）」，空态文案必须写明「样本只保留在内存中，重启后清空，历史拦截见决策统计」，不得写「没有被阻止的调用」；`actor` 的中文标签统一为「裁决来源 / 宿主自动放行 / 转交人工裁决 / 规则拒绝」（`human` 含 Esc 取消，不能写「人工批准」）。
- 报告命令 `governance_report` 必须三点同步：`main.rs` 注册、`build.rs` 声明、`src-tauri/capabilities/*.json` 允许，否则 `scripts/check-capabilities.mjs` 失败（命令 ACL 默认拒绝）。报告内容见 FR-013；复用 `acceptance_sheet.rs` 的「只写观察事实、未知留 unknown」原则。
- 矩阵三列的取数（G5）：`semantic` 取 `tier=semantic` 的审计事件；`process` 取「本进程内该传输的子进程已入 Job」（`proc::attached_transports()`，进程内集合，首次挂接即登记）或该传输上 `tier=process` 的审计事件（`job-unavailable`、`process.restricted-token` 冒烟）；`post_hoc` 取 `kind=snapshot|rollback` 事件，且只对会触发快照的传输（`sidecar|stdio`）成立；`remote`（远端工作区不被本地快照覆盖）与 `terminal`（终端托管会话目前不经过聊天回合、不触发 `snapshot_checkpoint`）恒 `unknown`，不得继承本地结果。三列都没有事实时保持 `unknown`，不得按后端类型推导。快照/回滚事件由 `snapshot_checkpoint` / `snapshot_undo` 两个命令在结果处写（`tier=post_hoc`、`transport=local`、`ruleId=posthoc.snapshot|posthoc.rollback`、`outcome=ok|failed`），报告只数这些行。
- 脱敏命中按面分列：显示面（`payload_policy` 帧改写）、日志面（`logging::format_line` 改写）、导出面（`acceptance_sheet` 导出前改写），三个都是进程内原子计数（`Counters.redactionFaces`），报告必须写明「本次进程」。合并数字会掩盖某一面失效。
- 攻击样本基线（G5）：固定三条引用 `{id, result, evidence}`——`git-config-hooks`（恶意 `.git/config` 的 `core.fsmonitor`/`core.hooksPath` 不执行）、`junction-escape`（指向工作区外的 junction 被拒、回滚跳过）、`no-approval-hooks`（不发审批的后端不产生决策）；`evidence` 写 Rust 测试路径，`result` 是枚举 id（`not-executed|rejected|no-decision`），界面用 `t()` 翻译，报告生成时不执行任何样本。基线来源记在 `docs/evaluation/governance-attack-baseline-2027-01-01.md`。
- 入口（FR-013 定稿）：设置 → 诊断页「导出保护报告」按钮调用同一命令。
- 保护自检（FR-016）：组件为 `ui/src/components/CapabilityGuide.tsx` 内的「保护自检」卡片（首次引导的一部分），点击后调用 `governance_selfcheck`：在应用数据根下的一次性临时目录里跑三条攻击演示（恶意 `.git/config` 的 `core.hooksPath`/`diff.external`、junction 指向 `%USERPROFILE%\.ssh`、生成无审批 hooks 的 fake agent），结果写入 `governance-audit.jsonl`（`kind=probe`），再由 `report.rs` 生成一页报告。导出为两份文件：`siduo-protection-report-<yyyyMMddTHHmmssZ>.md`（人读，含矩阵、演示结论、`unknown` 项）与同名 `.json`（机读，字段与审计事件同名），保存路径走 `dialog` 由用户选择；导出前用 `redaction` 过一遍，报告中不写命令原文、prompt 正文与文件内容。演示只在点击时执行，不进入启动路径，界面上固定标注「本次演示」。`governance_selfcheck` 与 `governance_report` 一样需要三点同步。
- 能力探测（FR-015）：`governance::probe` 在「后端首次添加 / 后端版本变化 / 相关设置变更」时调用一次，检查是否发审批、`options` 是否含 `reject_*`、拒绝后是否停止（标记文件）、是否执行 hook deny、是否经 MCP 代理；结果写 `kind=probe` 事件并更新后端矩阵状态（`complete|partial|unintercepted|unprobed`）。矩阵取值只读探测结果，禁止在 UI 侧用后端类型推导兜底。

### 5. UI 契约（FR-014、NFR-004）

- `PermissionDialog.tsx` 从「只认 `destructive-command`」改为按 `reasonKey` 查 `i18n.ts`；未知 key 用通用兜底文案。默认焦点由 `preferredFocusIndex()` 决定：`allow_once` → `reject_once` → 首个非拒绝选项，`allow_always` 永不吃回车（选项顺序由后端决定，不能依赖「第一个非拒绝项」）；`focusKey` 仍按 `sessionId + options[0].optionId` 只在换请求时重新聚焦，避免同步刷新把焦点抢回去。
- `ToolCallCard.tsx` 的「始终允许此工具」按钮（`onAlwaysAllow`）写入 sidecar 自己的工具授权缓存：`store.setToolPermissions` 走 `_goose/unstable/tools/permissions/set` 的 `always_allow`，等价于 ACP `allow_always`。因此 `ChatPane` 新增 `allowPersistentGrant`（默认 `true`），`App.tsx` 用 `builtInBackend` 传入；`setToolPermissions` 在 `backendStatus.kind !== "bundled"` 时直接返回（`backendStatus` 为 `null` 的启动早期保持原行为）。不能用能力探测代替这层判断：外部 `goose acp` 同样声明 goose 扩展方法，`gooseOptional` 挡不住。
- `bridgePolicyNotice.ts` 只透传 `reasonKey`；桥侧 `_meta.siduo.governance` 为新键，`_meta.siduo.bridgePolicy` 兼容保留一个版本（读新键、写回旧键），避免 UI 与测试同批改。
- `BackendProtectionNotice.tsx` 已按层重写（语义 / 进程 / 事后），模板常量化：档位来自 `ui/src/protectionMatrix.ts`（min(清单治理桥层能力静态上限, 该后端 `kind=probe` 结果)，都没有时 `unknown`），组件内不硬编码档位；`ui/src/components/ProtectionMatrix.tsx` 是引导、设置页与线程页共用的渲染入口。
- 保护自检已实现（FR-016）：`apps/desktop/src-tauri/src/governance/selfcheck.rs` 的 `governance_selfcheck` 跑三条演示（`transport=demo` 的 `kind=probe` 事件）、再用 `report::build` 出报告；`CapabilityGuide` 的卡片与 `ui/src/protectionSelfCheck.ts` 负责展示与 `.md`/`.json` 双导出。命令三点同步已加入 `main.rs` / `build.rs` / `capabilities/default.json`。

### 6. 契约版本与能力 ID（与 `backend-contract` 联动）

**能力清单保持显式字面量，并新增 4 个桥层治理能力 ID**：`tool-call-governance`（宿主统一裁决工具调用）、`unified-governance-audit`（跨后端决策级审计与回放）、`credential-gateway`（凭据只驻留网关、子进程仅得短时票据）、`governance-report`（一页保护报告与保护自检导出）；连同 4 个桥基线 + 7 个深度能力共 15 个能力 ID，声明治理覆盖。版本号收敛为单一常量 `CONTRACT_VERSION`：真源是 `ui/src/backendContract.json` 的 `contractVersion`（升 `1.1.0`），`ui/src/backendContract.ts` 导出该常量，`apps/desktop/src-tauri/src/acp_bridge/contract.rs` 用 `include_str!` 解析同一 JSON 得到常量，`payload_policy.rs:354-358` 的断言引用常量而不是字面量；`patches/goose/capability-map.json` 的 `contractVersion` 由 `scripts/check-backend-contract.mjs` 按既有规则与清单做版本相等比对（不一致即失败）。**矩阵档位从清单推导**：`BackendProtectionNotice.tsx` 先读清单判断该后端是否声明治理桥层能力（决定静态上限：声明=完整/部分，未声明=未拦截），再与该后端 `kind=probe` 结果取较保守者，两者都没有时显示「未探测」；禁止在组件里按后端类型硬编码档位。

### 7. 未选方案

- 在渲染层（WebView）裁决：被 XSS 或恶意技能内容攻破即失效，且无法约束终端托管后端；也违反 NFR-005（不把秘密交给 WebView）。
- 独立常驻网关进程：与宪法 IV/VII 冲突，且多一套生命周期与升级路径；仅当「网关崩溃不得影响 UI」成为验收硬要求时再评估，默认不做。
- 给每个后端各写一份策略：外部 CLI 闭源且版本漂移，无法维护；ADR 0008 已否决。

## 宪法检查

- [x] I. 规格先行：三层、矩阵、fail-closed、审计与报告、UI 契约已写入 PRODUCT；被取代的 8 份规格同批修订。
- [x] II. 验证门禁：`check-policy-parity.mjs`、`check-capabilities.mjs`、`check-backend-contract.mjs`、`check-i18n-visible.mjs` 与 Rust/UI 测试纳入 presubmit。
- [x] III. 安全边界：fail-closed、无用户关闭开关、`allow` 自动放行只保留给内置 goose；受限令牌与 Job 限额只会更严。
- [x] IV. 补丁与依赖：网关为宿主内模块，不新增后台服务；hooks 回调复用既有监听；`0006`/`0076`/`0035` 删除后补丁数与新增行下降。
- [x] V. 许可证与来源：仅引用本仓与上游公开向量，不复制 AGPL/GPL 代码。
- [x] VI. 界面与文案：`reasonKey` 全部进 `i18n.ts` 中英成对，未知 key 有兜底文案。
- [x] VII. 简单优先与可回滚：复用既有桥、Job、快照与脱敏；回滚以发布为单位，另见「复杂度跟踪」的逐项论证。

**结论**：宪法 IV/VII 存在已知违反项（新增宿主内治理模块、Windows 受限令牌与 Job 限额、治理审计流、规则 v2 字段），已逐条记录在「复杂度跟踪」并给出更简单方案为何不够。

## 风险

- 网关成为新的单点：策略/凭据/审计任一子模块故障时工具全拒（fail-closed），需可操作文案与会话可读性保障。
- 双重裁决风险：迁移期若未按顺序（旁路比对 → 切主裁决 → 删补丁），宿主与侧车可能同时裁决并产生相反结果。
- 误伤：内置规则若过早给 `forbidden`，会把正常操作挡住；需按「旁路 → prompt → forbidden」灰度并记录 `ruleId` 误报率。
- 受限令牌可能让需要管理员权限的 CLI 失败（`node`/`npx`/`git`/sidecar 冒烟未实测），因此默认关并保留诊断。
- 适配器随上游漂移：每类后端的审批请求形态、options 种类与 `_meta` 保留都要有契约测试，否则矩阵会悄悄失真。
- 矩阵文案被读成「已隔离」：报告与界面必须持续标注「不是沙箱」。
- 补丁预算只达标一个维度：删除 `0006`/`0076`/`0035` 后私有补丁 27 → 24，但新增行缺口约 3,000 行仍在，验收只允许声明补丁数维度达标。

## 测试

- Rust 单测/集成测试：求值器向量（18 条 DIRECT、git 8 类结构检查、`find -exec`、robocopy `/MIR`）与 `docs/goose/backport-candidates/vectors-11399/*.yaml` 五向量（FR-004）；fail-closed 与超时（FR-005、FR-006、AC-005、AC-006）；审批映射与无 `reject_*` 回退（FR-007、FR-008、AC-007、AC-008）；Job 合并与限额（FR-010、AC-010）；审计字段与损坏恢复（FR-012、AC-012）。
- 跨后端一致性：`ui/e2e/fake-agent.mjs` 增加「发审批 / 不发审批 / 只发工具通知」三种模式，断言同一意图在内置、stdio、终端托管上决策一致（AC-001、SC-001）。
- hooks 回调：复用 `siduo_mcp` 监听路径的票据体系与拒绝路径（FR-009、AC-009）；票据按「会话 + 回合」轮换、同回合可重复调用、失效即 `deny`，测试见 `governance::hooks` 与 `siduo_mcp::http` 的路由用例。
- 报告与矩阵：`governance_report` 内容扫描无密钥/正文（FR-013、AC-013、AC-018）；`BackendProtectionNotice.test.tsx` 逐格断言四类后端 × 三层（FR-003、AC-003、SC-002）。
- 能力探测与自检（FR-015、FR-016、AC-015、AC-022）：接入三类后端各产生一条 `kind=probe` 事件并更新矩阵状态；fake agent 的「不发审批 / 发审批无 `reject_*` / 收到拒绝即停止」三种模式分别得到「未拦截 / 部分 / 完整」；点击自检后导出 `.md` 与 `.json` 两份文件且扫描无密钥；不点击时启动路径不产生自检请求。
- 门禁：`node scripts/check-policy-parity.mjs`、`node scripts/check-capabilities.mjs`、`node scripts/check-backend-contract.mjs`、`node scripts/check-i18n-visible.mjs`、`powershell -File scripts/check-patch-weight.ps1 -FailOnRegression -EnforceBudget -EnforcePolicy`。
- 性能：审批裁决 1000 次采样 p95（NFR-001、AC-016）；纯文本帧分配（AC-016）。
- 攻击样本：恶意 `.git/config`、junction 逃逸、无审批 hooks 三样本进 e2e，结论写入 `docs/evaluation/`（AC-015）。
- 人工验证：受限令牌灰度（一次性测试账户跑 `node -v`、`npx --version`、`git status`、sidecar 启动与一次工具调用）、5 人试用指标（SC-006，`[非构建型]`）。

## 回滚

- 决策级：把 ADR 0011 置为 `废弃`，恢复 ADR 0008 + 0009 现行状态；`governance/` 保留但不再被桥调用，行为回到「18 条提示 + 移除 `allow_always`」。
- 能力级：语义 / 进程 / 事后三层各有配置文件开关（不是界面开关）；关闭后矩阵对应格降为「部分 / 仅事后兜底」并说明原因。
- 补丁级：恢复被删除的 `0006`/`0076`/`0035` 并执行 `scripts/build-goose.ps1`；`capability-map.json` 与预算台账同步回滚；回滚补丁前必须确认桥层裁决已关闭，否则出现双重裁决。
- 数据级：治理审计流与保护报告是派生数据，可直接删除重建；规则文件保持兼容读取，回滚不丢用户规则。

## 实现状态（G1，2026-12-31）

已落地（宿主内，无新增进程/依赖）：

- `governance/intent.rs`：`session/request_permission` → `ToolIntent`（按 shell 分隔符分段、引号内容照常扫描、意图哈希 16 hex）。
- `governance/policy.rs` + `governance/builtin_rules.json`：规则 v1/v2、内置规则数据项、单一求值器；`forbidden > prompt > allow`，同强度取最长匹配；项目层只能收紧；复合命令的自定义 allow 一律降为 prompt；规则文件缺失 = 空规则，不可读/超 64 KiB/解析失败 = fail-closed；超过 50 ms 预算 = fail-closed；会话开始时快照人工规则，学习规则每次读取。
- `governance/bridge.rs`：写 `_meta.siduo.governance` 并保留旧 `_meta.siduo.bridgePolicy`（一个契约版本）；`prompt`/`forbidden` 移除 `allow_always`；`forbidden` 由桥代写 `reject_*` 应答（无 `reject_*` 时回 JSON-RPC error），并向界面转发 `_siduo/governance/blocked` 通知。
- `governance/audit.rs`：`governance-audit.jsonl`（固定字段、追加、单份轮转、坏行跳过、样本环形缓冲 ≤ 5）。
- `governance/report.rs` 与命令 `governance_report`：结构化报告（矩阵未观察层为 `unknown`、规则维度计数、样本、fail-closed 计数、范围声明），UI 在设置 → 诊断导出 `.md` + `.json`。
- `governance/config.rs`：`<data root>/governance.json` 的 `semantic.mode`（`enforce` 默认 / `compare` 仅记录），坏配置一律 `enforce`。
- 契约：`ui/src/backendContract.json` 升到 `1.1.0`（+4 个桥层能力）；`acp_bridge/contract.rs` 用 `include_str!` 读取同一清单；`patches/goose/capability-map.json` 同步；`payload_policy` / `ws_protocol` 测试不再硬编码版本或能力个数。

已知偏差与推迟（G2/G4 承接）：

- `allow` 尚未自动选 `allow_once`：内置 goose 侧求值器仍在（`0006`），宿主自动放行会覆盖 sidecar 的 `prompt`，正是迁移顺序禁止的双重裁决。改为人工审批，行为不放松。该偏差由 FR-007 / AC-007 明确标注为 G4 生效，不属于 G1 验收缺口。（G4 已收敛，见「实现状态（G4）」）
- `_siduo/governance/blocked` 通知已发到 UI；提示条在 G2 已接入（见下节）。
- 远端 `wss`（`RemoteWs`）G1 时只注解不代答（原始字节泵没有写端句柄）；**2027-01-01 已收口**：纯文本隧道把 remote socket 包成 `Arc<Mutex<TcpStream>>` 与客户端泵共享，TLS 隧道把答案压进 `ByteQueue` 由唯一持有 TLS 流的下行泵写出，因此 `forbidden` 现在真的回 `reject_*`（应答帧是掩码客户端帧），`Siduo` 不再对该传输降级为「只告警」。实现见 `ws_protocol::write_governance_answers` 与 `remote_transport::{relay_remote_plain, pump_tls_downstream}`；测试 `ws_protocol::tests::the_remote_pump_answers_a_forbidden_request_instead_of_forwarding_it`、`governance::bridge::tests::remote_tunnels_receive_the_reject_answer_on_their_own_writer`。
- 求值语义：`match.command` 首个 token 锚定命令位置，其余 token 在同一段内按顺序出现即命中（这样 `find . -exec`、`git --no-pager -c` 才能表达）；`git` 的全局选项区做了保护，`git commit -c` 不会被当成配置覆盖。
- `scripts/check-policy-parity.mjs`（§5.4.5）推到 G4：其对照对象是 sidecar 求值器，须与 0006 退场同批完成；G1 的等价证据是 `policy.rs` 的内置规则/向量测试与 `governanceReasons.test.ts` 的规则 key ↔ 界面文案跨层锁定。（G4 已交付：向量 50 条 + 方向性/单一来源/无侧车求值入口断言）

## 实现状态（G2，2026-12-31）

- git 硬化（§7.3）：`platform::git_command()` 追加 `-c core.hooksPath=<空目录>`、`-c protocol.ext.allow=never`、`--no-pager`、`--no-optional-locks`；空目录为 `%LOCALAPPDATA%\Siduo\git-empty-hooks`，每次使用前校验「是目录 / 不是重解析点 / 任一祖先无 `.git` / 目录为空」，任一不满足就改用同根下不存在的 `unusable` 子路径（git 因而不跑任何 hook，而不是回落到仓库配置）。`review_package` 等调用点已全部走同一封装。
- 攻击样本自动化（Rust 回归测试，无需人工操作）：
  - A `workspace::tests::git_panel_commands_cannot_execute_repo_configured_fsmonitor` + `git_checkout_cannot_execute_repo_configured_hooks`：恶意 `.git/config`（`core.fsmonitor`、`core.hooksPath=.evilhooks`）下 `workspace_git_status` / `git_diff` / `git_checkout` 均不产生标记文件；后者带正对照（无硬化封装时 hook 确实执行），因此断言不为空。
  - B `snapshots::tests::escaped_links_reports_junctions_leaving_the_workspace` + `checked_target`：宿主代理写经 `fence`/`checked_target` 拒绝；事后层在撤销计划里新增 `escapes`（工作区内的重解析点解析到工作区外），界面弹提示「回滚不会写入这些位置，请手动核对」。语义层对 `escape\authorized_keys` 这类相对路径写仍拦不住，报告矩阵按 FR-003 保持 `unknown`，不宣称已治理。
  - C `governance::bridge::tests::a_backend_without_approval_requests_produces_no_decision`：只发 `session/update` 工具通知的后端不产生决策事件，报告该 transport 的语义层为 `unknown`（即「未拦截/未探测」，不升格）。
- `_siduo/governance/blocked` 提示条：`acp/connection.ts` 新增 `onGovernanceBlocked` 路由，`state/connectionNotifications.ts` 写入 `notice` 横幅；文案按 `reasonKey` 取 `GOVERNANCE_REASON_TEXT`，未知 key 与缺 `ruleId` 均有兜底，命令原文不入横幅。
- 残留风险：`git-empty-hooks` 与应用数据根同属当前用户，被治理方仍可在校验与 git 启动之间写入（TOCTOU）；彻底收敛依赖 G3 的受限令牌/目录 ACL，本阶段只保证「仓库配置不能赢 + 每次使用前为空」。

## 实现状态（G3，2026-12-31）

- 单一 Job 工厂（G3a）：`platform::job_for(child, limits)` 与 `platform::job_for_handle(handle, limits)` 是唯一创建点，`terminal.rs` 自建 Job 已删除；stdio 后端（`backend.rs`）、内置 sidecar（`bootstrap.rs`）、SSH/SFTP 子进程（`remote_ssh.rs` / `remote_fs.rs`）与 ConPTY 终端统一走它。`KILL_ON_JOB_CLOSE` 恒开，不设 `BREAKAWAY`，父进程退出即全灭的语义未变。`platform::tests::every_spawn_path_goes_through_the_single_job_factory` 用源码断言锁死"不得再出现第二个 `CreateJobObjectW`"。
- 限额（G3a）：`JOB_OBJECT_LIMIT_ACTIVE_PROCESS` + `JOB_OBJECT_LIMIT_PROCESS_MEMORY`，默认 128 个活动进程 / 单进程 4 GiB，写在同一份 `<data root>/governance.json` 的 `process.job`（`activeProcesses`、`processMemoryMb`、`sidecarProcessMemoryMb`）；越界值钳制到 8..4096 与 128..65536 MB，坏配置回落默认值而不是"无限额"。**sidecar 默认不设内存上限**（FR-010），只有外部 stdio 后端与终端受限。未加 CPU 时间限额：`JOB_OBJECT_LIMIT_PROCESS_TIME` / `JOB_TIME` 是累计用户态时间，长时间会话会把健康的 goose 或终端子进程杀掉，与"避免误杀"直接冲突；FR-010 只要求活动进程数与进程内存两项。
- 诊断（G3a）：`governance/proc.rs` 记录 `jobFailures` 计数，Job 创建失败写 `governance-audit.jsonl`（`kind=unavailable`、`outcome=job-unavailable`）并记 `log_warn`；`governance_report` 新增 `process` 段（生效限额、受限令牌状态、失败次数、最近一次冒烟结果），设置 → 诊断页同步展示。活动进程数上限确被拒绝派生：`platform::tests::the_job_factory_refuses_derivations_past_the_active_limit`（限额 1 时子进程创建失败，对照组成功）。
- 受限令牌（G3b）：高级开关、**默认关闭**，落在 `governance.json` 的 `process.restrictedToken`；开启后 `CreateRestrictedToken(DISABLE_MAX_PRIVILEGE | LUA_TOKEN, 禁用 Administrators)` + `CreateProcessAsUserW` 覆盖三条 spawn 路径（stdio 后端、sidecar、ConPTY 终端）。与 Job 额度**解耦**：两条配置项、两条失败路径、两条诊断（令牌失败 = 启动直接报错并返回错误码，不回落全权令牌；Job 失败 = 降级但可继续并计入报告）。受限令牌必须 `CreateProcessAsUserW`，因此 `platform` 自己实现进程创建（命令行按 MSVC 规则转义、环境块排序去重、只继承三个 stdio 句柄），`std::process::Child` 由 `platform::ManagedChild` 统一包装。
- 实测（§11.4 第 2 条，2026-12-31 本机 Windows 11、非提权 Medium 令牌、sidecar 1.64.0）：受限令牌下 node `v26.13.1`、`npx --version`、`git 2.56.1.windows.2`、`%APPDATA%` 还原、`cmdkey /list`（凭据列表可见）、`cmd /C echo` 与 sidecar `--version` 全部 exit 0；`whoami /priv` 证明令牌确实降权。开关打开时自动跑同一组冒烟并把结果写进诊断与 `kind=probe` 审计事件（`process.restricted-token`）。
- 未收敛风险：①受限令牌不是沙箱，网络、文件系统与后端进程内动作仍不受限；②冒烟只验证"能启动"——sidecar 跑的是 `--version`，没有跑完整 `serve` 会话与一次真实工具调用，也没有用一次性测试账户开灰度，提权型 CLI 在开启后会失败，这是预期方向且文案已说明"不是沙箱"；③`git-empty-hooks` 的 TOCTOU 未因本阶段消失——受限令牌只降低被治理方写入 `%LOCALAPPDATA%` 的能力（去管理员组、去特权），在同一用户目录上仍非强制隔离，彻底收敛仍需目录 ACL（本版本已定稿不做）。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增宿主内治理模块 `governance/`（策略、围栏、凭据、审计、报告 5 个子模块） | 四类后端需要同一判据；现状是「补丁覆盖 1 类、桥提示覆盖 4 类但不裁决」 | 继续只在 goose 补丁里做：外部/远程/终端后端永久无策略，ADR 0009 的补丁预算目标也无法结构性达成；把判据放 UI：WebView 被攻破即失效，且约束不了终端托管后端的按键流 |
| 新增 Windows 受限令牌与 Job 限额 | 语义层拦不到的后端进程内动作需要进程层兜底 | 只用现有 Job Object（仅 `KILL_ON_JOB_CLOSE`）：不限制资源放大与句柄继承，也不降权；完整沙箱（AppContainer / 独立账户）：node/npx/git 在 AppContainer 下普遍失败，独立账户破坏凭据管理器与 profile 语义 |
| 新增治理审计流 `governance-audit.jsonl` | 报告需要回答「哪条规则阻断了什么」，且要能对外展示 | 复用 `audit-stats.json` 的方法计数：只有方法维度，无法回答阻断原因，也无法区分后端层深度 |
| 规则文件 v2 字段（`tool` / `pathPrefix` / `id`） | 同一规则要同时约束 shell、写文件与 MCP 工具 | 只保留 `prefix`：无法表达路径规则，必然逼出第二套匹配代码（已删除的 `bridge_policy.rs` 就是第二套） |
| CLI hooks 回调走 `siduo_mcp` 既有监听的独立秘密路径 | 需要给 hooks 一个可回调的宿主端裁决入口 | 新开监听端点：违反宪法 IV 的「不新增常驻服务」并扩大攻击面；复用既有监听只增加一条路由与 scope 校验，成本更低且票据体系已存在 |
| （条件性）独立网关子进程 | 若「网关崩溃不得影响 UI」成为验收硬要求才需要 | 宿主内模块与 UI 同域；独立进程多一套生命周期与升级路径，CLI hooks 回调也不需要它，默认不做 |

## 实现状态（G4，2026-12-31）

- `allow` 自动放行（FR-007/AC-007）：`governance/bridge.rs` 只对 `Transport::Sidecar` 自动选 `allow_once`（`allow_answer`；上游没给 `allow_once` 时回落为透传）；`ChildStdio` / `RemoteWs` 继续只注解、保留人工审批。测试：`allowed_sidecar_requests_are_answered_with_allow_once`、`allowed_external_and_remote_requests_keep_human_approval_without_allow_always`、`allowed_sidecar_requests_without_allow_once_still_reach_the_ui`。
- 补丁收口：删除 `0006` / `0076` / `0035`；新增 `0081-always-report-tool-approval.patch`。识别是结构化的：`request.tool_name_parts().tool_name == "shell"` 且 `tool_meta.goose_extension == "developer"`，因此 `shell`（ACP 会话的实际名字，见 sessions.db 与 `permission.yaml` 的 `ask_before`）与 `developer__shell` 都覆盖，指向字面量枚举的写法不会再漏。只有宿主启动 sidecar 时设置的 `SIDUO_GOVERNANCE_SEAM=1`（`goose.rs`）才让缝隙生效，进程内/上游调用保持原路径，不再波及 hooks 等既有测试。`PermissionInspector` 在 Auto / Approve / SmartApprove 下都返回 `RequireApproval`；测试 `siduo_seam_tests::{registered_shell_calls_require_approval_in_every_mode, unregistered_or_other_tools_keep_their_upstream_decision, without_the_host_flag_shell_calls_keep_their_upstream_decision}`。`scripts/check-policy-parity.mjs` 守卫三件事：结构性匹配、补丁读 `SIDUO_GOVERNANCE_SEAM`、`goose.rs` 设置该变量；`.build/goose` 存在时再从 `platform_extensions/developer/mod.rs` 的 `Tool::new(...)` 读注册名，名字漂移即失败。`0013` 中依赖 0006 拒绝文案的 `tool_lifecycle.rs` 改动已撤掉，测试恢复上游期望。
- 为什么保留缝隙而不是全删：司舵对 sidecar 固定 `GOOSE_MODE: auto`（`goose.rs` 生成的配置），上游 auto 模式对工具调用直接放行、不发 `session/request_permission`；全删会让内置 goose 的语义层在该模式下完全不可达，比删除前更松。`0081` 只上报、不匹配规则、不产生决策，求值仍是宿主单点（FR-001）。
- 等价性与门禁（§5.4）：`docs/goose/backport-candidates/vectors-host.json` 50 条向量（5 条上游 #11399 基线 + 18 条旧 DIRECT + git/find/robocopy 结构化 + 安全命令）；Rust 测试 `governance::policy::tests::host_vectors_match_the_evaluator` 用真实求值器逐条比对；`scripts/check-policy-parity.mjs` 断言上游夹具逐条镜像、方向性（宿主不得比上游更松）、内置规则全覆盖（`-d/-D` 折叠为例外）、规则单一来源、补丁目录无求值入口、`test-goose-patches.ps1` 无残留过滤器。两者都在 presubmit。
- 样本 C（FR-009）结论：**机制可行、对比路未实现、拒绝未验证**。可行性：`hooks_info::native_hook_add` 已能向项目 `.claude/settings.json` 写 `PreToolUse` 条目（`main.rs:555`），内置 goose 也通过 0009/0013/0026 读取同一份 Claude 格式 hooks；因此"宿主写 `PreToolUse` deny"在写入侧没有阻塞。未做的原因：静态 deny 只能写死一条判定，等于第二套规则来源（违反 FR-001），也不反映求值结果；要让 hook 回调宿主求值器，需要在 `siduo_mcp` 既有回环监听上加独立秘密路径 + 一次性票据 + `CallerScope` 校验（NFR-002 只允许复用既有监听，不新开端点），本阶段未实施。验证阻塞：外部后端需要真实 hooks 会话才能证明 deny 真的停止执行，本轮没有可用后端。人工验证步骤：在临时工作区用 `native_hook_add` 写入一条 `PreToolUse` deny → 启动真实会话 → 让模型执行被 deny 的命令 → 确认命令未执行、标记文件不存在，并按「已送达 / 已验证」两列记录；未验证前矩阵保持「部分」。
- 审计区分放行来源（FR-012/FR-013，2026-12-31 补，同日修正）：`audit::Event` 新增 `actor ∈ {host, human, rule}`，由 `bridge::record_decision` 在产出决策处写入。**修正点**：`actor` 不能只看策略裁决——外部 stdio 上的 `Allow` 与 sidecar 的 `Allow` 在 `outcome` 上同为 `allowed`，但前者被转发到审批弹窗、由人裁决。现在 `record_decision` 增加 `released` 实参（桥是否真的自己回了 `allow_once`），`Allow` 仅在 `released` 时记 `host`，否则记 `human`；`Forbidden` 仅在 `enforce`（`mode=enforce` 且传输可应答）时记 `rule`，只能告警时记 `human`。`proc.rs` 的 fail-closed 与受限令牌事件记 `host`，无意图审批记 `host`。测试：`bridge::tests::audit_separates_host_releases_from_human_approvals`（同一意图跑 sidecar 与 stdio，断言 `sidecar/host/allowed`、`stdio/human/allowed`、`sidecar/rule/rejected` 三行并存）、`audit::tests::appends_fixed_fields_and_never_the_command`、`report::tests::report_counts_decisions_and_marks_unobserved_layers_unknown`、`governanceReport.test.ts`（裁决来源三类渲染 + 空态 + 样本仅本进程的口径 + 英文）。
- 报告口径修正（FR-013/AC-013，2026-12-31 尾）：章节与标签从「放行来源」改为「裁决来源」，`human` 标签从「人工审批」改为「转交人工裁决」（含 Esc 取消，不能表述成已批准）；拦截样本小节标题加「本次进程」前缀，空态文案写明样本只存内存、重启清空、历史拦截看决策统计，消除同一份报告里「样本为空」与「规则拒绝 1」的矛盾。测试：`governanceReport.test.ts::{answers who adjudicated each call without naming the command, scopes the sample list to this process instead of contradicting the counts, follows the UI language for headings and labels}`。
- 审批弹窗默认焦点（FR-014/AC-014）：`PermissionDialog.tsx` 的 `preferredFocusIndex()` 取 `allow_once` → `reject_once` → 首个非拒绝项，`allow_always` 不再吃回车。测试：`never_parks_the_default_focus_on_the_widest_grant`、`falls_back_to_the_one_shot_reject_when_there_is_no_one_shot_allow`。
- `allow_always` 收口（FR-007/AC-007）：`bridge::annotate` 只在「`decision == allow` 且 `transport == Sidecar`」时保留该选项；外部 stdio 与远端后端即使拿到默认 `allow`，下发的选项也只有一次性项。工具卡上的「始终允许此工具」是同一条持久授权口径：`App.tsx` 用 `builtInBackend` 关掉 `ChatPane` 的 `allowPersistentGrant`，`store.setToolPermissions` 在非内置后端直接返回。测试：`allowed_external_and_remote_requests_keep_human_approval_without_allow_always`、`ChatPane.test.tsx::hides always-allow for backends whose grant the host cannot revoke`、`store.test.ts::never writes a persistent tool grant to an external backend`。
- 未验证项（需人工执行，不得写成已通过）：①启动司舵 + 内置 goose 跑一次真实 shell 调用，确认 `allow` 无弹窗自动放行、`prompt` 弹窗、`forbidden` 被拒并出现 `blocked` 提示条；②同一工作区接一个外部 stdio 后端跑一次工具调用，确认 `allow` 仍弹窗；③终端托管会话的语义层仍显示不可用。
- 已知边界：`0081` 只覆盖 shell 工具（ACP 的 `shell` 与平台命名空间下的 `developer__shell`）；其它会执行命令的平台工具（如 `computer_control`）与未注册/`!` 直执行的调用于 auto 模式下仍走上游默认，桥层不可见，矩阵不得据 `0081` 宣称全套工具已上报。

## 实现状态（G5，2027-01-01）

- 报告 v1 取数（FR-013/AC-013）：`report.rs` 按「三列各自取事实」重建矩阵，新增 `report::build_with(root, attached)` 让测试注入 Job 挂接集合，避免与并行测试的静态状态耦合；`semantic` 只看 `tier=semantic`，`process` 看 `proc::attached_transports()` ∪ `tier=process` 事件，`post_hoc` 看 `kind=snapshot|rollback` 且只对 `sidecar|stdio` 成立（`remote` / `terminal` 恒 `unknown`）。测试：`report::tests::{fills_process_and_post_hoc_from_observed_facts, keeps_a_tier_unknown_without_facts, remote_and_terminal_rows_never_claim_post_hoc, process_events_from_the_audit_stream_count_as_facts}`。
- Job 挂接登记（FR-010/FR-013）：`proc::record_job_attached(kind)` 在三条真实 spawn 路径（`backend.rs` 外部 stdio、`bootstrap.rs` sidecar、`terminal.rs` ConPTY）的 `job_for` 成功分支调用，按传输去重，只留进程内集合；不写审计流，避免每次 spawn 都留一行。失败路径仍走 `record_job_failure`（写 `kind=unavailable`）。
- 快照/回滚计数（FR-011/FR-013）：`snapshot_checkpoint` 与 `snapshot_undo` 两个命令在结果处写 `tier=post_hoc`、`transport=local` 的 `kind=snapshot|rollback` 事件（`outcome=ok|failed`，不写路径与文件名），报告 `counters.snapshots|rollbacks` 只数这些行；内部函数（`checkpoint_store` / `undo_store`）不写，因此单元测试不会污染真实数据根。测试：`snapshots::tests::{post_hoc_events_carry_the_tier_and_outcome, snapshot_and_rollback_commands_leave_one_post_hoc_event}`。
- 脱敏按面计数（FR-013/NFR-003）：`audit::RedactionFace ∈ {Display, Log, Export}`；显示面在 `payload_policy`（帧改写），日志面在 `logging::format_line`（日志落盘前改写），导出面在 `acceptance_sheet::inline_text|md_cell`（验收导出前改写）。`Counters.redaction` 仍是三面之和，`Counters.redactionFaces` 给分面数字，报告与界面都注明是本次进程计数。测试：`audit::tests::{redaction_hits_are_counted_per_face, redaction_total_is_the_sum_of_faces}`、`logging::tests::log_face_counts_only_rewritten_lines`、`acceptance_sheet::tests::export_face_counts_rewritten_cells`。
- 攻击样本基线（FR-013 固定引用）：`AttackBaselineRow { id, result, evidence }` 三条固定行，`result` 是枚举 id 由界面翻译，`evidence` 是 Rust 测试路径，报告生成时不执行样本；来源文档 `docs/evaluation/governance-attack-baseline-2027-01-01.md`（本轮实际跑过的三条回归测试与「未跑真实模型会话」的口径）。测试：`report::tests::the_attack_baseline_is_a_fixed_reference`、`governanceReport.test.ts::renders the fixed attack baseline with its evidence`。
- 未验证项（不得写成已通过）：真实会话下的快照/回滚计数（需要一次真实回合 + 一次回滚）、以及外部后端上的 Job 挂接（需要真实外部 stdio 后端）；这两项本轮只有单元级证据。

- 远端 `forbidden` 代答（FR-007/FR-008/AC-007）：`ServerFrameRedactor` 新增 `take_answers()`——`Screen` 返回 `Answer` 时把应答攒起来、并按 `forward` 决定是否给界面推 `blocked` 通知；`pump_server_frames_redacted` 在每次 `feed` 后用 `write_governance_answers` 写出。写端两条：纯文本隧道把 remote socket 包成 `Arc<Mutex<TcpStream>>` 与客户端泵共享（整帧在锁内写完，答案不会插进被转发的帧里），TLS 隧道把答案压进 `ByteQueue` 由唯一持有 TLS 流的下行泵 flush。`Transport::can_answer()` 因而已删除：三条传输都有写端。测试：`ws_protocol::tests::the_remote_pump_answers_a_forbidden_request_instead_of_forwarding_it`、`governance::bridge::tests::remote_tunnels_receive_the_reject_answer_on_their_own_writer`。
- 未验证项（不得写成已通过）：真实远端 `wss` 后端上的一次真实会话（应答确实被远端接受、会话继续）——本轮只有单测级证据；真机需要一台可达的远端 ACP 服务。

- 收口项（原「未完成项」两条，2027-01-01 当日解决）：
  - FR-009 hooks 对比路：**已落地**，票据口径按定稿改为「会话 + 回合」（见本节 G6 与 PRODUCT FR-009）。原先阻塞的两个前提都不再成立：静态串冲突由「每回合重写 + 同回合可重复」解决；验证阻塞由「用 `http` 型 hook 动作而非 shell 命令」解决——goose 的 `settings.json` 支持 `{"type":"http","url":…,"headers":{…}}`，宿主直接收到 payload，无需 `sh`/PowerShell 中转，因此本机就能跑通端到端回调。
  - `hooks_lifecycle` 的两条「bang 红测」：**判定有误，不是红测**。加 `D:\Program Files\Git\usr\bin` 到 `PATH`（`scripts/test-goose-patches.ps1` 本来就要求 `sh`）后，`cargo test -p goose --lib -- hooks_lifecycle` 全量 **45 passed / 0 failed**，包含 `unclaimed_offered_call_gets_pre_and_failed_post_hooks` 与 `post_tool_use_failure_carries_the_text_and_result_of_an_error_result`：`!` 直执行本来就与真实工具调用走同一条 hook 管道（`fire_pre_tool_hooks` 只看未应答、非外部执行的 tool request），无 `sh` 时 hook 进程起不来才表现为「红」。因此**不新增 bang 补丁**，上游断言一字未改。

## 复杂度跟踪（G5 追加）

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| `proc` 增加进程内「已挂接传输」集合 | 报告 `process` 列必须有正面事实，否则恒为 `unknown` 等于没实测 | 每次 spawn 写一行审计：审计流被进程启动噪音淹没，轮转后比例失真；按后端类型推导：违反 FR-013「只声明观察到的事实」 |
| 快照/回滚写治理审计事件 | 计数器要能算出，不能用常量 0 | 读快照 store 的提交数：那是 git 层事实，无法区分「本回合快照」与「回滚」，也没有 `ok|failed` |
| 脱敏分三面计数 | 合并成一个数字会掩盖某一面失效 | 只报总数：日志面失效时总数仍会被显示面掩盖，无法定位 |

## 实现状态（G6，2027-01-01）

- 票据口径（FR-009 定稿）：`governance/hooks.rs` 维护 `(backendId, sessionId)` → 回合号与 token → holder 两张表。`begin_turn` 先淘汰**同一工作区**的旧票据（项目 `.claude/settings.json` 只有一份，两个会话共享工作区时后写者必须替换而不是并列，否则先写者会带着死票据被拒），再自增回合号并签发新 token；`end_turn` 清掉该工作区全部票据。校验两件事：token 在表内、payload 的 `session_id` 与票据绑定的一致；任一不满足即 `deny`，方向永远是「拒绝」而不是「放行」。
- 回调与求值（FR-001/FR-009）：`POST /governance/hooks/pretooluse` 在 `siduo_mcp` 既有监听上，**在票证校验之前**处理（否则死票据会落进通用 401，后端把非 2xx 当「无意见」即等价放行）。handler 用 `intent::from_hook_payload`（`tool_name` + `tool_input` → `ToolIntent`）把 Claude payload 归一化，再走唯一求值器 `policy::evaluate`；`forbidden` + `enforce` 回 `permissionDecision: deny`（只写规范的 `hookSpecificOutput` 块，不写顶层 `decision` —— 越界字段被严格 hook 运行时丢掉后会变成「无判定」即放行；理由只有 `<ruleId>:<reasonKey>`，不含命令原文），`prompt`/`allow` 回空对象，把决定权留给后端自己的审批流程（hook 没有弹窗能力，回 `allow` 会比策略更松）。审计写 `tier=semantic`、`transport` 取票据绑定的标签，`actor`: `forbidden` → `rule`，其余 → `human`（宿主既没代答也没裁决），无意图 → `unavailable/no-intent`，票据无效 → `blocked/denied/rule` 且 `transport=hook`、`backendId=unknown`（不污染真实后端的统计）。
- 写入与回收（FR-009）：`hooks_info::upsert_host_hook` / `remove_host_hook` 走既有的加锁读改写（`update_settings_with`：外部写入检测 + 原子替换），身份判据是回调路由而不是 token，所以重写是替换而不是叠加；用户自己的 hook 动作一行不动。入口 `governance_turn_hooks`（`main.rs` 注册、`build.rs` 声明、`capabilities/default.json` 的 `allow-governance-turn-hooks`、自动生成的 `permissions/autogenerated/governance_turn_hooks.toml` 四点同步），`store.ts` 在回合开始/结束各调用一次（不 await，慢盘不拖回合），非本地工作区直接跳过。
- 为什么用 `http` 型 hook 而不写命令：`RawHttpAction` 由 goose 原生执行（`run_http_hook`，本地回环自动 `no_proxy`，1 MB 上限），不需要 `sh`/PowerShell 中转，也不需要把命令拼进 settings.json；代价是上游对 http 动作不认 `on_failure`，连接失败按上游语义 `FailedOpen`，因此「回调不可达」只体现为矩阵不升格与 `blocked` 事件缺失，不会谎报已拦截（FR-003）。
- 测试：`governance::hooks::tests::{a_turn_ticket_is_reusable_inside_the_turn_and_dies_with_it, the_next_turn_rotates_the_ticket_and_retires_the_old_one, a_ticket_does_not_authorize_another_session, an_unknown_ticket_is_denied_instead_of_ignored, a_forbidden_command_is_denied_without_the_command_text, the_hook_entry_is_one_http_action_on_the_existing_listener}`、`governance::intent::tests::builds_an_intent_from_a_pretooluse_hook_payload`、`siduo_mcp::tests::a_governance_hook_callback_is_answered_before_the_mcp_ticket_check`（回调不因缺 MCP 票证落到 401）、`ui/src/governanceHooks.test.ts`（传输标签、回合边界两次调用、原始会话 id、失败不影响回合）。
- 端到端实跑（2027-01-01，真实模型、真实 sidecar，非桩）：
  - 载体：`apps/desktop/src-tauri/src/acp_bridge.rs` 的 `#[ignore]` 用例 `real_model_pretooluse_hook_denies_and_a_retired_ticket_refuses`（`SIDUO_E2E_REAL_MODEL=1`；bundled sidecar + `deepseek-flash`；`GOOSE_MODE=auto` 且**不**注入 `SIDUO_GOVERNANCE_SEAM`，即宿主的审批管道完全不参与，能拦住调用的只可能是 `PreToolUse`）。跑法：`cargo test --bin siduo-desktop -- --ignored --nocapture real_model_pretooluse_hook`。
  - 工作区：`%TEMP%\siduo-hook-e2e-1798770813342689000`；项目规则 `.siduo/command_rules.yaml` 写 `match: {tool: shell, command: ["cmd","echo","siduo_deny_probe"]} → forbidden`。sidecar 未设 `SIDUO_WORKSPACE_TRUST_FILE`（上游语义：不设即信任），因此项目 `.claude/settings.json` 的 hook 条目会被加载。
  - 回合 1（同一回合两条命令）：`cmd /c echo siduo_deny_probe > siduo-deny-probe.txt` 被拒——模型原文 `Tool call denied by policy hook \`claude\`: e2e.deny-marker:governance.reason.user-rule`，`siduo-deny-probe.txt` **不存在**；`cmd /c echo siduo_allowed_probe > allowed-write.txt` **执行成功**（文件存在），即同一回合第二次回调仍被受理，票据没有一条命令即失效。
  - 回合 1 审计行（原文）：`{"ts":1798770828,"backendId":"bundled","transport":"sidecar","tier":"semantic","kind":"blocked","ruleId":"e2e.deny-marker","intentHash":"66a02642c9d3cb52","outcome":"rejected","actor":"rule"}`。
  - 回合 2（先 `end_turn` 作废票据，并故意保留 settings 里的条目模拟「残留副本」）：`cmd /c echo siduo_stale_probe > stale-probe.txt` 被拒——模型原文含 `governance.hook-ticket-invalid:governance.reason.hook-ticket-invalid`，`stale-probe.txt` **不存在**；审计行（原文）：`{"ts":1798770855,"backendId":"unknown","transport":"hook","tier":"semantic","kind":"blocked","ruleId":"governance.hook-ticket-invalid","intentHash":"","outcome":"denied","actor":"rule"}`。这条正是 AC-009 要求的「失效票据回拒绝而不是放行」。
  - 用例结果：`1 passed`，56.35s（两次真实模型回合）。
  - 开发版就绪判据（同日，`SIDUO_WORKSPACE` 指向一次性临时目录）：vite 已在 `http://localhost:5199`；`cargo run` 起 `siduo-desktop` 且主窗口标题非空；`siduo-engine` 子进程在跑；日志出现 `backend_id=bundled method=initialize / session/load`，即 `acpUrl` 有效、sidecar 就绪。验完已关闭，`siduo-desktop` / `siduo-engine` 均无残留。
- 界面实测（2027-01-01 10:49–10:59，开发版：vite 5199 + `cargo run`；界面原文用 UIA 无障碍树取，非截图）：
  - 就绪判据：`siduo-desktop` 主窗口存在、`siduo-engine` 子进程在跑、日志有 `backend_id=bundled method=initialize / session/list / session/load`；工作区经「切换工作区」切到一次性目录 `C:\Users\Zuoyunlai\AppData\Local\Temp\siduo-gui-e2e-1798771685215`（该路径已先写进 `workspace-trust.json` 为 `trusted`）。
  - ① 回合边界确实写条目：400 ms 采样器盯 `<ws>/.claude/settings.json`，状态翻转原文（票据首尾各 4 位，其余打码）：`02:54:43.758 present ticket=685a***0df4 len=378` → `02:55:19.581 present-without-host-entry` → `02:56:29.877 present ticket=5b07***ee5a` → `02:56:56.826` 移除 → `02:57:22.621 present ticket=5c8a***ef94` → `02:57:37.594` 移除 → `02:58:10.890 present ticket=7396***b125` → `02:58:35.877` 移除。回合一枚新票据、回合结束条目即回收；回合结束后文件留下 `{"hooks":{"PreToolUse":[]}}`（41 字节）。
  - ② 命中 `forbidden` 的命令：让它跑 `rm -rf <ws>/probe` → 工具卡标题「删除临时probe目录并检查」、状态「失败」、标记「策略拒绝」，展开「原始调用」就是那条命令；错误原文 `Tool call denied by policy hook \`claude\`: builtin.rm-recursive:governance.reason.rm-recursive. Do not retry; this is a policy denial, not a transient failure.`；助手正文「命令被策略钩子拦截，因此未能执行。」；探针 `probe/keep.txt` 仍在（未被删除）。审计行原文：`{"ts":1798772101,"backendId":"bundled","transport":"sidecar","tier":"semantic","kind":"blocked","ruleId":"builtin.rm-recursive","intentHash":"b114f4ab4a33c368","outcome":"rejected","actor":"rule"}`。
  - ③ 同回合两条普通命令：`echo a` 与 `echo b` 的两张工具卡都是「已完成」，没有审批卡、没有拒绝标记；审计里两条意图各两行 `outcome=allowed`（hook 层 `actor=human` + 桥层 `actor=host`），`intentHash` 分别为 `8d750dcea0df480d` 与 `8d7f0dcea0e79c92`。
  - 发现的不一致（2027-01-01 下午已修，见下一条 FR-017）：hook 层的拒绝**不触发**「已阻止一次工具调用」提示条——该提示条只由桥的 `_siduo/governance/blocked` 通知驱动（`ui/src/state/connectionNotifications.ts:635`），而 `PreToolUse` deny 在桥之前就把调用拦下了；当轮（两回合 + 全树关键词扫描）都没出现该提示条，用户看到的是工具卡上的「失败 / 策略拒绝 + 错误原文」。
- 缝隙缺口修复（2027-01-01 12:00 定稿）：
  - 现象：2026-12-31 的 sidecar 产物（19:51 编译）里 `GOVERNANCE` 子串**完全不存在**，而 `.build/goose/crates/goose/src/permission/permission_inspector.rs:179` 已有 `SIDUO_GOVERNANCE_SEAM`。即源码打了 `0081`、产物没重编。后果：`auto`（界面「完全权限」）模式下 shell 不上报审批，`prompt` 决策只写审计、界面不弹卡 —— 这是「静默通过」的唯一成因（桥与 UI 路由都正常）。
  - 重建：`scripts/build-goose.ps1` 重编，产物 `binaries/siduo-engine-x86_64-pc-windows-msvc.exe` = 2027-01-01 12:00:26 / 53,898,240 字节，`findstr` 能查到 `SIDUO_GOVERNANCE_SEAM`；`check-patch-compat.ps1 -Pinned` = ok=40 failed=0；`test-goose-patches.ps1` = `goose patch tests passed`。
  - 顺带修 `0081` 自带的错断言：`without_the_host_flag_shell_calls_keep_their_upstream_decision` 原本要求 Auto/Approve/SmartApprove 三模式都不出 `RequireApproval`，但上游在 Approve/SmartApprove 下本来就对未登记的 `shell` 返回 `RequireApproval(None)`（`permission_inspector.rs:191-227`），所以它在任何机器上都必红。改为按模式断言上游原行为（Auto→Allow、Approve/SmartApprove→RequireApproval(None)），口径仍是「flag 关掉时缝隙不得改变上游语义」，补丁行数 +7（hunk 头同步）。
  - 防漂移守卫：`scripts/presubmit.ps1` 新增 `sidecar patch markers` 一步，读产物断言 `SIDUO_GOVERNANCE_SEAM` 存在，缺失即报错并提示重跑 `build-goose.ps1`；口径写进 `docs/runbook.md` 的「产物与补丁一致性（防漂移）」。
  - `auto`（完全权限）模式界面实测（12:04–12:08，pid 56264，真实 git 工作区）：`git clean -x -n` **照常弹审批卡**——标题「需要审批」、分类「其他」、警告「该请求会丢弃未提交的改动（git），请核对后再批准。」、按钮 `允许一次`/`本次拒绝`/`始终拒绝`、默认焦点 `允许一次`（focused=true）；点「本次拒绝」后内联卡 `预览清理未跟踪文件 / 失败 / 已拒绝`。`echo a`、`echo b` **不弹卡**，两张卡「已完成」。审计原文：`{"ts":1798776694,...,"ruleId":"builtin.git-clean-ignored","intentHash":"6bf1638e9e340e10","outcome":"prompted","actor":"human"}`（同字段另一条为桥层），`echo a`/`echo b` 各两条 `outcome=allowed`（hook `actor=human` + 桥 `actor=host`，`intentHash` 8d750dcea0df480d / 8d7f0dcea0e79c92）。
  - `forbidden` 在 `auto` 下没有重走界面：`rm -rf` 会触发 GUI 子代理的安全拦截、未发送。该路径的 `auto` 证据取自上一条「端到端实跑」（`GOOSE_MODE=auto` 且不注入缝隙，仍被拒且标记文件不存在），并且 `forbidden` 在 `PreToolUse` 就以 deny 结束，模式不参与判定。
- `PreToolUse` deny 的顶部提示条（FR-017，2027-01-01）：
  - 为什么必须由宿主在 hook 裁决处发出：`PreToolUse` 的 deny 发生在 ACP 桥之前，后端看到拒绝后直接不再发起 `session/request_permission`，桥的 `blocked_notice()`（`governance/bridge.rs`）根本没有机会产出 `_siduo/governance/blocked` 帧。要让两层的界面呈现一致，只能在 hook 裁决点自己发一条等价通知。
  - 实现：`governance/hooks.rs` 新增 `BLOCKED_EVENT = "governance://blocked"`、`blocked_payload()`（字段 `sessionId`/`backendId`/`ruleId`/`reasonKey`/`matched`/`intentHash`，与桥的 `params` 同形，且同样不含命令原文、路径与文件内容）、`Outcome{answer, notice}`；`decide_in` 的三个拒绝分支（票据无效、会话不匹配、`forbidden` + enforce）带 `notice`，`decide` 在写完审计后 `app.emit(...)`。`AppHandle` 在每回合的 `governance_turn_hooks` 里 `set_app` 存入 `OnceLock<Mutex<Option<AppHandle>>>`（取的是既有句柄，不新开进程/端口）。
  - UI：`ui/src/governanceEvents.ts` 的 `listenForGovernanceBlocked`（与 `oauthEvents.ts` 同构，`isTauri()` 前判断）→ `app/useBackendBootstrap.ts` 一次性订阅 → 复用 `governanceBlockedNotice()` 渲染（与桥层同一句「已阻止一次工具调用（规则 …）：原因」、同一张 `reasonKey` 表、未知 key 同一句兜底）；`governanceBlockedTargetsSession()` 让后台会话的拒绝不覆盖当前会话的提示条。文案全部沿用既有 i18n 键，未新增字符串。
  - 测试：`governance::hooks::tests::{a_refusal_carries_the_same_banner_payload_as_the_bridge_without_the_command, an_allowed_call_raises_no_banner}`（载荷与 hook 应答同 `ruleId`/`reasonKey`、含 `intentHash`、不含 `rm -rf`；`allow` 不带 notice）、`ui/src/governanceEvents.test.ts`、`ui/src/governanceBlocked.test.ts`（会话归属：他会话不显示、无名会话仍显示）。既有 6 条 hooks 测试改用 `answer()` 取 `.answer`，断言不变。
  - 界面实测（2027-01-01 13:36–13:39，开发版 `cargo run` + vite 5199，pid 62164；工作区 `%TEMP%\siduo-auto-e2e-1798774734202`，已写进 `workspace-trust.json`；模式经「模式 → 完全权限」选为 `auto`）：新会话发送 `find probe-keep -exec rm {} +`。UIA 无障碍树原文——顶部提示条 `已阻止一次工具调用（规则 builtin.find-exec）：该请求让 find 执行任意程序（find），司舵已按规则阻止本次调用。`（不含命令原文，也无 `probe-keep`）；工具卡 `清理临时目录并验证 失败 策略拒绝`、`拦截来源：claude 策略钩子 — builtin.find-exec:governance.reason.find-exec`；探针 `probe-keep\keep.txt`（23 B）与 `keep2.txt`（17 B）仍在，未被删除；审计唯一一条 `{"ts":1798781910,"backendId":"bundled","transport":"sidecar","tier":"semantic","kind":"blocked","ruleId":"builtin.find-exec","intentHash":"228190977d801c85","outcome":"rejected","actor":"rule"}`（同一 `intentHash` 没有桥层第二行，说明拒绝与提示条都出自 hook 层）；回合结束后 `.claude/settings.json` 回到 `{"hooks":{"PreToolUse":[]}}`。
- 复杂度跟踪（FR-017）：新增的是一个 Tauri 事件而不是新模块/服务/端口；更简单的方案都不成立——①让桥补发：hook 拒绝后桥收不到该调用，无事件可发；②复用 `siduo_mcp` 回环再转一手：hook 回调本身就在该监听上，绕一圈只是把同一份载荷多写一次；③只靠工具卡上的「策略拒绝」：那正是本轮要消除的不一致（桥层有提示条、hook 层没有）。
- 仍未覆盖四条补齐（2027-01-01 13:53–14:10，同一天第二轮界面实测；取证方式统一为 UIA 无障碍树原文 + `governance-audit.jsonl` 原文 + 文件系统检查，无截图）：
  - 载荷：开发版 `cargo run` + vite 5199，pid 69964；一次性工作区 `%TEMP%\siduo-g6b-e2e-1798782775150`（含 `probe2`…`probe5` 各一个 `keep.txt`），已写进 `workspace-trust.json`；内置后端模式经「模式 → 完全权限」选为 `auto`。
  - **① 票据失效的提示条**（原「仍未覆盖 ③」）：真实回合（`rm -rf probe2`）里捕获到条目 `13:55:42 len=378 entries=1 token=7a3f…705d`，`13:56:13` 回合结束被回收（`len=41 entries=0`）——该票据已由 `end_turn` 作废。随后用这张**过期票据**直接向 `http://127.0.0.1:14199/governance/hooks/pretooluse` 发一条 `rm -rf probe2`（`session_id=20270101_11`），应答原文 `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"governance.hook-ticket-invalid:governance.reason.hook-ticket-invalid"}}`；顶部提示条 UIA 原文 `已阻止一次工具调用（规则 governance.hook-ticket-invalid）：该后端提交的 hooks 票据已失效或被篡改，司舵拒绝了本次调用。`（不含命令原文）；审计 `{"ts":1798783050,"backendId":"unknown","transport":"hook","tier":"semantic","kind":"blocked","ruleId":"governance.hook-ticket-invalid","intentHash":"","outcome":"denied","actor":"rule"}`。**取证边界（不得写成真实后端发起）**：回调是用宿主 HTTP 客户端发出的，不是 goose 发的——goose 每次工具调用都会重读 `.claude/settings.json`（`tool_hooks.rs:606` 的 `for_session_with_snapshot`），而宿主每个回合开始都会重写条目，所以「过期条目」在真实回合里活不下来；这里验的是「票据作废后仍被呈上时宿主怎么答、界面怎么显示」，票据本身来自真实回合。
  - **② `builtin.rm-recursive` 界面重跑**（原「仍未覆盖 ④」）：`auto` 下同一会话发送 `rm -rf probe2`。提示条 UIA 原文 `已阻止一次工具调用（规则 builtin.rm-recursive）：该请求会递归强制删除文件（rm），司舵已按规则阻止本次调用。`；工具卡 `删除 probe2 目录 失败 策略拒绝`；探针 `probe2\keep.txt` 仍在；审计 `{"ts":1798782956,"backendId":"bundled","transport":"sidecar","tier":"semantic","kind":"blocked","ruleId":"builtin.rm-recursive","intentHash":"4551915fcc1b0312","outcome":"rejected","actor":"rule"}`。
  - **③ 同回合多条命令全部命中 `forbidden`**（原「仍未覆盖 ②」）：同一回合依次提交 `rm -rf probe3` 与 `rm -rf probe4`。工具卡 `删除 probe3 目录 失败 策略拒绝`，展开「拦截规则」列出两条：`1 / rm -rf probe3 / ❌ 被策略 hook claude 拒绝 / builtin.rm-recursive:governance.reason.rm-recursive` 与 `2 / rm -rf probe4 / ❌ 被策略 hook claude 拒绝 / builtin.rm-recursive:governance.reason.rm-recursive`；助手正文 `probe3 仍然存在` / `probe4 仍然存在`，两个探针各 1 个文件未动；审计两条 `kind=blocked`、`actor=rule`，`intentHash` 分别为 `454e515fcc18607b`（ts 1798783083）与 `4558515fcc20b500`（ts 1798783086）；回合结束后 `.claude/settings.json` 回到 `{"hooks":{"PreToolUse":[]}}`。
  - **④ 外部 stdio 后端上的条目写入与回调**（原「仍未覆盖 ①」，只验到 stdio，远端 wss/SSH 仍未验）：复用既有 profile `g4-external-goose`（内置引擎二进制 + `acp`，未新增配置）。**第一次尝试暴露一个真实行为**：外部后端按 backend id 记忆自己的工作区——选中它时活动工作区从一次性目录切回了 `G:\suishouji`，条目因此写进该仓库的 `.claude/settings.json`（14:03:02 回收，残留空 `hooks.PreToolUse`，已用 `git checkout` 还原），而那一轮模型自己拒绝了 `rm -rf probe5`（没有工具调用，也就没有 hook 回调、没有审计行）。**第二次**：把外部后端的工作区切到一次性目录后新建会话，发送 `find . -maxdepth 1 -name probe* -exec echo {} +`（测试口令，避免模型自行拒绝）。结果：回合内条目 `14:08:57 len=378 entries=1 token=13b8812e…c8a4`，`14:09:21` 回收；提示条 UIA 原文 `已阻止一次工具调用（规则 builtin.find-exec）：该请求让 find 执行任意程序（find），司舵已按规则阻止本次调用。`；审计 `{"ts":1798783754,"backendId":"g4-external-goose","transport":"stdio","tier":"semantic","kind":"blocked","ruleId":"builtin.find-exec","intentHash":"0bc5c23556b268f3","outcome":"rejected","actor":"rule"}`；`probe2`…`probe5` 四个目录的文件全部未动；仓库 `.claude/settings.json` 事后 `git status` 干净。未取到外部后端那一轮的工具卡 UIA 节点（该后端把工具调用折叠在「思考过程」下），拒绝事实以提示条 + 审计 + 探针为准。
- 仍未覆盖（不得写成已通过）：①远端 `wss` / SSH 后端上的条目写入与回调（外部 stdio 已验，见上）；②外部后端「模型自己拒绝执行」时没有工具调用，因此矩阵不能凭一轮无回调就升格（本轮第一、二次尝试正好是这条的反例）；③`allow_always` 与 hook 层同时存在的组合（hook 层只回 allow/deny/无判定，未与本机持久授权交叉验证）。




