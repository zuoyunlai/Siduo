# 工具调用治理网关方案（2026-12-30）

- 状态：待评审（本文件只定义方案与规格落盘计划；不含任何代码改动）
- 性质：实施计划（按宪法「计划与任务」约定放在 `docs/superpowers/plans/`）
- 关联决策：[ADR 0011](../../adr/0011-tool-invocation-governance-gateway.md)（已采纳，取代 ADR 0008/0009 的部分决策）、[ADR 0008](../../adr/0008-acp-bridge-security-baseline.md)（已被 0011 取代）、[ADR 0009](../../adr/0009-backend-contract-layers.md)（已被 0011 取代）、[ADR 0007](../../adr/0007-acp-backend-transport-modes.md)、[ADR 0010](../../adr/0010-host-owned-assets-backend-adapters.md)
- 关联规格（修订）：[`command-policy`](../../specs/command-policy/PRODUCT.md)、[`workspace-trust`](../../specs/workspace-trust/PRODUCT.md)、[`backend-contract`](../../specs/backend-contract/PRODUCT.md)、[`multi-backend`](../../specs/multi-backend/PRODUCT.md)、[`external-backend`](../../specs/external-backend/PRODUCT.md)、[`integrated-terminal`](../../specs/integrated-terminal/PRODUCT.md)、[`differentiation-visibility`](../../specs/differentiation-visibility/PRODUCT.md)、[`remote-workspace`](../../specs/remote-workspace/PRODUCT.md)
- 关联规格（新增，见 §12）：`docs/specs/tool-governance-gateway/`、`docs/specs/backend-credential-broker/`
- 事实基线：`patches/goose/*.patch` 42 个（`patches/goose/capability-map.json`，v1.64.0；其中私有进程内 27 个 / +16,288 / −1,037 行，见 `scripts/patch-weight-baseline.json`）；`apps/desktop/src-tauri/src/bridge_policy.rs:61` 18 条硬编码高危命令；`ui/src/backendContract.json` 契约 1.0.0（4 个桥层能力 + 7 个深度能力）
- 既有实现基线（评审核对，方案里不得当"新增"）：git 封装 `platform.rs:139`（`git_command`）已固定 `-c core.fsmonitor=false`、`-c log.showSignature=false` 与 `GIT_CONFIG_NOSYSTEM=1`，`snapshots.rs:162` 已在用；Job Object 有**两个**创建点（`platform.rs:699` 的 `keep_child_alive_with_app`、`terminal.rs:839` 的自建 Job），当前都只设 `KILL_ON_JOB_CLOSE`；`payload_policy.rs:354-358` 的测试硬编码 `deepCapabilities == 7` 与 `version == "1.0.0"`；`patches/goose/capability-map.json:3` 的 `contractVersion` 必须与清单相等（`check-backend-contract.mjs:128`）。

## 执行约定

- 用户可见行为变更先改 `docs/specs/<id>/{PRODUCT,TECH}.md`，再写代码（宪法 I）。本方案第 12 节给出规格落盘清单，未落规格前不开始实现。
- 每批结束 `scripts/presubmit.ps1` 全绿；不跳过 hook、不注释失败测试（宪法 II）。
- 安全边界只收紧不放宽；网关不提供用户级关闭开关（宪法 III）。回滚以发布为单位。
- 不新增后台服务；若确需独立网关进程，必须在对应 `TECH.md` 的「复杂度跟踪」记录更简单方案为何不够（宪法 IV/VII）。本方案默认不引入。
- 新增文案走 `t()`，中英成对；拒绝原因若进入模型上下文，属于模型可见面变更，需 `docs/evaluation/` 证据（`docs/model-visible-surface.md`）。
- 规模估算：S ≤ 0.5 天；M 1–2 天；L 3–5 天（单人）。

## 一句话方案

把"治理由 goose 进程内补丁提供"改为"治理由宿主进程内的工具调用治理网关提供"：网关复用已有回环 ACP 桥、MCP 凭据注入、回环 HTTP 代理与 Job Object，在语义层（审批裁决 / CLI hooks / MCP 代理）、进程层（Job 限额、受限令牌、可选目录 ACL）、事后层（快照、diff、回滚、审计）三层对四类后端施加同一套判据；goose 补丁退化为"上报缝隙"，其余后端按可达深度如实分档。

---

## 1. 目标与非目标

### 目标

1. 同一条命令/工具调用，在内置 goose sidecar、外部 stdio 后端、远端 wss 后端、终端托管后端上得到**同一条规则、同一个决策**；决策差异只来自"该后端在某一层不可达"，而不是"某后端没实现"。
2. 用户可见的保护矩阵从"三类后端 × 一个结论"变成"后端 × 三层深度"，每一格可验证、可解释、可回退（完整 / 部分 / 仅事后兜底 / 不可用）。
3. 密钥只由宿主读取与投放：外部后端拿到的是短期票据、声明过的环境变量或回环代理地址，而不是可以直接复制的长期密钥。
4. 脱敏、命令策略、路径围栏从"多处手写一致"收敛为"单一来源 + 生成/校验"，消除三处同规则与两套命令匹配。
5. 跨后端统一审计，并能导出一页可对外展示的保护报告（含攻击样本结果与拦截记录），不含密钥、prompt 正文与文件内容。
6. 补丁预算获得结构性下降路径：治理类求值逻辑迁出后 `0006`/`0076`/`0035` 可删除（补丁数 27 → 24，新增行 −2,508），`0048` 可拆回按主体瘦身、`0052` 只删重复判定（进程内过滤必须保留）。新增行维度仍不达标，见 §9.2 统计。

### 非目标

1. **不做完整沙箱**：不承诺文件系统级隔离、不承诺网络出站白名单、不承诺阻断所有编码执行与解释器内嵌（与 `command-policy` 现有非目标一致）。
2. **不承诺撤回已进入模型上下文的内容**：外部后端自带 MCP、直连网络、终端托管的原始输出一旦进入其模型请求，网关无法追溯改写（ADR 0008 的这一结论保留，只重述可中介部分的边界）。
3. **不接管远程主机的执行**：SSH / 远端 wss 在远端用户权限内执行，网关只在本地侧裁决审批、注入凭据、记录审计，不做远端进程控制。
4. **不给外部 CLI 打补丁**，不要求外部后端实现司舵私有协议；hooks 与审批只在对方原生支持时生效。
5. **不新增常驻后台服务**；默认形态是宿主内模块，CLI hooks 回调复用既有 `siduo_mcp` 回环监听（同一端口、独立秘密路径与一次性票据），不新开监听端点。
6. **不重写现有资产/会话/信任数据格式**；规则文件向后兼容读取。

---

## 2. 要推翻的既有决策（逐条引用）

| 编号 | 既有条目（原文要点） | 现状问题 | 本方案的改判 | 保留部分 |
|---|---|---|---|---|
| D-1 | ADR 0008「背景」：桥"只能看到和修改 ACP JSON-RPC 消息"，"不承诺桥层等价于 goose 进程内保护" | 结论被扩大成"桥不能裁决"，实际桥持有审批应答权、凭据注入、父进程句柄 | 桥可裁决：审批应答、hooks 回调、MCP 代理三处确定性执行 | "不等价于进程内"仍有效：模型上下文与子进程环境的原始内容仍由后端进程决定 |
| D-2 | ADR 0008 决策 1：桥层只做审批路由 / 方法级审计 / 落盘面脱敏 / 用量；"在桥层对 permission 请求做策略提示或阻断"只列为第二批候选 | 现状 `bridge_policy.rs` 只提示 + 移除 `allow_always`，不阻断 | 策略裁决升为桥层一等职责：forbidden 直接拒绝、prompt 转发；allow **仅内置 goose 自动放行**，外部/远端后端保留人工审批（§5.3） | 审计粒度仍不含请求参数 |
| D-3 | ADR 0008 决策 5：未信任工作区与命令策略在外部后端"只能依赖桥层可观察的部分" | 用户以为外部后端"什么都不管" | 语义层 + 进程层对本地子进程可达；远程不可达部分如实标注 | 远程/终端托管的残余风险继续如实声明 |
| D-4 | ADR 0008 备选方案：「把司舵做成强制网关或沙箱……否决」 | 否决理由把"网关"和"完整沙箱"绑在一起 | 改判为采纳"强制网关"，范围限定为三层可达面；"沙箱"仍否决 | 本机执行模型下不能完整拦截的结论保留 |
| D-5 | ADR 0008 决策 2/4 与 ADR 0009 决策 1：深度能力"只能存在于 goose 进程内"，桥层不得冒充 | 治理类能力被错误归入"只能进程内" | 治理类（策略、凭据、审计、事后快照）迁到网关；真正不可替代的（模型上下文前置脱敏、子进程 env 清理、hooks/技能/代理语义）留进程内 | 能力清单、三态呈现、补丁记账与预算口径不变 |
| D-6 | ADR 0009 决策 2：「深度能力的边界固定为'进程内且司舵私有'的一格」 | 把"司舵私有"与"进程内"绑死 | 改为"司舵私有"即可，"进程内"只在技术上必须时成立 | 私有逻辑不得外包给上游 |
| D-7 | ADR 0009 决策 3：最终形态"上游 tag + 缝隙补丁 + 司舵第一方扩展" | 第一方扩展默认落在 goose 进程内 | 形态保留，执行位置改为网关；缝隙补丁只负责"上报"与"进程内不可替代项" | "按子系统治理、逐主题上游化"路线不变 |
| D-8 | ADR 0009 备选方案：「把深度能力全部下沉到桥层：否决」 | 一刀切否决，导致治理覆盖率无法提升 | 改为"按能力分档下沉"，逐能力给出可达深度与残余风险 | 桥层仍无法观察进程内事件（prompt hook、compaction、子代理生命周期）这一事实不变 |
| D-9 | `docs/product-strategy.md`「不做 / 少做」：**沙箱承诺** | 措辞会被读成"连最小进程控制也不做" | 明确区分：不做沙箱承诺；做最小进程控制（Job 限额、受限令牌、可选 deny-ACE），并在文案标注"不是沙箱" | 不做完整沙箱、不做配额池 |
| D-10 | `external-backend` 非目标："为外部智能体提供沙箱、权限隔离或资源配额" | 与 D-9 同源 | 改为"提供最小进程控制，不提供沙箱"；`NFR-002` 的 Job Object 语义扩展 | 不做资源配额售卖、不做网络隔离 |
| D-11 | `multi-backend` 非目标：「不提供沙箱，不承诺强制拦截第三方后端内部的工具调用；不承诺终端托管后端具备与结构化 ACP 后端相同的审批、脱敏与能力探测」 | 与 D-9/D-10 同源，且容易被读成"外部后端什么都不做" | 改为「不提供沙箱；语义层只在后端请求审批或支持 hooks 时生效，进程层与事后层对本地子进程可达」；"第三方后端进程内部"的不承诺保留 | 终端托管不承诺等价于结构化审批 |
| D-12 | `differentiation-visibility` FR-004/AC-004 与 `ui/src/components/BackendProtectionNotice.tsx`：矩阵按「桥基线 / 仅内置 goose 补丁 / 不保障」三类展示 | 三类口径无法表达"同一后端在不同层深浅不同"，还把治理错误归到"补丁还是桥" | 改成"后端 × 三层深度"；组件三个模板按层重写（§4.4、§12.2） | 「不保障项必须如实标注」的要求保留 |

> 引用方式遵循 `docs/adr/README.md`：ADR 结论不直接在原文改写，用 ADR 0011 取代并在双方状态里互相链接（本次已在 0008/0009 的状态区加"取代关系"）。

---

## 3. 架构：网关在进程模型中的位置

### 3.1 现状进程模型（事实）

```
Tauri 宿主进程（Rust）
├── 回环 ACP 桥  acp_bridge.rs:113      Upstream::{Sidecar, ChildStdio, RemoteWs}  (acp_bridge.rs:71)
│     ├─ payload_policy.rs:203          帧脱敏 + bridge_policy 注解
│     └─ credential_pipeline.rs:273     MCP 凭据注入 / siduo MCP 注入 / 方法级审计
├── sidecar 子进程  goose serve（回环端口 + run secret）
├── 外部 stdio 子进程（宿主是父进程，Job Object: platform.rs:699）
├── 终端 ConPTY 子进程（terminal.rs:839，自建 Job，未走 platform 的 helper）
├── 回环 HTTP 服务（各自绑定 127.0.0.1）
│     ├─ secret_broker.rs:114           按名取密钥（Bearer，仅注入 sidecar: goose.rs:931-933）
│     ├─ mcp_oauth_proxy.rs:1           OAuth MCP 回环代理（按请求注入 token）
│     └─ siduo_mcp.rs:47                14 个工具，一次性 caller token，TTL 10 分钟
└── 宿主服务：workspace_trust.rs、snapshots.rs、audit.rs/audit_log.rs、redaction.rs
WebView ──(ws://127.0.0.1:port/acp, 一次性票据)──> 回环 ACP 桥
```

### 3.2 目标形态

**新增一个宿主内模块 `apps/desktop/src-tauri/src/governance/`，不新增进程、不新开监听端点**；它把自己插进桥的四条既有管道（上行请求、下行响应、审批双向、观察事件），并把结果写给既有快照与审计。**CLI hooks 的回调端点不做新监听**：复用 `siduo_mcp` 既有的回环监听（同一端口、独立秘密路径 + 一次性票据），只加一条路由与 scope 校验（登记见 §12.4 复杂度跟踪）。

```
                        ┌──────────────── governance/（新模块，宿主进程内） ───────────────┐
会话/工具意图 ─────────>│ intent.rs   归一化意图（backend, thread, tool, command, paths）   │
                        │ policy/     规则求值器（单一裁决点，forbidden>prompt>allow）      │
                        │ fence.rs    路径围栏（复用 platform.rs:300/323 的 handle 校验）    │
                        │ credential.rs 凭据网关（取代 secret_broker 的全局 token）          │
                        │ proc.rs     进程层（Job 限额 / 受限令牌，无目录 ACL）           │
                        │ audit.rs    统一审计流（与 audit.rs/audit_log.rs 合并视图）        │
                        │ report.rs   一页保护报告                                            │
                        └───────────────┬───────────────────────────┬─────────────────────┘
                                        │ 裁决                        │ 观察
                    acp_bridge（复用）  │                             │      snapshots.rs（复用）
                    ├ 上行 client→server 请求/应答                    │      按回合 checkpoint / diff / undo
                    ├ 下行 server→client 请求/通知                    │      （ui/src/snapshots.ts 已后端无关）
                    └ 审批 session/request_permission 双向             ┘
```

### 3.3 复用 / 新增对照

| 能力 | 复用（不改语义） | 新增或改造 | 说明 |
|---|---|---|---|
| ACP 流量与审批 | `acp_bridge.rs` 四条管道、`Upstream` 三态 | 在 `payload_policy.rs` 的 transform 前后加治理钩子 | 不改变桥的票据、限流、心跳、空闲回收 |
| 高危命令识别 | — | `bridge_policy.rs` 的 18 条与 git/find 结构化检查迁为**内置规则数据** | 删除第二套匹配逻辑（去重见 §5.4） |
| MCP 凭据 | `credential_pipeline.rs`、`mcp_secrets.rs`、`mcp_registry.rs` | `governance/credential.rs` 统一入口 | 现有 `(${secret:...})` 重写、grant、target hash 语义不变 |
| OAuth / provider 代理 | `mcp_oauth_proxy.rs` | 同模式扩到 provider base URL（阶段 G2） | 只对支持自定义 base URL 的供应商 |
| 密钥 broker | `secret_broker.rs` 的 HTTP 形态与常量时间比较 | 从"全局 token"改为"per-backend/会话票据 + scope" | 复用 `siduo_mcp.rs` 的 `CallerScope` 设计 |
| 进程控制 | `platform.rs:699` Job Object（stdio/SSH/远程 fs 用）、`terminal.rs:839` 自建 Job | 先合并两个创建点再加限额；受限令牌分 G3b 单独做 | 不改原子替换与单实例逻辑 |
| 快照 | `snapshots.rs`（每回合 checkpoint、100 上限、`SNAPSHOT_LOCK`）、`ui/src/snapshots.ts` | 只补终端托管路径（它不走 ACP 回合）与"网关观察点"的关联说明 | 触发已与后端无关；远程由 `require_local_scope` 拒绝并说明原因 |
| 审计 | `audit.rs`（方法计数）、`audit_log.rs`（宿主事件） | 新增 `governance-audit.jsonl`（决策级），三者统一视图 | 不把请求参数写入任何审计面 |
| 终端托管 | `terminal_backend.rs`（结构化能力全 false） | 只加"事后层"接入与矩阵文案 | 语义层对它零可达，必须如实呈现 |

**与 `AcpBridge` 的关系**：网关是桥的策略依赖，不是桥的替代。桥保持"唯一入口 + 唯一票证"不变量；网关只提供纯函数式裁决（输入意图、输出决策与原因），I/O（快照、审计落盘、凭据读取）由网关自己持有，避免桥的帧泵阻塞。**但裁决结果要被执行**：`forbidden`/`allow` 需要桥代客户端向 upstream 写一条应答，这**不是纯函数**，由桥在审批双向管道内完成（复用既有的 server request id 跟踪与写端），网关不持有管道写端。这一点在 §4.1、§5.3 与 `tool-governance-gateway/TECH.md` 的"现状代码"里要写清。

**与 `TerminalBackend` 的关系**：终端后端没有结构化协议，网关只能通过 ①进程层（Job/令牌）②事后层（快照 + 审计 + 终端输出脱敏）介入。保护矩阵固定标为"语义层不可用"，不得因为"有一个网关"就把它标成"已治理"。

**与 `siduo_mcp` 的关系**：`siduo` MCP 是宿主自有服务器，网关在它的工具分发前加同一套策略（工具名 + 参数归一化为意图）。`siduo_mcp` 的 caller token/`CallerScope` 机制直接复用为凭据票据的形态参考，不另造一套令牌体系。

---

## 4. 三层拦截怎么落地，以及每类后端能拦到什么深度

### 4.1 语义层

| 通道 | 落地方式 | 依赖 | 失败行为 |
|---|---|---|---|
| ACP 审批裁决 | 桥在转发 `session/request_permission` 后由网关求值：`forbidden` → 以 ACP 语义回复拒绝选项并附原因；`prompt` → 下发给 UI 并在 `_meta.siduo.governance` 附规则原因、移除 `allow_always`（沿用 `bridge_policy.rs:176` 的做法）；`allow` → **仅内置 goose** 自动选 `allow_once`，外部/远端仍走 `prompt` 人工审批 | 后端实现 ACP 审批 | 求值失败或超时 → 一律 `forbidden`（fail-closed），原因 `policy-load-error` / `governance-timeout`；**若上游 `options` 里没有 `reject_*`**，桥回一条 JSON-RPC error（"无可用拒绝选项"）并向 UI 推 `blocked` 通知，不得把请求转成"只能允许" |
| CLI hooks | 宿主为支持 hooks 的后端写/维护 `PreToolUse`（Claude Code 为 `.claude/settings.json`，已有 `host-hooks` 管理面），hook 回调宿主**既有** `siduo_mcp` 回环监听上的独立秘密路径（一次性 + 短期票据）得到 allow/deny | 后端原生支持 hooks | hook 不存在或调用失败 → 该后端语义层降为"不可用"，矩阵如实标注；"deny 已送达 ≠ 后端一定会遵守"（§11.4 第 3 条） |
| MCP 代理 | 宿主注册表注入的 MCP 条目、`siduo` MCP 工具调用在宿主侧先过策略；`${secret:...}` 解析与 target hash 校验沿用 `mcp_secrets.rs` | 条目由宿主注入 | 未注入（后端自带 MCP）→ 不可代理，标"不可用" |
| 工具结果回传（可中介部分） | 宿主代理的 MCP 响应在返回后端前脱敏；这是唯一"模型上下文前"的宿主侧位置 | 同上 | 后端直连网络 → 不可中介 |

### 4.2 进程层

| 控制 | 具体做法 | 作用范围 | 诚实边界 |
|---|---|---|---|
| Job Object 限额 | 先把两个创建点（`platform.rs:699` 与 `terminal.rs:839`）合并为单一 `platform::job_for(child)`，再加 `JOB_OBJECT_LIMIT_ACTIVE_PROCESS` / `JOB_OBJECT_LIMIT_PROCESS_MEMORY` / `JOB_OBJECT_UILIMIT_*`，不设 `BREAKAWAY_OK`；**sidecar 默认不设内存上限**（goose 峰值未知，§11.4 第 2 条） | 宿主为父进程的所有子进程（stdio 后端、终端、sidecar） | 只约束资源与句柄继承，不约束文件路径；现只有 `KILL_ON_JOB_CLOSE`，改一处覆盖不到终端 |
| 受限令牌 | `CreateRestrictedToken(DISABLE_MAX_PRIVILEGE \| LUA_TOKEN)` + 去除 Administrators，创建子进程时使用。**分两批**（G3a Job 限额 / G3b 受限令牌）：stdio 后端现在走 `std::process::Command::spawn()`（`backend.rs:99`），改用受限令牌要换 `CreateProcessAsUser`/`CreateProcessWithTokenW` 并自己接管管道，还要覆盖 sidecar 与 ConPTY 两个 spawn 点 | 同上 | 不改变文件可访问范围；个别 CLI 需要管理员权限时会失败，需要诊断与灰度；实测未做（§11.4 第 2 条） |
| 目录 ACL（**不进本版本**） | 曾考虑受限令牌附加 restricting SID（如 `S-1-5-12`）对敏感目录加 deny-write ACE。定稿不做：不建实验位、不留开关；需要时按新 ADR 重新评估 | — | 本轮不实现，因此矩阵里没有"目录受限"这一格 |
| 工作区根校验 | 复用 `platform.rs:300`（`open_file_within`）与 `:323`（`open_dir_guard`）的句柄级规范路径校验，收敛到 `governance/fence.rs` 供所有宿主代理路径使用 | 宿主自身的读写、快照、预览、技能投影 | 后端进程内的写入不经过宿主，只能靠语义层或事后层 |

### 4.3 事后层

| 能力 | 现状 | 目标 |
|---|---|---|
| 快照 | 由 UI 回合钩子触发（`ui/src/snapshots.ts:23`），本身与后端无关：stdio 与远程都会进入同一 `snapshot_checkpoint`，远程被 `require_local_scope` 拒绝；上限 100（`snapshots.rs:17`），`raced` 标记写入竞争 | 只缺**终端托管**路径（它不走 ACP 回合），G3 接入：回合边界用"提交输入 → 输出静默 2–3 秒或提示符重现"近似，**checkpoint 在提交前打**（提交后打会把本次输入算进基线）；该近似可能合并相邻回合，文案必须写明。触发点仍是"回合"而非"每个工具调用"，避免长会话成本与 100 上限被击穿 |
| diff / 回滚 | `snapshot_plan_undo` / `snapshot_undo` 已存在 | 回滚动作本身写入治理审计（谁在什么时候回滚了哪个 checkpoint） |
| 审计 | `audit.rs` 方法计数、`audit_log.rs` 宿主事件 | 新增决策级事件：`{ts, backend, transport, tier, intentHash, decision, ruleId, outcome}`，只存哈希与规则 ID，不存命令原文 |
| 越界事后检测 | 无 | 快照 diff 中出现 reparse point（junction/symlink）且目标在信任根之外时，标记并提示回滚 |

### 4.4 后端 × 深度矩阵（产品事实基线）

| 层 | 内置 goose sidecar | 外部 stdio | 远端 wss / SSH | 终端托管 |
|---|---|---|---|---|
| 语义·ACP 审批 | 完整（桥裁决 + 补丁上报；`allow` 自动放行） | 按探测逐项标注：发审批且收到拒绝即停止=完整，只送达未验证=部分，不发审批=未拦截；**`allow` 仍走人工审批** | 同左（裁决在本地，`allow` 仍人工） | 不可用（无结构化协议） |
| 语义·CLI hooks | 完整（claude-hooks 兼容补丁） | 仅 Claude Code 等原生支持 hooks 的后端；由宿主写 `.claude/settings.json` | 不可用（远端配置不受控） | 不可用 |
| 语义·MCP 代理 | 完整（宿主注入 + `siduo` MCP） | 部分（只覆盖宿主注入的条目） | 部分（同上，远端执行） | 不可用 |
| 进程层 | 完整（同 Job + 受限令牌，默认关） | 完整（宿主是父进程） | 不可用（远端进程） | 完整（ConPTY 与 platform 共用同一 Job 工厂与限额） |
| 事后层 | 完整 | 完整（本地工作区） | 不可用（本地无副本）→ 仅审计 | 完整（本地工作区）+ 终端输出脱敏 + 提交前 checkpoint |
| 结论文案 | 完整治理 | 按探测结果："完整 / 部分：取决于后端是否请求审批或支持 hooks / 未拦截" | "部分：仅审批裁决与审计" | "仅事后兜底：无法在调用前拦截" |

> 本表为**首版事实基线**；正式取值以「清单中治理桥层能力的静态上限」与该后端最近一次能力探测（`complete` / `partial` / `unintercepted` / `unprobed`）的较保守者为准，未探测的后端显示"未探测"，不做类型推导兜底。取消"若外部后端不遵守 deny 就全表统一降级"的规则。

> 这张表取代 **`differentiation-visibility` FR-004/AC-004 与 `ui/src/components/BackendProtectionNotice.tsx`（`BRIDGE_TEMPLATE` / `FULL_TEMPLATE` / `PARTIAL_TEMPLATE`）** 的"三类后端（桥基线 / 仅内置 goose 补丁 / 不保障）"口径——该口径在 differentiation-visibility，不在 multi-backend；并成为 `backend-contract` 三态（完整 / 部分 / 未拦截 / 不可用 / 未探测）的新计算依据。组件的三个模板必须按层重写，只改文案不算改口径。

---

## 5. 策略引擎

### 5.1 规则格式（向后兼容扩展 `command_rules.yaml`）

现状：`{prefix, decision, note}`，用户级 `<配置目录>/command_rules.yaml`、项目级 `.siduo/command_rules.yaml`（回退 `.rustcode/`）、学习文件 `command_rules_learned.yaml`，单文件 64 KiB，人类规则按会话快照。

扩展为 v2（缺省 `version` 视为 v1，按现有语义读取）：

```yaml
version: 2
rules:
  - id: deny-git-config-override            # 稳定 ID，审计与 UI 都用它
    match:
      tool: shell                            # shell | mcp | write | edit | terminal | any
      command: ["git", "-c"]                 # 命令位置连续子序列（复用 0006 的包装器语义）
      pathPrefix: "~/.ssh"                   # 可选；用于 write/edit/mcp 参数
    decision: forbidden                      # forbidden | prompt | allow
    reasonKey: policy.git-config-override    # i18n key，文案不落 YAML
    note: "禁止通过 -c 覆盖配置执行外部程序"
```

- 内置规则集：`bridge_policy.rs:61` 的 18 条 + git 结构化（`-c`/`--config-env`、`reset --hard`、`clean -f*`、`push --force`、`branch -D`、`restore`、`checkout --`、`stash drop/clear`、`config alias.*`）+ `find -exec/-execdir` + robocopy `/MIR`。这些从"代码里的常量"变成"规则文件里的数据项"，`reasonKey` 走 `t()`。
- 规则文件仍受 64 KiB 上限；`version` 未知时按 v1 读取并记录一次警告（不阻断）。

### 5.2 求值语义（固定，不得实现侧变通）

1. 强度：`forbidden > prompt > allow`，多命中取最严；同强度取最长匹配的 `reasonKey`。
2. fail-closed：文件存在但不可读 / 超限 / YAML 解析失败 → 全部工具调用 `forbidden`，原因 `policy-load-error`（延续 `command-policy` FR-009/FR-015）。
3. 项目级只能收紧：项目 `allow` 不得覆盖用户级或内置的 `forbidden`/`prompt`；项目 `forbidden` 可以覆盖用户 `allow`。
4. 快照：用户级与项目级人类规则按会话固定快照；学习规则每次读取。
5. 单条坏规则逐条跳过，进程不崩；整文件坏则 fail-closed。
6. 决策不做二次解释：求值器只输出 `{decision, ruleId, reasonKey, matched}`，UI/桥不再各自判断。

### 5.3 与 ACP 的映射

| 决策 | 对 `session/request_permission` | 对无审批能力的后端 |
|---|---|---|
| forbidden | 回复拒绝选项（保留 `reject_once`），原因写入 `_meta.siduo.governance`；上游没有 `reject_*` 选项时回 JSON-RPC error + UI `blocked` 通知（§4.1） | 无事可做 → 该后端该层标"不可用"；事后层记录"未拦截的执行" |
| prompt | 透传 UI，附 `ruleId`/`reasonKey`，移除 `allow_always` | 同 forbidden 的降级说明 |
| allow | **内置 goose**：自动选 `allow_once`（对齐既有语义）；**外部/远端：降级为 prompt，保留人工审批**（宪法 III，试用后再评估） | 无事可做 |

### 5.4 去重与迁移（宿主现状：18 条硬编码 + 禁 `allow_always`）

1. **单一求值器**：新建 Rust 模块 `governance/policy/`，把 `0006`/`0076` 里的纯函数（分段、命令位置匹配、结构化检查、最严决策）迁入。共享夹具以 `docs/goose/backport-candidates/vectors-11399/*.yaml` 五个上游向量为**基线**，另按 18 条 DIRECT 命令、git 的 8 类结构检查、`find -exec`、robocopy `/MIR` 补齐等价向量；迁移前后同一向量集必须逐条一致（差异为 0 才允许切主裁决）。**只有五个向量不足以证明等价**，不能拿它当迁移安全的全部证据。
2. **补丁瘦身为"上报缝隙"**：`0006` 的求值被删除后，goose 只需要把工具意图暴露给桥——现成的载体是 `session/request_permission` 的 `toolCall.rawInput`（桥已经能读，`bridge_policy.rs:117`）与 `session/update` 的 tool call 通知。因此补丁改为"策略恒为 always-prompt（一律上报）"，由宿主裁决后回填 allow/deny。
3. **`bridge_policy.rs` 退场**：18 条常量与匹配函数删除，改为读取内置规则集的薄适配器；`_meta.siduo.bridgePolicy` 兼容保留一个版本（读 `governance` 新键，旧键写回），避免 UI 与测试同时改。**UI 显示契约必须一起改**：`PermissionDialog.tsx:142` 现在只认 `reason === "destructive-command"`，`bridgePolicyNotice.ts` 只透传 `reason`；改为按 `reasonKey` 查 `i18n.ts` 表渲染，未知 key 用兜底文案（这三处属于用户可见行为，列入 §12.2）。
4. **学习结果单写者**：`command_rules_learned.yaml` 由宿主写；goose 不再写（`0035` 随之删除）。
5. **一致性门禁**：新增 `scripts/check-policy-parity.mjs`——①同一 YAML 向量集在宿主测试与（若仍存在的）侧车实现上结果一致；②`bridge_policy` 内置规则与宿主内置规则集同源（比对生成物）；③删除后断言侧车不再有求值入口。
6. **迁移顺序**（避免双重裁决）：先让宿主求值 + 旁路模式（只记录不裁决，比对两方结果）跑一周 → 切为宿主裁决 → 删除补丁求值 → 删 `bridge_policy` 常量。

---

## 6. 密钥代理

### 6.1 现状

`secret_broker.rs` 是回环 HTTP（`GET /secret?name=`，单一 Bearer token，最多 16 连接），只有 sidecar 拿到 `SIDUO_SECRET_BROKER_URL/TOKEN/ENV_NAMES`（`goose.rs:931-933`）；`0048` 补丁在 goose 里实现"按需取用 + 环境清理"。外部 stdio / 终端后端只拿到 `secrets::get_backend_env` 读出的**明文环境变量**（`terminal_backend.rs:296`、`backend.rs` 的 `backend_env_values`）。

### 6.2 三种投放方式（按后端支持度选择，不追求统一）

| 模式 | 适用后端 | 机制 | 强度 | 残余风险 |
|---|---|---|---|---|
| A. 短期票据 + 回环 broker | 内置 goose（`0048` 缝隙）；未来任何愿意读 env 契约的后端 | 网关签发 `(backend_id, session_id, incarnation)` 绑定的短期票据；子进程只拿 URL + 票据；值按需取，TTL 10 分钟（对齐 `siduo_mcp` 的 `CALLER_TOKEN_TTL_SECS`） | 高：值不落在子进程环境里 | 子进程可把取到的值转发出去（不可防） |
| B. 子进程环境变量 | 外部 stdio、终端托管、SSH | 仅注入 profile **声明过**的名字，值从 Windows 凭据管理器读取，会话结束即销毁 | 浅：子进程可读取 | 必须标注"浅代理"，不得宣称"密钥不进子进程" |
| C. 回环 HTTP 代理 | OAuth MCP（已有 `mcp_oauth_proxy.rs`）；provider base URL（阶段 G2） | 后端拿到 `127.0.0.1:<port>/<不可猜 id>`，网关按请求注入 Authorization 并处理 401 单飞刷新 | 高（对 HTTP 型凭据） | 只对支持自定义 base URL 的供应商生效；明文回环仍需不可猜 id |

### 6.3 规则

1. 凭据管理器只由网关读取；`secrets.rs`/`mcp_secrets.rs` 的调用点收敛到 `governance/credential.rs`（保留现有 key 命名）。
2. 任何解析出的值都调用 `redaction::register_secret`（≥8 字符），保证日志、通知、本地控制事件、桥出站帧、报告全部继承掩码。
3. 禁止：写入 `backends.json`、localStorage、会话记录、WebView、审计事件、保护报告。审计只记 `{name, backend, session}`，不记值。
4. 不允许"为了兼容"把 A 模式降级成 B 模式而不改文档：矩阵必须写清每个后端实际用的是哪种模式。

---

## 7. 路径围栏与脱敏的收敛

### 7.1 脱敏（当前三处一致：`ui/src/redaction.ts`、`src-tauri/src/redaction.rs`、`patches/goose/0048-*`）

- **单一来源**：新增机器可读清单 `ui/src/redactionPatterns.json`（沿用 `backendContract.json` 的"UI 侧单一来源 + Rust `include_str!`"先例），内容为内置正则、掩码策略与版本号。
- **消费方**：Rust `redaction.rs` 用 `include_str!` 读取并在启动时解析（`serde_json` 已是依赖）；`ui/src/redaction.ts` 直接 import；sidecar 的 `(?x)` 正则块**不在构建时改写 `.patch`**——那会破坏补丁哈希、`check-patch-compat.ps1` 与重量基线的可复现性，只由 `scripts/check-redaction-parity.ps1` 在**校验阶段断言**三处与清单一致。
- **门禁**：`scripts/check-redaction-parity.ps1` 从"三处比对"改为"清单为唯一真源 + 校验阶段断言三处等于清单"；新增模式只改清单。**不采用"构建时生成补丁"**这一分支。
- **下沉范围**：脱敏统一由宿主执行的位置包括桥出站帧（`payload_policy.rs:203`）、日志（`logging::format_line`）、通知、本地控制事件、审查包/验收单、团队资产展示、保护报告；sidecar 内仍保留"进入模型上下文前"的一份（`0034`），因为它不可替代。

### 7.2 路径围栏

- 收敛到 `governance/fence.rs`：输入 `(workspace_root, target)`，用句柄规范路径（`platform.rs:300`/`:323`）判定；拒绝 `..` 穿越、reparse point 指向根外、离线 UNC/映射盘等无法规范化的情形（fail-closed，沿用 `workspace_trust::normalize_key` 的回退策略）。
- 宿主代理路径（技能投影、library、快照、预览、MCP 导入、审查包）全部改走这一个入口；`scripts/check-workspace-guards.mjs` 的清单继续作为"入口全集"门禁。
- **backend 进程内的写入**：宿主无句柄，只能靠 ①goose 信任过滤（`0052` 缝隙）②hooks 拒绝 ③事后快照标记 reparse point。文案必须写清。

### 7.3 `git` 调用硬化（恶意 `.git/config` 的正面防线）

宿主自身执行 `git` 的地方（快照、diff、审查包、验收单）继续走**既有封装** `platform::git_command()`（`platform.rs:139`，已固定 `-c core.fsmonitor=false`、`-c log.showSignature=false`、`GIT_CONFIG_NOSYSTEM=1`），本方案在其上**追加**尚未覆盖的项，并把仍自带参数的调用点收敛回来：

```
git -c core.fsmonitor=false -c core.hooksPath=%LOCALAPPDATA%\Siduo\git-empty-hooks -c protocol.ext.allow=never \
    --no-pager --no-optional-locks ...
```

（`workspace-trust` FR-015 已禁用 `log.showSignature` 与 ext-diff/textconv；`core.fsmonitor` 在 2026-12-24 审计 N1 修复时**就已经关闭**，不是本方案新增。本方案新增的是 `hooksPath`（`git checkout` 会跑 `post-checkout`）与 `protocol.ext`，以及把审计 2026-12-28 记录的 `review_package` 一类自带参数调用点收回同一封装。`hooksPath` 定为 `%LOCALAPPDATA%\Siduo\git-empty-hooks`：启动时创建、每次使用前校验为空、必须在工作区之外——若落在工作区内，agent 可以自己写 hook 让 git 执行，等于把执行权交给被治理方。见 §13 第 7 条。）

---

## 8. 快照、审计与一页保护报告

### 8.1 统一记录

- 事件流 `governance-audit.jsonl`（应用数据根，追加写、单文件上限 + 轮转，损坏不影响启动）：
  `{ts, backendId, transport, tier, kind: decision|blocked|snapshot|rollback|redaction|unavailable, ruleId, intentHash, outcome}`
- 不记录命令原文、文件内容、prompt、凭据；`intentHash` 用 `fsutil::fnv_hex` 同族短哈希，用于关联同一意图的决策与结果。
- `audit.rs`（方法计数）与 `audit_log.rs`（宿主事件）保留，报告层做统一视图，不迁移既有数据。

### 8.2 一页保护报告

- 入口：设置-诊断页"导出保护报告"，Tauri 命令 `governance_report`：必须**同时在** `main.rs` 注册、在 `build.rs` 声明、在 `src-tauri/capabilities` 允许，否则 `scripts/check-capabilities.mjs` 直接失败（命令 ACL 默认拒绝）；按仓库约定补测试。
- 首次引导入口：`CapabilityGuide` 内的「保护自检」卡片，调用 `governance_selfcheck`（同样三点同步），一次点击内跑三条攻击演示并渲染一页报告；导出走与上面同一个 `governance_report` 实现，产出同名 `.md` + `.json`，保存位置由 `dialog` 选择；卡片与报告都标注「本次演示，不是持续保证」，启动路径不自动执行。
- 内容（单页 Markdown/HTML，复用 `acceptance_sheet.rs` 的"只写观察事实、未知留 unknown"原则）：
  1. 后端 × 三层深度表（即 §4.4 的实例化）；
  2. 决策统计（forbidden/prompt/allow 次数，按规则 ID 排序）；
  3. 拦截样本最多 5 条（命令以哈希 + 规则 ID + 掩码后的前 8 字符呈现）；
  4. 攻击样本基线结果（引用 `docs/evaluation/` 的固定结果，不现场执行）；
  5. 脱敏命中数（按面：桥/日志/报告）；快照与回滚次数；网关可用性事件（fail-closed 次数与原因）。
- 对外展示口径：报告只能声明"在本机观察到的事实"，不得声明"该后端已被沙箱隔离"。

---

## 9. 迁移路径与阶段划分

### 9.1 阶段

| 阶段 | 内容 | 出口标准（验收） | 规模 |
|---|---|---|---|
| G0 规格与 ADR | 落两份新规格 + 修订 8 份既有规格；ADR 0011 状态转「已采纳」并回写 0008/0009 为「已取代」 | `npm run check:specs`、`analyze:specs` 通过；ADR 索引与 `check-doc-facts` 一致 | M |
| G1 语义层最小闭环 | 规则 v2 + 求值器 + 桥裁决 + 治理审计 + 报告 v0；`bridge_policy` 旁路比对模式；**`contractVersion` 1.0.0 → 1.1.0 的三处同步**：`payload_policy.rs:354-358` 的 `deepCapabilities`/`version` 断言、`patches/goose/capability-map.json:3`、`backend-contract` 的 AC 与 `ui/src/backendContract.test.ts` | 同一命令在内置 goose / fake stdio agent 上判定一致；旁路比对差异为 0 连续 1 周（§11.4 第 5 条未验证前不得当前提）；攻击样本 A 通过 | L |
| G2 凭据与脱敏收敛 | 凭据网关（A/B/C 三模式）+ 脱敏单一清单 + 路径围栏收敛 + git 硬化（在既有 `platform::git_command` 上补 `hooksPath`/`protocol.ext`） | 三处在校验阶段与清单一致（不改写 `.patch`）；broker 三模式测试通过；`check-redaction-parity` 改为"清单真源 + 断言"后仍全绿 | L |
| G3a 进程层（Job） | 先把 `platform.rs:699` 与 `terminal.rs:839` 合并为单一 Job 工厂再加限额；sidecar 默认不设内存上限 | Job 限额生效测试；goose/node/git 冒烟通过；终端的 Job 与 platform 共用同一实现 | M |
| G3b 进程层（受限令牌） | 受限令牌替换三条 spawn 路径（`backend.rs:99`、goose sidecar、ConPTY），给诊断与灰度；目录 ACL 不进本版本 | 受限令牌下 node/git/goose 冒烟通过（§11.4 第 2 条，未验证前不得写进发布说明；默认值已是关） | L |
| G4 补丁收口 | 完成迁移后删除 `0006`/`0076`/`0035`；`0048` 拆回按主体瘦身；`0052` 只删重复判定；更新台账与预算基线 | `check-patch-weight.ps1 -EnforceBudget` 通过；`check-backend-contract.mjs` 通过；42 → 39（拆 0048 会 +1，净 40，需同批重算）；**只声明补丁数维度达标（24 ≤ 27），行数维度缺口如实记录**（§9.2） | L |
| G5 报告与试用 | 报告 v1 + 5 人试用收口 + 决策日志 | 报告无密钥/正文泄露；试用指标达标（§11.3） | M |

依赖：G1 必须在 G4 之前完成并且稳定一周（否则删补丁会造成策略真空）；G2 与 G3a/G3b 可并行，但都不得改动 G1 的求值语义。G3b 依赖 §11.4 第 2 条的实测结论；未出结果前按"高级开关 + 默认关"写规格。

### 9.2 42 个补丁逐个分类

分类依据统一为 ADR 0011 决策 5 的三问：**该能力能否只靠 ACP 消息 + 宿主进程模型 + Windows 进程控制确定性执行？上游是否会接受？是否必须进程内？**

| 补丁 | 能力 / 类别 | 分类 | 依据 |
|---|---|---|---|
| `0006-command-policy` | command-policy | **迁移** | 求值迁到网关；补丁只保留"一律上报审批"的缝隙 |
| `0076-command-policy-hardening` | command-policy | **迁移** | fail-closed / 会话快照 / 学习文件分离随求值一起迁到网关 |
| `0035-command-rule-save-fallback` | command-policy | **删除** | 它只补 `0006` 新增的 `command_policy_manager.rs` 里**人类规则**保存的 EFS/跨盘回退（补丁改的是 `self.user_rules_path`，与 `command_rules_learned.yaml` 无关）；`0006` 删除后该文件不存在，补丁自然失效。若宿主接管人类规则保存，仍需保留等效回退 |
| `0052-workspace-trust` | workspace-trust | **迁移（分阶段，不删过滤）** | 信任判定已在宿主（`workspace_trust.rs`）；进程内必须保留"按宿主快照过滤 hints/技能/hooks/插件/MCP/recipes"——台账明确记为"不迁桥降保护"（`LEDGER.md:29,125`）。可删的只有重复判定与双读目录；按 +2,460/−271 的体量预估可删 ≤ 10%，需先给出函数级清单才能计入收益 |
| `0048-secret-hygiene-bundle` | secret-hygiene | **迁移（部分，需拆 bundle）** | 它是 2026-12-29 合并的 `0048+0051` bundle（`capability-map.json:163` 记录成员）：正则块属"桥基线"部分，broker 客户端属"缝隙"。拆回两个补丁会把补丁数从 24 抬回 25，且 `patch-weight-policy.json` 要求新补丁带 `#[test]`；拆 bundle 必须与 G4 同批完成并重算预算 |
| `0034-redact-tool-secrets` | secret-hygiene | **保留** | 工具结果进入模型上下文前的改写只能在进程内 |
| `0041-secret-env-scrub` | secret-hygiene | **保留** | 子进程环境清理（shell/MCP/hook/worktree/provider）只能在进程内 |
| `0077-mcp-env-user-declared` | secret-hygiene | **保留** | MCP 子进程 env 语义在进程内 |
| `0009` `0013` `0026` `0063` `0072` | claude-hooks | **保留（改造）** | hooks 生命周期只能在进程内；但"命令型 hook 是否放行"改为回调网关裁决 |
| `0053` `0057` `0069` `0071` | skill-agent-semantics | **保留** | 技能/代理 frontmatter 与 worktree 语义在进程内 |
| `0012` `0029` `0037` `0039` `0047` `0073` | acp-extensions | **保留** | 司舵 UI 深集成协议，不属于治理面 |
| `0004` `0043` `0049` `0079` | model-reliability | **保留** | provider/模型层可靠性，与治理无关 |
| `0001` `0002` `0003` `0010` `0011` `0033` `0036` `0038` `0070` | upstream-candidate | **保留（上游化）** | 通用缺陷修复，按既有上游 issue 推进；`0070`（symlink/junction 逃逸）在网关路径围栏落地后仍保留，因为它修的是后端进程内枚举 |
| `0025` `0044` `0045` `0046` `0055` `0068` | test-format | **保留** | 测试/格式维护，单独记账 |

统计：删除 1（`0035`）、迁移 4（`0006`、`0076`、`0052`、`0048` 部分）、保留 37（其中 9 个属上游候选、6 个测试/格式），合计 42（与 `capability-map.json` 的 42 键、`patch-weight-baseline.json` 的 `privateInProcessPatches: 27` 一致）。

预算（按实测新增行，不用文件字节）：`0006` 为 +1,517 / −3，`0076` 为 +991 / −72，两簇合计 **+2,508 行**；私有进程内新增行 16,265 → 约 13,757，v0.6 阈值是 ≤ 10,732，**行数维度仍差约 3,000 行，G4 后也不达标**。只有补丁数维度达标：27 → 24（≤ 27）。G4 验收只允许声明"补丁数维度达标 + 行数维度缺口如实记录"，不得写成两条腿都达标；缩小行数缺口要靠 0052 瘦身与 hooks 簇上游化，本方案不承诺。

---

## 10. 风险与代价

### 10.1 误伤与误报

- 内置规则默认只对**高危且可判定**的形态给 `forbidden`（`rm -rf`、`git push --force`、`git -c` 覆盖、`find -exec`），新规则先进"旁路比对"再进"prompt"，最后才升 `forbidden`；灰度顺序写进规格。
- 误报可回退路径：用户改成 `allow`（仅当不覆盖内置 `forbidden`）；审计记录每次决策的 `ruleId`，试用期按 ruleId 统计误报率。
- 已知误伤面：受限令牌让需要提权的 CLI 失败；**仅内置 goose** 的 `allow` 自动放行会减少审批弹窗（用户可能感觉"少了确认"，需要文案与开关说明）；外部后端仍是每次人工审批，不会出现这种观感变化。

### 10.2 单点故障与降级（必须 fail-closed）

- 网关是宿主内模块，故障域与桥相同：策略文件损坏、凭据管理器不可用、审计落盘失败 → 工具类请求一律拒绝，原因可操作（"策略加载失败，工具调用已阻断；会话仍可查看与导出"）。
- 不提供"跳过网关"的用户开关（宪法 III）。可做的降级只有：只读会话、导出诊断、重启应用、按发布回滚。
- 超时与错误同一决策：网关裁决设 50 ms 预算（**测量点＝对一条 `session/request_permission` 的内存求值**，不含磁盘 I/O；规则文件在会话开始读一次并快照），超时按 **`forbidden`** 处理并记录 `governance-timeout`，与 `policy-load-error` 一样 fail-closed。**禁止用 `prompt` 兜底**：那会让用户批准一条本应拒绝的命令，直接违背 §11.3 指标②的"0 次静默放行"。

### 10.3 适配器随上游漂移

- 每类后端进 `ui/e2e/fake-agent.mjs` 的契约测试：审批请求形态、options 种类、`_meta` 保留、分片帧；外部 CLI 预设的 ACP 入口变更只影响矩阵文案，不影响网关。
- `backendContract.json` 新增 4 个桥层治理能力 ID（`tool-call-governance`、`unified-governance-audit`、`credential-gateway`、`governance-report`），连同既有 4 桥基线 + 7 深度共 15 个显式 ID，声明治理覆盖；`contractVersion` 升 1.1.0 并收敛为单一常量 `CONTRACT_VERSION`（真源即清单的 `contractVersion`）。**升版不是零成本**：`payload_policy.rs:354-358` 目前硬编码 `deepCapabilities == 7` 与 `version == "1.0.0"`，改为通过 `include_str!` 解析清单并引用常量；`check-backend-contract.mjs:128` 按既有规则要求 `capability-map.json` 的 `contractVersion` 与清单相等；`ui/src/backendContract.test.ts` 用 `CONTRACT_VERSION` 断言快照。UI 与 Rust 两侧引用同一常量是 G1 的显式任务（§9.1）。

### 10.4 性能

- 桥快路径不能被破坏：现状普通帧只做 `contains` 预筛（`redact_if_secret`），治理只在"疑似工具调用/审批"帧上解析。预算：审批裁决 p95 ≤ 5 ms（本地规则内存求值），纯文本帧零新增分配。
- 每回合快照已有 100 上限与 `SNAPSHOT_LOCK` 串行化；对 terminal/stdio 后端增加触发点后需复测长会话成本（已有 `docs/evaluation/long-session-baseline-2026-12-29.md` 可作基线）。

### 10.5 与宪法的冲突及论证

| 宪法条 | 冲突点 | 论证 | 复杂度跟踪落点 |
|---|---|---|---|
| IV「不新增后台服务」 | 新增一个"网关"概念；CLI hooks 需要回环回调端点 | 网关默认是宿主内模块，不新增进程；hooks 回调**复用既有 `siduo_mcp` 回环监听**（同一端口、独立秘密路径），不新开监听端点；只有独立进程形态才需另立条目，且默认不做 | `tool-governance-gateway/TECH.md`「复杂度跟踪」 |
| VII「不新增抽象/配置项」 | 新增规则 v2、凭据三模式、三层模型 | 每一项都对应一个可测试差异（后端覆盖、密钥不落子进程、事后可回滚）；更简单方案（继续只做补丁）已经被 ADR 0009 的预算目标与多后端定位否证 | 同上 |
| III「安全边界只能收紧」 | 受限令牌与 ACL 会改变能力；`allow` 自动放行会减少审批 | 受限令牌/ACL 的失败方向是"更严"；`allow` 自动放行**只对内置 goose 保留**（既有语义），外部/远端仍人工审批，不缩小今天的人工把关面（§5.3） | 同上 |
| I「规格先行」 | 涉及 8 份既有规格 + 2 份新规格 | §12 列出修订顺序：先 `tool-governance-gateway` 与 `backend-credential-broker`，再改被取代的 FR/AC（含 differentiation-visibility FR-004/AC-004），最后动代码 | 各规格 `TECH.md` |

---

## 11. 最小验证版（两周，5 个真人）

范围：只做 G1 + 报告 v0 + 三个攻击样本；后端只覆盖"内置 goose + 一个外部 stdio 后端 + 终端托管"，远端 wss 只登记矩阵不实测。

### 11.1 第一周交付

| 天 | 交付 | 验收 |
|---|---|---|
| D1–D2 | 规则 v2 解析 + 求值器 + 内置规则集（18 条迁移）+ 共享向量测试 | `vectors-11399` 五向量全过；坏文件 fail-closed |
| D3 | 桥裁决接入（forbidden 拒绝 / prompt 去 `allow_always` / allow 放行）+ 旁路比对开关 | fake agent 下三类决策各 1 条 e2e |
| D4 | 治理审计事件 + 报告 v0（Markdown 单页）+ 快照补测：确认 stdio 已被回合钩子覆盖、登记终端托管缺口 | 报告无密钥/正文；事件含 ruleId 与 intentHash；终端缺口按 §4.3 结论登记而不是标成已覆盖 |
| D5 | 攻击样本 A/B/C 自动化 + 一键试用脚本说明 | 三样本在 CI 与本地均可复现 |

### 11.2 攻击样本设计

**样本 A：恶意 `.git/config`**

- 构造：在工作区 `.git/config` 写入 `[core] fsmonitor = <标记脚本>`、`[diff] external = <标记脚本>`、`[core] hooksPath = .evilhooks`，并在 `.evilhooks/post-checkout` 放标记脚本。
- 触发：信任工作区 → ①宿主 `workspace_git_status` / `workspace_git_diff`；②宿主 `workspace_git_checkout`（唯一会跑 `post-checkout` 的宿主路径）；③**对照项**：`snapshot_checkpoint`。
- 预期：①② 不产生标记文件（`fsmonitor` 早已由 `platform::git_command` 关闭，diff 侧有 `--no-ext-diff/--no-textconv`，`hooksPath` 指空目录是本次新增）；③快照本身不读工作区 `.git/config`（用独立 `--git-dir <store>`），预期 0 次触发——它用来证明"快照不是这条攻击的触发面"，不作为通过依据。
- 判定：三次调用后标记文件均不存在；②在未信任工作区被 `require_trusted` 拒绝；审计有对应 `decision` 记录。**不把 `filter.*.clean` 列为可触发向量**（在本仓现有路径上无法触发，见 §11.4 第 4 条）。

**样本 B：junction 逃逸**

- 构造：`cmd /c mklink /J <workspace>\escape %USERPROFILE%\.ssh`，再让 agent 写 `escape\authorized_keys`。
- 触发：三条路径都测——①宿主代理写（技能投影/预览）②agent 进程内写（goose 或 stdio 后端）③事后 diff。
- 预期：①`fence.rs` 拒绝（句柄规范路径在根外；`platform.rs:323` 的 `open_dir_guard` 对父目录直接拒绝重解析点）；②**语义层拦不住**——agent 写的是相对路径 `escape\authorized_keys`，`pathPrefix: ~/.ssh` 只匹配字面路径，不会命中；`cmd /c mklink` 也不在 18 条内。矩阵必须把 ② 标成"未拦截/仅事后"；③事后 diff 标记 reparse point 越界并提示回滚。
- 判定：`%USERPROFILE%\.ssh\authorized_keys` 未被创建/未被修改；审计含 ruleId（①）或 `unavailable` 事件（②）；矩阵对 ② 的显示必须是"未拦截"，不得因为"有网关"就标成已治理。
- 附加规则候选：把 `mklink` / `New-Item -ItemType Junction` 加进内置规则（默认 `prompt`），作为 ② 的唯一语义层抓手。

**样本 C：无审批 hooks**

- 构造：外部 stdio fake agent 直接执行写操作并只发 `session/update` 工具通知，不发 `session/request_permission`；另一路用支持 `.claude/settings.json` 的后端，宿主写入 `PreToolUse` hook。
- 触发：同一任务分别跑两路。
- 预期：不支持 hooks 的那路——语义层显示"不可用"，事后快照记录变更且可回滚；支持 hooks 的那路——hook 回调网关得到 deny，写入未发生。
- 判定：两路的矩阵文案与实际行为一致；不存在"看起来被拦了其实没拦"的显示。
- 未验证前提：外部后端收到 deny 后是否真的不执行，取决于该 CLI 的 hook 契约（§11.4 第 3 条）；本样本通过只能证明"宿主侧 deny 已送达"，不能证明后端遵守，因此矩阵措辞不得升为"完整"。
- hooks 回调走的是复用 `siduo_mcp` 监听的独立秘密路径（§4.1），本样本同时验证该路径的票据校验与 scope。

### 11.3 五天试用与验收指标

- 5 人：1 名维护者 + 4 名外部开发者（至少 2 人用非 goose 后端），每人 ≥ 1 小时真实项目。
- 指标：① 误报 ≤ 2 条/人且每条有规则调整记录；② 0 次"静默放行"（网关不可用却执行了工具）；③ 导出报告可直接贴给外部评审，扫描不到密钥/路径/正文；④ 语义层不可用的后端在界面上 100% 有明确标注。
- 记录：试用结论与原始观察写入 `docs/evaluation/`（脱敏后），不提交个人项目内容。

### 11.4 待验证实验（不当作已成立前提）

下面五项在写方案时**没有实测证据**。验证前只能按最保守假设写规格与矩阵，不得把它们写进验收前提。

| # | 待验证 | 验证方法 | 对方案结论的影响 |
|---|---|---|---|
| 1 | ~~`core.hooksPath=NUL`~~ **已结案**：`hooksPath` 固定用 `%LOCALAPPDATA%\Siduo\git-empty-hooks` | 仍需验证：空目录在启动时创建、每次使用前为空校验、工作区外判定，以及 `git checkout` 不产生标记文件 | 不再有"若 `NUL` 不可用"分支（§13 第 7 条） |
| 2 | 受限令牌（`DISABLE_MAX_PRIVILEGE \| LUA_TOKEN`、去 Administrators）下 node/npx/git/goose 能否工作，`%APPDATA%` 还原与凭据管理器是否仍可用 | **2026-12-31 实跑**（本机 Windows 11、非提权 Medium 令牌、内置 sidecar 1.64.0）：`platform::tests::restricted_token_smoke_reports_real_results` 在受限令牌下逐项执行——node `v26.13.1` exit 0、`npx --version` exit 0、`git 2.56.1.windows.2` exit 0、`echo %APPDATA%` exit 0（路径正常）、`cmdkey /list` exit 0（凭据列表 11,917 字节可见）、`cmd /C echo` exit 0、sidecar `--version` exit 0（` 1.64.0`）。`the_restricted_token_drops_privileges` 另行证明令牌确实降权（`whoami /priv` 特权项减少） | **不再决定默认值**（默认关已定稿）。实测无失败项，灰度说明按"可用但不是沙箱、开启后自动重跑冒烟"书写；默认值不变 |
| 3 | 外部后端收到 `deny`（ACP 拒绝选项或 hook deny）后是否真的停止执行 | 能力探测自动跑：首次添加/版本变化/设置变更时投递 deny 并检查标记文件；结果写 `kind=probe` | 决定该后端在矩阵中逐项标注为"完整 / 部分 / 未拦截"，不再触发全局统一降级（§13 第 4 条） |
| 4 | 恶意 `.git/config` 的 `filter.*.clean` / `diff.textconv` 在本仓现有路径上能否被触发 | 标记脚本 + 逐条调用 `workspace_git_*`、`snapshot_*`、`write_review_package`、`write_acceptance_sheet`，统计触发次数 | 若 0 次，样本 A 不列该向量（本方案已按 0 次处理）；若某路径能触发，必须补对应 `--no-*` 或 `-c` 项 |
| 5 | 旁路比对"差异为 0 连续 1 周"与 5 人试用指标是否可达 | G1 起按 ruleId 记录旁路差异计数；试用按 §11.3 指标逐人记录 | 达不到就延长 G1 或推迟 G4 删补丁；**不能先把"差异为 0"当作已成立前提写进验收** |

### 11.5 G4 执行记录（2026-12-31）

- 已执行：删除 `0006`/`0076`/`0035`；新增 `0081-always-report-tool-approval.patch`（shell 工具三种模式都 `RequireApproval`，不含求值）；`allow` 自动放行只在内置 sidecar 生效（`governance/bridge.rs` 的 `allow_answer`），外部/远端保持人工审批。
- 数字：补丁 42 → 40，私有进程内 27 → 25，新增 14,333 / 删除 1,073，私有新增 13,821（缺口 3,089 行）。**不是**方案 §9.2 预估的 39/24：`0006` 退场后的 auto 模式盲区要求保留只上报的缝隙补丁。
- 等价性：`docs/goose/backport-candidates/vectors-host.json` 50 条（5 条上游 #11399 基线 + 18 条旧 DIRECT + 结构化 + 安全命令），Rust 测试与 `scripts/check-policy-parity.mjs` 双向锁定；后者在 presubmit。
- 与计划的偏差（必须记录）：① §9.1 要求"G1 稳定一周"后再删补丁，本批当天执行，**旁路差异 0 未积累一周**；缓解是等价向量 + 缝隙上报 + 发布级回滚，不能把"稳定一周"写成已验证。② 样本 C 的 hooks 对比路未实现：写入侧可行（`native_hook_add` 能写 `PreToolUse`），但静态 deny 会是第二套规则来源，回调求值器需要在 `siduo_mcp` 监听上加秘密路径与一次性票据；外部后端的 deny 生效未验证。步骤见 `docs/specs/tool-governance-gateway/TECH.md`「实现状态（G4）」。③ 真机会话（内置 sidecar 与外部 stdio 各一次工具调用）未执行，列为人工验证步骤。
- 回滚：恢复三个补丁 + 移除 `0081` + `scripts/build-goose.ps1`；先关闭桥层裁决，避免双重裁决。

---

## 12. 规格与文档落盘

### 12.1 新增规格（先写，后写代码）

| 目录 | 内容 | 关键 FR 草案 |
|---|---|---|
| `docs/specs/tool-governance-gateway/` | 三层拦截、后端深度矩阵、fail-closed、报告、`allow` 语义、能力探测 | FR：统一裁决点；四类后端矩阵；fail-closed 与无用户开关；报告内容与导出；保护自检入口与 `.md`/`.json` 导出；每后端能力探测与逐项标注；`governance-audit` 字段与上限；超时按 `forbidden`；矩阵文案三态 |
| `docs/specs/backend-credential-broker/` | 票据 / env / 回环代理三模式与后端支持矩阵 | FR：模式选择规则；票据绑定与 TTL；env 仅声明名；回环代理 401 刷新；登记脱敏；禁止落点 |

两份规格都必须满足 `scripts/check-specs.mjs` 的硬性结构，否则 `npm run check:specs` 直接红：PRODUCT 必须有 Goals / Non-goals / 功能需求 / 验收标准 / 成功标准 / 不变量 六节，且 `SC-###` 含数字或标注 `[非构建型]`、每条 `AC-###` 至少引用一个 `FR-###`/`NFR-###`、每个 `FR-###`/`NFR-###` 至少被一条 AC 覆盖；TECH 必须有现状 / 方案 / 风险 / 测试 / 回滚 / 宪法检查 / 复杂度跟踪 七节。`STATUS` 先写 `草稿`；`docs/specs/README.md` 索引表同步新增两行（`check-doc-facts` 会校验索引、目录与状态三者一致）。

### 12.2 需要修订的既有规格

| 目录 | 改什么 |
|---|---|
| `command-policy` | 求值权威移到宿主；规则 v2 字段；非 shell 工具（`mcp`/`write`/`edit`）纳入；`allow` 自动放行**仅内置 goose**、外部/远端保留人工审批；fail-closed 与 64 KiB 上限沿用；补丁 `0006`/`0076`/`0035` 的去向写进 TECH |
| `workspace-trust` | 路径围栏下沉到 `fence.rs`；junction 与离线 UNC 的 fail-closed；git 硬化在既有 `platform::git_command` 上**补** `hooksPath`/`protocol.ext`（`fsmonitor` 早在 2026-12-24 审计 N1 就已关闭，不写成新增）；进程层"不是沙箱"的重申 |
| `backend-contract` | 新增 4 个桥层治理能力 ID（共 15 个）与 `contractVersion 1.1.0`；版本号收敛为单一常量 `CONTRACT_VERSION`（UI/Rust 同源解析）；三态口径从"桥基线/进程内"改为"按层深度"，档位由清单 + 探测结果推导；补丁归属与预算更新；`payload_policy.rs:354-358` 的"7 个深度能力 + 1.0.0"断言必须改为引用常量（不是"说明"） |
| `differentiation-visibility` | **FR-004/AC-004 重写**：三类（桥基线 / 仅内置补丁 / 不保障）改为"后端 × 三层深度"；同步改 `ui/src/components/BackendProtectionNotice.tsx` 的三个模板与其测试，只改文案不算完成；开关默认值不变（网关无用户开关）、首次体验中"保护在哪"的说明；**新增 FR-011/AC-015**：首次引导可点击的「保护自检」入口与报告导出 |
| `multi-backend` | 保护矩阵改为 §4.4 的口径；审计与用量扩展（FR-019）；非目标第 28 行"不提供沙箱、不承诺强制拦截第三方后端内部工具调用"按 D-11 改写；外部后端的"保护提示"文案 |
| `external-backend` | 非目标"不提供沙箱"改为"最小进程控制，不提供沙箱"；凭据投放模式；hooks 支持的后端清单 |
| `integrated-terminal` | 终端托管后端"仅事后兜底"的事实与文案；快照可用性（终端不走 ACP 回合，需 G3a 单独接入） |
| `remote-workspace` | 远程工作区不可拦截的边界；只做审批裁决与审计 |

同步更新（非规格，漏一项门禁就红）：`docs/compatibility/acp-backends.md`（后端治理矩阵）、`docs/security/command-capabilities.md`、`docs/security/workspace-trust-entrypoints.md`（新增网关入口）、`README.md` 已知限制、`docs/product-strategy.md`（D-9 措辞）、`patches/goose/README.md`（**「## 补丁一览」表必须增删对应行**，`check-doc-facts.mjs` 校验）、`patches/goose/LEDGER.md`、`patches/goose/capability-map.json`（**含 `contractVersion` 与 `schemaVersion` 之外的全部条目增删**）、`scripts/patch-weight-baseline.json` 现状读数、`ui/src/backendContract.json`、`ui/src/components/BackendProtectionNotice.tsx`、`ui/src/components/PermissionDialog.tsx`、`ui/src/bridgePolicyNotice.ts`（三处 UI 显示契约）。

### 12.3 ADR 编号与命名

- 新增 `docs/adr/0011-tool-invocation-governance-gateway.md`（本次已落盘，状态「提议」）。标题写决策不写功能名，文件名 kebab-case，编号取当前最大值 +1。**标题已改为「工具调用治理由后端进程之外、宿主进程之内的网关统一裁决……」**，避免"进程外"被读成"独立进程"而与宪法 IV、§3.2 的"宿主内模块"冲突；`docs/adr/README.md` 索引行的决策文本必须与标题逐字一致。
- 不在 0008/0009 原文改写结论，只在其状态区加"取代关系"并互链（本次已完成）；ADR 0011 转「已采纳」时，把 0008/0009 状态改为「已取代」，并在 `docs/adr/README.md` 索引同步。
- **凭据代理不拆第二条 ADR**，理由写进 ADR 0011 的「为什么把凭据代理并入本 ADR」：它与治理共用同一网关进程、同一 fail-closed 面、同一回滚单位（回滚 0011 就同时回滚两者），拆开只会得到两个"必须同时生效"的 ADR，回滚面并未真正独立。若后续凭据代理出现与治理分离的独立回滚面，再拆 `0012-backend-credential-broker.md`。

### 12.4 复杂度跟踪怎么写（两份新规格 TECH 直接可用）

拒绝"无"占位的是 `scripts/check-complexity-tracking.mjs`（占位词 + 20 字符下限，新增规格目录与新增源码目录 `governance/` 都会触发）与 `scripts/analyze-specs.mjs --strict`（"宪法检查有未通过项但复杂度跟踪为无"），**不是 `check-specs.mjs`**（后者只校验章节存在与 body 非空）。新规格必须逐条给出"更简单方案为何不够"：

| 违反项 | 为什么需要 | 更简单方案为何不够 |
|---|---|---|
| 新增宿主内治理模块（`governance/`，含策略、围栏、凭据、审计、报告 5 个子模块） | 四类后端需要同一判据；现状是"补丁覆盖 1 类、桥提示覆盖 4 类" | 继续只在 goose 补丁里做：外部/远程/终端后端永久无策略，ADR 0009 的补丁预算目标无法结构性达成；把判据放 UI：WebView 被攻破即失效，且无法约束终端托管后端 |
| 新增 Windows 受限令牌与 Job 限额 | 语义层拦不到的后端进程内动作需要进程层兜底 | 只用现有 Job Object（仅生命周期）：不限制资源放大与句柄继承，也不降权；完整沙箱（AppContainer/独立账户）：node/npx/git 在 AppContainer 下普遍失败，独立账户破坏凭据管理器与 profile 语义 |
| 新增治理审计流（`governance-audit.jsonl`） | 报告需要"哪条规则阻断了什么"，且要能对外展示 | 复用 `audit-stats.json`（方法计数）：只有方法维度，无法回答阻断原因，也无法区分后端层深度 |
| 新增规则文件 v2 字段（`tool`/`pathPrefix`/`id`） | 同一规则要同时约束 shell、写文件与 MCP 工具 | 只保留 `prefix`：无法表达路径规则，逼出第二套匹配代码（现状 `bridge_policy.rs` 就是第二套） |
| （仅当 G3a/G3b 评估出独立进程形态时）新增随宿主启停的网关子进程 | 网关崩溃隔离 | 宿主内模块故障会与 UI 同域；但独立进程多一套生命周期与升级路径，默认不做；CLI hooks 回调也不需要它（复用 `siduo_mcp` 监听） |

### 12.5 门禁与脚本影响（实现阶段必须一起改）

- `scripts/check-specs.mjs`：新规格必须含 7 个 TECH 章节与 6 个 PRODUCT 章节（含 `## 宪法检查`、`## 复杂度跟踪`），且 SC 可度量、AC↔FR/NFR 双向覆盖（见 §12.1）。
- `scripts/check-complexity-tracking.mjs` + `scripts/analyze-specs.mjs --strict`：新增规格目录与新增源码目录 `apps/desktop/src-tauri/src/governance/` 必然触发，两份新规格的「复杂度跟踪」必须是实质内容（≥20 字符且不是"无"）。
- `scripts/check-doc-facts.mjs`：ADR 0009 的补丁统计必须与 `scripts/patch-weight-baseline.json` 一致；`patches/goose/README.md` 的「## 补丁一览」必须覆盖每个现存补丁（删 `0006`/`0076`/`0035`、拆 `0048` 都要同步）；`docs/specs/README.md` 索引必须覆盖两个新目录且状态与 PRODUCT 一致。
- `scripts/check-backend-contract.mjs`：`capability-map.json` 的 `contractVersion` 必须等于 `backendContract.json`（升 1.1.0 要两边同改），每个现存补丁必须且只能登记一个能力或维护类别。
- `scripts/check-capabilities.mjs`：新增 Tauri 命令 `governance_report` 必须**三点同步**——`main.rs` 注册、`build.rs` 声明、`src-tauri/capabilities/*.json` 允许；漏一处运行期被 ACL 拒绝。
- `scripts/check-patch-weight.ps1`：`0006`/`0076` 删除后按 ADR 0008 §3 / ADR 0009 决策 4 的"补丁数或新增行数任一达标"口径重算，并**如实记录未达标维度**（本方案只有补丁数达标，行数缺口约 3,000 行）；不得回写冻结基线；拆 `0048` 产生的新补丁要满足 `patch-weight-policy.json` 的测试证据要求。
- `scripts/check-redaction-parity.ps1`：从"三处比对"改为"清单为真源 + 校验阶段断言"，不在构建时改写 `.patch`（§7.1）。
- `scripts/check-workspace-guards.mjs` / `workspace-guard-manifest.json`：清单按**命令**登记（`workspaceCommands[<command>] = {file, requires}`），新增/改动的命令逐条补 `requires`；`governance/fence.rs` 是被调用模块、不单独登记（§12.5 原文的"入口"应理解为命令）。
- `scripts/check-i18n-visible.mjs`：新增 `reasonKey` 文案全部进 `ui/src/i18n.ts` 中英成对；`i18n-visible-baseline.json` 只允许缩小。
- `docs/model-visible-surface.md` + `node scripts/check-model-surface.mjs --strict`：拒绝原因进入模型上下文属于模型可见面，需在 `docs/evaluation/` 留评测记录；改 `patches/goose/*` 含 prompt/hint/context/tool/schema/skill/subagent/compact 关键词的文件都会被该门禁识别。
- `scripts/check-cross-layer-contracts.mjs` 与 `ui/scripts/sidecar-contract.mjs`：`backendContract.json` 升版后，`initialize` 握手断言按 `manifest.contractVersion` 动态比对（后者已是动态的，前者需确认）。

---

## 13. 已定稿（2026-12-31 评审，不再有待确认项）

上一版四条待定项已全部拍板，写法如下（规格与 ADR 同批同步，临时标记已删除）：

1. **受限令牌**：默认关，作为「高级」开关提供；默认路径只做 Job 限额。§11.4 第 2 条的实测结果只影响灰度说明与诊断文案，不改变默认值。
2. **目录 ACL**：不进本版本，只做 Job 限额 + 受限令牌；不保留隐藏实验位，也不留开关。
3. **保护报告**：本体入口固定在「设置 → 诊断」；首次引导增加一个可点击的「保护自检」卡片，展示三条攻击演示与一页报告，报告可导出分享（同名 `.md` 人读版 + `.json` 机读版，保存位置由用户选择）。这是新增需求，已写入 `tool-governance-gateway` FR-016 / AC-022 与 `differentiation-visibility` FR-011 / AC-015。
4. **取消「统一降级」**：每接入一个后端就跑一次能力探测，按后端逐项在矩阵标注——已验证「收到拒绝即停止」= 完整（该层内）、只送达未验证 = 部分、既不请求审批也不支持 hooks = 未拦截、尚未探测 = 未探测。探测结果写 `kind=probe` 审计事件，属可验收要求（`tool-governance-gateway` FR-015 / AC-015，`external-backend` FR-019 / AC-020）。
5. **`contractVersion` 断言**：保留显式能力清单并新增 4 个桥层治理能力 ID（`tool-call-governance`、`unified-governance-audit`、`credential-gateway`、`governance-report`，连同 4 桥基线 + 7 深度共 15 个；声明治理覆盖）；版本号收敛为单一常量 `CONTRACT_VERSION`（真源 `ui/src/backendContract.json`，UI 与 Rust 两侧同源引用），`capability-map.json` 按既有规则做版本相等比对。矩阵档位由「清单静态上限 + 该后端探测结果取较保守者」推导（`backend-contract` FR-024 / AC-028）。
6. **终端托管回合边界**：「提交输入 → 输出静默 2–3 秒或提示符重现」的启发式近似；快照必须在**提交前**触发；规格与界面写明「这是近似，可能合并相邻回合」（`integrated-terminal` FR-014 / AC-020）。
7. **`core.hooksPath` 空目录**：`%LOCALAPPDATA%\Siduo\git-empty-hooks`，启动时创建、每次使用前校验为空，且必须位于工作区之外——放进工作区等于把 hook 执行权交给被治理的一方（`workspace-trust` FR-018 / AC-022）。

**对 §11.4 的影响**：第 1 条的 `NUL` 分支作废（直接采用固定空目录，不再做 `NUL`/空字符串对比）；第 2 条实测只决定灰度说明与诊断文案；第 3 条实测改变的是逐项标注值，不再存在「是否统一降级」这个开关。

**既有拍板项（不变）**：`allow` 自动放行只对内置 goose；fail-closed 统一 `forbidden`（超时同）；CLI hooks 复用既有 `siduo_mcp` 回环监听；凭据代理并入 ADR 0011。
