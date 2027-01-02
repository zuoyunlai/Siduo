# 双宿主护栏对等与客户端分层方案（2027-01-01）

- 状态：待评审（本文件只定义方案与实施阶段划分；不含任何代码改动）
- 性质：实施计划（按宪法「计划与任务」约定放在 `docs/superpowers/plans/`）
- 关联决策：[ADR 0012](../../adr/0012-dual-host-parity-client-tiers.md)（提议）、[ADR 0011](../../adr/0011-tool-invocation-governance-gateway.md)（提议，**本方案的前置依赖**）、[ADR 0008](../../adr/0008-acp-bridge-security-baseline.md)、[ADR 0009](../../adr/0009-backend-contract-layers.md)、[ADR 0003](../../adr/0003-local-control-boundary.md)
- 关联规格（新增，已落盘）：[`host-parity`](../../specs/host-parity/PRODUCT.md)、[`client-tiers`](../../specs/client-tiers/PRODUCT.md)
- 关联规格（修订）：[`server-web-mode`](../../specs/server-web-mode/PRODUCT.md)、[`multi-backend`](../../specs/multi-backend/PRODUCT.md)、[`backend-contract`](../../specs/backend-contract/PRODUCT.md)、[`workspace-trust`](../../specs/workspace-trust/PRODUCT.md)、[`command-policy`](../../specs/command-policy/PRODUCT.md)、[`differentiation-visibility`](../../specs/differentiation-visibility/PRODUCT.md)、[`read-only-pairing`](../../specs/read-only-pairing/PRODUCT.md)、[`tool-governance-gateway`](../../specs/tool-governance-gateway/PRODUCT.md)
- 事实基线（2027-01-01 实测，本文不得当"新增"来写）：治理模块 `apps/desktop/src-tauri/src/governance/` **4721 行 / 10 文件**（`audit.rs` 412、`bridge.rs` 733、`config.rs` 82、`hooks.rs` 656、`intent.rs` 375、`mod.rs` 25、`policy.rs` 1024、`proc.rs` 533、`report.rs` 579、`selfcheck.rs` 302）；其中 **4 个文件依赖 tauri**（`hooks.rs:29` `use tauri::Emitter`、`proc.rs` 两个 `#[tauri::command]`、`report.rs:334`、`selfcheck.rs:218`）；`governance_selfcheck` 与 `governance_report` **已注册**（`main.rs:540-541`）且 UI 侧已有「保护自检」卡片与导出入口（`ui/src/components/onboarding/CapabilityGuide.tsx:197,323,337`）；`governance/bridge.rs:43` 的 `Transport` 含 `Sidecar`/`ChildStdio`/`RemoteWs` **三种**传输；`patches/goose/*.patch` **40 个**（`scripts/patch-weight-baseline.json`：`patches: 40`、新增 14327 行、删除 1074 行），私有进程内 25 个；`apps/server` 是**独立 package**（`apps/server/Cargo.toml:13` 的空 `[workspace]` 表），**不挂在任何父 workspace 上**，仓库根**没有** `Cargo.toml`；`apps/desktop/src-tauri/Cargo.toml` 同样是独立 package。
- 既有实现基线（评审核对，方案里不得当"新增"）：`apps/server/src/bridge.rs:112` 把后端 stdout 行**原样** `send_text` 给客户端（`:169` 的 stderr 走 `LogSink::redact`，只进日志）；`apps/server/src/redaction.rs:18` 已有与桌面相同的 10 条内置令牌正则，但 `:1` 注释自述仅用于自身日志、工具输出脱敏另案跟踪；`apps/server/src/runtime_config.rs:198` 的 `capabilities()` 中 `notifications`/`pairing`/`localControl`/`openPath`/`preview`/`desktop` 为 `false`；`apps/server/src/config.rs:188` 的 `read_only` 是**配置级全局开关**（`SIDUO_SERVE_READ_ONLY` / `--read-only`）；客户端令牌持久化在 `clients.json`（上限 128）；`apps/desktop/src-tauri/src/acp_bridge/payload_policy.rs:204` 的 `transform_server_payload` 是桌面端唯一的 JSON 级脱敏入口（`ws_protocol.rs:192` 调用）；`apps/desktop/src-tauri/src/snapshots.rs:17` 的快照上限 100；`ui/src/platform/policy.ts` 目前只按「是不是 Tauri」推断客户端环境。

## 执行约定

- 用户可见行为变更先改 `docs/specs/<id>/{PRODUCT,TECH}.md`，再写代码（宪法 I）。两份新规格已落盘（草稿），本方案不重复定义行为，只定义实现顺序与阶段划分。
- 每批结束 `scripts/presubmit.ps1` 全绿；不跳过 hook、不注释失败测试（宪法 II）。
- 安全边界只收紧不放宽；不新增用户级关闭开关；回滚以发布为单位（宪法 III）。
- 不新增后台服务与常驻进程；不新增第三方推送服务（宪法 IV/VII）。
- 新增文案走 `t()`，中英成对；拒绝原因若进入模型上下文，属模型可见面变更，需 `docs/evaluation/` 证据（`docs/model-visible-surface.md`）。
- 规模估算：S ≤ 0.5 天；M 1–2 天；L 3–5 天；**XL 5–8 天**（单人；XL 用于「大搬迁 + 30 余处测试 crate 归属变更」类高隐性回归风险批次）。
- **本方案的前置条件**：ADR 0011 采纳。0011 未采纳前，治理裁决的唯一裁决者尚未确立，抽取出来的 crate 边界会立刻再变。**0011 若被否决，H 批全部作废并重写。**

## 一句话方案

把治理能力从「桌面 crate 内的模块」提升为「两个宿主共用的独立 crate」，让服务宿主在**语义层与事后层**达到与桌面端同等的保护等级（脱敏、裁决、快照、审计同一份实现），桌面端保留进程层这一最高档；在此基础上引入**客户端形态分层**（完整 / 观察 / 遥控），让手机端以「推送 + 审批 + 观察」的遥控器形态进入，**不要求服务宿主跑打补丁的 goose**。

---

## 1. 目标与非目标

### 目标

1. **一次实现、两处消费**：治理裁决、凭据代理、治理审计、快照回滚、工具输出脱敏在桌面宿主与服务宿主间**只有一份代码**（`host-parity` FR-001）。
2. **服务宿主停止原样透传**：`apps/server/src/bridge.rs:112` 的转发路径接入共享脱敏，失败即 fail-closed（FR-002、FR-005）。
3. **脱敏规则单一真源**：内置正则、用户自定义规则、运行期登记密钥值集中为一份清单，三处消费点同源；`check-redaction-parity.ps1` 扩展覆盖服务宿主（FR-003）。
4. **进程层如实分档**：服务宿主在进程层标「不可用」，「部分」与「仅事后兜底」不得呈现为「已拦截」（FR-007）；残余差异在保护矩阵、`README.md`、`docs/server-mode.md` **三处同时**标注（FR-008）。
5. **能力按后端而非按宿主判定 `allow`**：`allow` 自动放行只给内置 goose，服务宿主上的上游 `goose-acp` 保留人工审批（FR-010）。
6. **端分层**：形态声明 → 授予能力集 → 界面按授予结果渲染；遥控端只做推送、审批、进度观察三件事（`client-tiers` FR-001~FR-003）。
7. **事件推送可用**：服务宿主把审批请求、任务进度、回合完成推给已订阅客户端；遥控端以 PWA 形态交付（FR-005、FR-010）。
8. **身份模型对齐**：`read_only` 从配置级全局开关下沉为**每客户端令牌**属性，与桌面端局域网配对的只读链接语义一致（FR-007）。

### 非目标

1. **不在服务宿主实现 Linux 进程层**（Job Object / 受限令牌 / 目录 ACL 的 Linux 等价物）：本版本标「不可用」，不引入 cgroup/seccomp/独立低权账户。
2. **不要求服务宿主跑打补丁的 goose**：Linux 补丁适配是独立可选工作项（§5.3），不作为对等的前置条件。
3. **不做多用户 / RBAC / 租户隔离**：仍是单管理员 + 客户端令牌模型。
4. **不做原生手机 App**：不引入应用商店账号、签名证书与推送服务账号；先 PWA。
5. **不重写传输层**：既有 `/pair` + `/config.json` + `/acp` 握手流程保持可用，新增字段为可选。
6. **不改变 Windows 桌面端的任何用户可见行为**。
7. **不摘除桌面 crate 的 `compile_error!` 闸门**（`main.rs:4`）。
8. **不承诺撤回已进入模型上下文的内容**：服务宿主跑上游 `goose-acp`，进程内缝隙不可得；只承诺宿主侧可达的部分。

---

## 2. 关键事实与由此得出的约束

### 2.1 crate 布局：没有 workspace，只有 path 依赖

仓库根**没有** `Cargo.toml`；`apps/desktop/src-tauri/Cargo.toml` 与 `apps/server/Cargo.toml` **各自是独立 package**，`apps/server/Cargo.toml:15` 甚至显式写了空 `[workspace]` 表以避免被父目录吸附。

**推论**：`apps/governance` 不能作为 workspace member 加入，只能作为 **path 依赖**被两个独立 package 各自引用（`governance = { path = "../../governance" }`）。代价是：

- 两个 package 各自编译一份 `governance`（无共享 target 目录），CI 时间增加；
- `governance` 的依赖版本必须在**两个 package 里分别声明**且保持一致，需要门禁校验；
- `apps/server/Cargo.toml` 的空 `[workspace]` 表必须保留（否则会被父目录吸附而引入意外成员）。

**推论 2**：`governance` 必须**不含 Tauri 依赖**，否则服务宿主会被拖入 Tauri 依赖树（Linux 上无法编译，且违反 NFR-003「不新增运行时依赖」）。

### 2.2 tauri 依赖点：4 个文件、5 处

`governance` 中依赖 tauri 的位置：

| 文件 | 依赖形式 | 能否剥离 |
|---|---|---|
| `hooks.rs:29` | `use tauri::Emitter;` + `:90` 的 `static APP: OnceLock<Mutex<Option<tauri::AppHandle>>>` | **能**：把「向 UI 推事件」抽象为 trait（`trait EventSink { fn emit(&self, event, payload); }`），桌面侧用 Tauri 实现，服务侧用 WebSocket 实现 |
| `proc.rs:400,410` | 两个 `#[tauri::command]`（Job 相关） | **能**：命令外壳留在桌面 crate，命令体下沉到 `governance-core`；但 `proc.rs` 的**实现**是 Win32 专属 → 整个文件归 `governance-win` |
| `report.rs:334` | `#[tauri::command] governance_report` | **能**：命令外壳留桌面，报告生成本体（纯逻辑）下沉 |
| `selfcheck.rs:218` | `#[tauri::command] governance_selfcheck` | **能**：同上 |

**结论**：`governance` 拆为两个 crate——

- `apps/governance-core`（跨宿主，无 Tauri、无 Win32）：`policy.rs`、`intent.rs`、`audit.rs`、`config.rs`、`bridge.rs`（裁决部分）、`report.rs`（生成部分）、`selfcheck.rs`（演示部分）、快照与脱敏规则清单。**约 3.6k 行**。
- `apps/governance-win`（仅桌面，Win32）：`proc.rs`（Job、受限令牌）+ Tauri 命令外壳。**约 0.5k 行**。

`hooks.rs`（656 行）的 `tauri::Emitter` 通过 `EventSink` trait 注入。

### 2.3 桥层裁决已经覆盖三类传输

`governance/bridge.rs:43` 的 `Transport` 枚举含 `Sidecar`（内置）、`ChildStdio`（外部 stdio）、`RemoteWs`（远端 wss）三种。**服务宿主跑的上游 `goose-acp` 正是 `ChildStdio`**。

**推论**：服务宿主接入裁决**不需要新的传输类型**，只需把「`ChildStdio` 的裁决由宿主侧执行」这件事接上——服务宿主当前把 `session/request_permission` **原样转发**给浏览器（`server-web-mode` FR-006），改为由共享网关先求值。

### 2.4 保护自检已落地（修正此前判断）

`governance/selfcheck.rs`（302 行）+ `main.rs:541` 注册 + `CapabilityGuide.tsx:197,323,337` 的「保护自检」卡片 + `.md`/`.json` 导出入口**均已存在**。因此：

- `host-parity` FR-011（治理报告导出）与 AC-010 的**服务宿主侧**部分是真缺口（桌面侧已有）；
- `differentiation-visibility` 的 AC-015「保护自检卡片」**实际已实现**，该 AC 应从"未勾"改为"已实现待取证"；
- 本方案**不重复实现**保护自检，只做「服务宿主侧可用」。

### 2.5 补丁预算：40 个，本方案不动补丁

`patches/goose/*.patch` 40 个（私有进程内 25 个），新增 14327 行。治理主体已在宿主侧，**本方案不需要新增或删除任何补丁**（`host-parity` FR-008 与 ADR 0012 决策 8）。Linux 补丁适配是**独立可选工作项**，不在本方案批次内。

---

## 3. 阶段划分

| 批次 | 内容 | 出口标准 | 规模 |
|---|---|---|---|
| **P0** 规格与战略对齐 | 两份新规格转「待批准」并收敛；修订 6 份既有规格；**`docs/product-strategy.md` 定位句、支柱 4、阶段 2 路线修订**（ADR 0012 决策 10）；ADR 0012 与 0011 的状态处理 | `npm run check:specs` + `analyze:specs` 无新增发现；`check-doc-facts` 一致；战略文档修订留痕 | M |
| **H0** 可行性探针 | 在 Linux 上以现有 40 个补丁试打一份 `goose-acp`，产出「通过/失败/需改」清单；**只做探针，不改生产代码** | 探针报告落 `docs/audit/`；明确 4 个 Windows 专属补丁（`0001`/`0025`/`0041`/`0043`）与 hooks 三补丁的失败原因 | M |
| **H1** crate 抽取（纯搬迁） | `apps/governance-core` + `apps/governance-win` 落地；`governance/` 原样迁出，**不改任何行为**；桌面端改为 path 依赖 | 桌面端全部既有测试通过；`cargo clippy -D warnings` 通过；**行为零变化**（用同一 fixture 比对判定结果） | **XL** |
| **H2** tauri 依赖剥离 | `EventSink` trait 引入；`hooks.rs` 的 `tauri::Emitter` 改为 trait 实现；三个 `#[tauri::command]` 外壳下沉/上移 | `apps/governance-core` 的依赖树中**无 tauri**（门禁断言）；`cargo tree` 检查通过 | M |
| **H3** 脱敏单一真源 | 规则清单落地（内置正则 + 自定义规则位置 + 运行期登记）；三处消费点改为读清单；`check-redaction-parity.ps1` 扩展覆盖服务宿主 | 清单变更后三处同时生效；`check-redaction-parity` 通过且**规则只紧不松** | L |
| **H4** 服务宿主接入脱敏 | `apps/server/src/bridge.rs:112` 的转发路径接入共享脱敏（行模式入口）；失败即 fail-closed | 伪造令牌样本经服务宿主转发后客户端收到掩码；规则文件损坏时输出被拒而非原文透传（AC-002） | M |
| **H5** 服务宿主接入裁决 | `session/request_permission` 由共享网关求值；`allow` 仅内置 goose 自动放行；上游 `goose-acp` 保留人工审批 | 同一高危命令在两端判定**逐条一致**（AC-001）；服务宿主上 `allow` 仍出现人工审批（AC-004） | L |
| **H6** 服务宿主事后层 | 快照（独立 `--git-dir`）、diff、回滚、审计接入；与桌面端同构 | 快照→diff→回滚全流程可用；同一命令序列在两端产生语义一致的快照点（AC-006） | L |
| **H7** 矩阵分档与残余差异 | 保护矩阵改为「后端 × 三层深度」；服务宿主进程层标「不可用」；残余差异三处标注；逐后端探测写 `kind=probe` | 矩阵与两处文档三处一致；无「等价」表述（AC-007、AC-008） | M |
| **H8** 治理报告跨宿主 | 服务宿主侧报告导出（`.md` + `.json`） | 导出结构与桌面端一致（AC-010） | S |
| **C1** 形态与授予 | 握手新增可选 `clientTier`；服务端计算 `grantedCapabilities`；`ui/src/platform/policy.ts` 改为「宿主能力 ∩ 授予能力」 | 三种形态的授予集差异符合 FR-003（AC-001、AC-002）；桌面端握手行为不变 | L |
| **C2** 未授予的明确拒绝 | 服务端返回结构化拒绝（能力 ID + 原因）；前端区分「形态不支持」与「接口不存在」 | 遥控端写请求被明确拒绝且不伪装成功（AC-003） | M |
| **C3** 事件推送 | 服务宿主推送通道（优先复用 `/acp` 连接内消息）；载荷复用既有审批/进度结构且经脱敏 | 推送 p95 ≤ 2 s；载荷无密钥与未脱敏片段（AC-004）；`capabilities.notifications` 翻为 `true` | L |
| **C4** per-client 只读 | `clients.json` 条目扩展为 `{token, readOnly, tier, createdAt}`；`--read-only` 退化为新建客户端默认值；管理界面可见可调 | 只读/写客户端并存互不影响；重启后属性仍生效（AC-005）；旧条目兼容读取 | M |
| **C5** 遥控端 PWA | manifest + Service Worker；Web Push 订阅与 VAPID 密钥；构建期按形态裁剪模块 | 可安装；推送被拒时明确降级且会话可用（AC-009）；体积 ≤ 完整端 40%（AC-012） | L |
| **C6** 审批等价性 | 遥控端审批与桌面端逐字段一致 | 后端侧记录的审批结果逐字段相同（AC-007） | M |
| **C7** 门禁与文档 | 新增 `check-host-parity.mjs`、`check-client-tiers.mjs`；`README.md`、`docs/server-mode.md`、`docs/runbook.md`、ADR 索引同步 | 全部脚本绿；新规格 AC 全勾后 `server-web-mode` 的 12 条未勾验收可一并收敛 | M |

依赖关系：

```
ADR 0011 采纳 ──► P0 ──► H0 ──► H1 ──► H2 ──► H3 ──► H4 ──► H5 ──► H6 ──► H7 ──► H8
                  │
                  └─► C1 ──► C2 ──► C3 ──► C4 ──► C6 ──► C5
```

- **H1→H2→H3 是强顺序**（抽取 → 剥离依赖 → 规则收敛），不可并行。
- **H3 必须早于 H4**（先有清单，服务宿主才有可消费的脱敏）。
- **C3 依赖 H3**（推送载荷脱敏依赖共享清单）。
- **C5 与 C6 可在 C3/C4 之后并行**。
- **H0 可与 P0 并行**（只读探针，不改代码）。
- **H7 依赖 H5 与 H6**（矩阵档位需要裁决与事后层都已接入才能如实分档）。

---

## 4. 四个高风险批次的设计要点

### 4.1 H1 crate 抽取：先纯搬迁，再谈结构

**风险**：搬迁牵动桌面端全部治理调用点与 30 余处测试的 crate 归属，可能出现「行为未变但依赖方向变错」的隐性回归。

**做法**：

1. **第一步只搬不改**：把 10 个文件原样 `git mv` 到 `apps/governance-core/src/`，`mod.rs` 的模块声明照搬，`use crate::governance::X` 改为 `use siduo_governance_core::X`。
2. **第二步补 crate 壳**：`apps/governance-core/Cargo.toml` 声明 `serde`、`serde_json`、`serde_yaml`、`regex`、`sha2`、`sha1`、`zeroize`（沿用桌面现有版本号，**不新增依赖**）。
3. **第三步拆 Win32**：`proc.rs` 移到 `apps/governance-win/`，桌面侧以 path 依赖引用；服务侧**不引用**。
4. **每步跑** `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml` + `cargo clippy -- -D warnings`，全绿才进下一步。
5. **行为零变化的验证**：在搬迁前后用同一 fixture 集跑判定结果比对，差异必须为 0（不是"测试通过"，是"结果相同"）。

**不做的事**：不在搬迁步同时改判定语义、不同时改脱敏规则、不同时动补丁。任何行为改动都放到 H3/H4/H5 的专门批次。

### 4.2 H3 脱敏单一真源：清单格式与"只紧不松"

**清单形态**：机器可读（TOML 或 JSON），放 `apps/governance-core/` 下并用 `include_str!` 编译进二进制（与 `backendContract.json` 现有做法一致——`ui/src/backendContract.json` 已被 `include_str!` 解析）。**不放数据目录**，避免运行期可改导致两侧漂移。

**三处消费点**：

| 消费点 | 现状 | 改后 |
|---|---|---|
| `apps/desktop/src-tauri/src/redaction.rs` | 自带一份正则 | 读清单 |
| `ui/src/redaction.ts` | 自带一份正则 | 由构建期从清单生成（与 `backendContract.json` 同机制），**不手写** |
| `apps/server/src/redaction.rs:18` | 自带 10 条 | 读清单 |
| `patches/goose/0048-*` | 补丁内嵌正则 | **保持补丁原样**（不改写 `.patch`，会破坏补丁哈希与 `check-patch-compat.ps1` 的可复现性） |

**goose 补丁这一处是刻意的不一致**：`0048` 的进程内脱敏（工具结果进入模型上下文前）只能在进程内做，其正则无法在构建期从清单改写。因此**清单不是补丁的真源**，而是「宿主侧」的真源；两者的**规则集必须一致**，由 `check-redaction-parity.ps1` 断言（该脚本当前已比对三处，扩展为四方）。

**"只紧不松"**：改清单时，内置正则**只允许增补不允许删除或放宽**；门禁记录基线，新增规则必须通过、删除规则必须失败（除非同步放宽了 UI 兜底）。

### 4.3 H5 服务宿主接入裁决：`allow` 的判定依据

**风险**：服务宿主跑的上游 `goose-acp` 若被误判为"内置 goose"，`allow` 规则将自动放行——这是**安全放宽**，直接违反宪法 III。

**做法**：

- 判定依据是**后端标识**（`BackendProfile` 的 `is_bundled_goose` 之类既有字段），**不是宿主标识**、不是可执行文件名、不是路径。
- 服务宿主配置 `backends.json` 时，内置 goose 条目与外部 `goose-acp` 条目必须能被区分；**同名不同来源**要能区分（外部条目带 `source: external` 之类标记）。
- 门禁：新增一条测试断言「服务宿主上 `allow` 规则**必须**出现人工审批」，且该测试在 H5 前后都必须通过（即搬迁不能意外改变它）。

**另一个风险**：服务宿主当前把权限请求**原样转发**给浏览器，浏览器端可能有"批准"按钮。接入裁决后，`forbidden` 的后端不再收到请求——**这改变了用户可见行为**（原本能在网页上批准的某些操作现在被拒）。必须在 `server-web-mode` 规格里显式写明，并给 `host-parity` 的 AC 加一条"拒绝原因在 UI 上可读"。

### 4.4 C3 事件推送：复用 `/acp` 还是独立连接

**两种方案**：

| 方案 | 优点 | 代价 |
|---|---|---|
| A. 复用 `/acp` 连接内发消息 | 不新增连接类型；鉴权天然复用客户端令牌 | 推送与会话共享生命周期——会话关闭即失去推送；且推送消息混在 ACP 帧流里，需客户端侧分流 |
| B. 独立 `/events` WebSocket | 生命周期解耦；推送与流式互不阻塞 | 新增连接类型与鉴权路径；多一个端点 |

**倾向 A**（宪法 VII：不为假设中的需求增加抽象），但**必须先验证**：遥控端的主要场景是「会话还在跑、人不在电脑前」，此时 `/acp` 连接仍在。若验证发现 A 在「会话已结束但仍需通知」场景下不可用，再在 C3 批次内切到 B——**不预先引入**。

**VAPID 密钥**：属密钥，按宪法 III 存放在宿主数据目录（权限 0600），不进前端存储、不进日志。**Web Push 是可选增强**：授权被拒或环境禁用时，遥控端降级为「仅应用内查看」且会话可用（`client-tiers` FR-010）。

---

## 5. 被否方案

- **纯服务器为主（废掉桌面端）**：违背零账号与「代码不出本机」，丢掉 Windows 凭据管理器、Job Object、单实例、文件监听——这些是**安全前提**不是偏好。桌面端被降级后服务宿主只能在 Linux 上做语义层与事后层，整体保护等级**低于**现状桌面端。否决。
- **桌面为主 + 服务器仅作次要形态**：安全，但放弃「多端」的最大想象空间；且现状服务器端的未脱敏实时输出会长期存在，一个文档承认"不等同"的形态仍会被用于真实项目。否决。
- **让服务宿主跑打过补丁的 goose 作为对等前置条件**：技术可行（2027-01-01 WSL2 试打 40/40 全部应用成功，Windows 专属行为均已 `#[cfg(windows)]` 隔离）；但宿主侧脱敏已覆盖工具输出脱敏，goose 进程内缝隙是**重复覆盖**而非**新增覆盖**——按宪法 IV「能通过 ACP 或配置解决的，不写补丁」，不值得为此新增 Linux 构建链；**且治理主体已不在补丁里**，做完仍得不到进程层。降级为 H0 探针产出的独立可选工作项（§3 H0），不作为前置。否决作为前置条件。
- **服务宿主实现 Linux 进程层**（cgroup/seccomp/独立低权账户）：能真正围住文件系统，但引入新机制与新依赖，违反宪法 IV/VII，且与「不承诺完整沙箱」的既有立场冲突。否决；进程层标「不可用」。
- **手机端原生 App**：需要应用商店账号、签名证书与推送服务账号，与零账号定位冲突；需求未验证前投入不可回收。否决；先 PWA（C5）。
- **治理做成独立常驻守护进程**：与宪法 IV/VII 冲突，多一套生命周期与升级路径；ADR 0011 已明确默认不做。否决。
- **按「宿主」而非「形态」分层**（现状）：无法表达「服务宿主上的完整 Web 端」与「手机遥控端」的差异——同为浏览器但诉求相反。否决。

---

## 6. 风险与代价

| 风险 | 影响 | 缓解 |
|---|---|---|
| **H1 搬迁的隐性回归** | 判定结果在无测试覆盖处悄悄变化 | 搬迁只做 `git mv`；用同一 fixture 比对搬迁前后结果，差异必须为 0 |
| **H5 把外部 `goose-acp` 误判为内置** | `allow` 自动放行 → **安全放宽**，违反宪法 III | 判定依据锁死为后端标识；新增"服务宿主上 `allow` 必须人工审批"的常驻测试 |
| **H3 的补丁侧不一致** | 宿主侧清单与 `0048` 进程内正则漂移 | 补丁**不改写**；由 `check-redaction-parity.ps1` 断言四方一致；规则集只紧不松 |
| **H4 的 fail-closed 误伤** | 规则文件损坏时全部输出被拒，用户以为后端坏了 | 拒绝时给可操作原因（`policy-load-error`）；`docs/evaluation/` 留样本 |
| **H5 改变用户可见行为** | 原本能在网页批准的某些操作现在被拒 | 在 `server-web-mode` 规格显式写明；拒绝原因 UI 可读 |
| **H6 快照在并发写入下不稳定** | 回滚到错误状态 | `--git-dir` 独立存储 + 上限 100 + 与桌面端同一 fixture 比对 |
| **C1 授予计算散落** | 服务端算一套、前端判一套 → 形态漂移 | 授予集由服务端计算并下发，客户端只消费；`check-client-tiers.mjs` 断言 |
| **C3 推送不可用被当成失败** | 浏览器策略/企业环境禁用 Web Push | 推送是可选增强，降级为「仅应用内查看」且会话可用；不得作为 AC 的唯一成功路径 |
| **C4 两个只读来源并存** | 全局开关与每客户端属性认知混乱 | 全局退化为「新建客户端的默认值」，界面明确区分 |
| **C5 构建链不支持多入口** | 体积目标（≤40%）无法达成 | 已在规格假设中标注；不达标时先调目标而非放弃裁剪 |
| **crate 无 workspace 的成本** | 两处各编译一份、依赖版本需双份声明 | 依赖版本由门禁校验一致；CI 时间增量记入成本 |
| **P0 的战略文档修订** | 定位句改动涉及对外材料与 README | 按战略文档自身「修订规则」留痕；README 同步 |

---

## 7. 验证

### 7.1 每批必跑

`scripts/presubmit.ps1` 全绿是「完成」的最低标准（宪法 II）。日常用 `-SkipE2e -SkipPatchCompat` 快速迭代。

### 7.2 阶段专属验证

| 批次 | 验证 | 对应 AC |
|---|---|---|
| P0 | `npm run check:specs`、`npm run analyze:specs`、`node scripts/check-doc-facts.mjs`、ADR 索引与状态一致 | — |
| H0 | 探针报告逐补丁列出通过/失败/需改；失败项归类到 Windows 专属 vs 真实缺陷 | — |
| H1 | 桌面端既有测试 + `cargo clippy -D warnings`；**搬迁前后判定结果比对差异为 0** | FR-001 |
| H2 | `cargo tree` 断言 `governance-core` 依赖树中无 `tauri`（新增门禁） | NFR-003 |
| H3 | 清单变更后三处同时生效；`check-redaction-parity.ps1` 通过；规则删除导致门禁失败 | FR-003 / AC-003 |
| H4 | 伪造令牌样本（≥12 条）经服务宿主转发后客户端收到掩码；规则损坏时输出被拒 | FR-002 / AC-002 |
| H5 | 同一 fixture 集两端判定逐条比对；服务宿主 `allow` 仍人工审批；裁决只发生一次（同一 request id 不出现两条裁决记录） | FR-004/FR-010 / AC-001 / AC-004 / AC-012 |
| H6 | 快照→diff→回滚全流程；同一命令序列两端快照点语义一致 | FR-006 / FR-014 / AC-006 |
| H7 | 矩阵进程层标「不可用」；`kind=probe` 事件写入审计；三处文档一致且无「等价」表述 | FR-007/008/009 / AC-007/008/009 |
| H8 | 服务宿主导出 `.md` + `.json`，结构与桌面端一致 | FR-011 / AC-010 |
| C1 | 三形态授予集差异；桌面端握手行为不变 | FR-001/002 / AC-001 |
| C2 | 未授予调用返回结构化拒绝；前端不伪装成功 | FR-004 / AC-003 |
| C3 | 推送 p95 ≤ 2 s；载荷无密钥与未脱敏片段；转发路径阻塞 ≤ 50 ms | FR-005/006 / AC-004 |
| C4 | 只读/写客户端并存；重启后属性仍生效；旧条目兼容 | FR-007 / AC-005 |
| C5 | PWA 可安装；推送被拒时明确降级且会话可用；体积 ≤ 40% | FR-010 / AC-009 / AC-012 |
| C6 | 桌面端与遥控端处理同一 request id，后端侧结果逐字段一致 | FR-011 / AC-007 |
| C7 | 全部脚本绿；新规格 AC 全勾后收敛 `server-web-mode` 的 12 条 | NFR-002 |

### 7.3 人工验证（无法自动化）

- 真实 Ubuntu 主机上的 `siduo-serve` 部署、`ui/dist` 加载与宝塔/nginx 反代。
- 真机手机上的 PWA 安装、Web Push 授权与送达。
- Web Push 被禁环境（企业策略 / 浏览器设置）下的降级提示。
- 服务宿主多客户端并发的推送扇出与丢包表现。
- 签名与证书链不属本方案（属 `release-trust`）。

### 7.4 新增门禁脚本

| 脚本 | 断言 |
|---|---|
| `scripts/check-host-parity.mjs` | `governance-core` 被两个 package 引用；无服务端专有的治理/脱敏副本；`governance-core` 依赖树无 `tauri` |
| `scripts/check-client-tiers.mjs` | 形态→能力映射表唯一；服务端与客户端同源消费；`clients.json` schema 一致 |

两脚本纳入 `scripts/presubmit.ps1`。

---

## 8. 规格与文档落盘

### 8.1 已落盘的新增规格

| 目录 | 状态 | 关键 FR 覆盖 |
|---|---|---|
| `docs/specs/host-parity/` | 草稿 | FR-001 单一实现、FR-002 服务宿主脱敏、FR-003 单一真源、FR-004/FR-010 裁决与 `allow`、FR-005 fail-closed、FR-006/FR-014 事后层、FR-007 矩阵分档、FR-008 三处标注、FR-009 探测、FR-011 报告、FR-012/FR-013 数据与凭据边界 |
| `docs/specs/client-tiers/` | 草稿 | FR-001 形态声明、FR-002 授予、FR-003 三档差异、FR-004 明确拒绝、FR-005 推送、FR-006 载荷脱敏、FR-007 per-client 只读、FR-008 能力声明、FR-009 降级、FR-010 PWA、FR-011 审批等价、FR-012 可见性、FR-013 Web 端不变 |

两份规格的 `SC-###` 含数字或标注 `[非构建型]`；每条 `AC-###` 至少引用一个 `FR-###`/`NFR-###`；每个 `FR-###`/`NFR-###` 至少被一条 AC 覆盖；`TECH.md` 含七节且「复杂度跟踪」为实质内容（各 3 条）。

**注意 `check-specs.mjs` 只在「功能需求」章节解析 `FR-###`/`NFR-###`**：NFR 必须写在「功能需求」章节内（可用 `**非功能需求（NFR）**` 作小标题），**不得另起 `## 非功能需求` 一节**——否则所有 AC 的 NFR 引用会被判为 unknown。

### 8.2 需要修订的既有规格

| 目录 | 改什么 |
|---|---|
| `server-web-mode` | 12 条未勾验收逐条收敛；新增「服务宿主继承护栏」后的能力面更新（`notifications` 翻为 `true`、新增 `clientTier`/`grantedCapabilities` 字段、per-client 只读）；删除「保护能力不对等」的现状描述并改为「语义层与事后层对等、进程层不可用」；**权限请求不再原样转发**（H5 带来的用户可见变化） |
| `multi-backend` | 保护矩阵口径改为「后端 × 三层深度」；`allow` 自动放行的判定依据；审计与用量扩展 |
| `backend-contract` | 新增跨宿主能力 ID 与宿主维度；`contractVersion` 升版后三处同步（`payload_policy.rs` 断言、`capability-map.json`、`ui/src/backendContract.json`） |
| `command-policy` | 求值权威在共享 crate；`allow` 自动放行仅内置 goose（宿主无关）；fail-closed 与超时按 `forbidden` |
| `workspace-trust` | 服务宿主侧的信任判定归属（共享 crate） |
| `differentiation-visibility` | 保护矩阵露出改写（复用 `tool-governance-gateway` 的口径）；**AC-015 保护自检实际已实现，应从"未勾"改为"已实现待取证"** |
| `read-only-pairing` | 只读语义与 per-client 只读对齐（桌面配对链接 vs 服务宿主令牌） |
| `tool-governance-gateway` | 治理网关的宿主归属（跨宿主复用）；进程层在服务宿主不可用 |

### 8.3 非规格文档同步（漏一项门禁就红）

`docs/product-strategy.md`（定位句、支柱 4、阶段 2、路线节点、修订记录）、`docs/adr/README.md`（0012 索引行与状态说明）、`docs/adr/0011`（宿主复用表述）、`docs/adr/0008`/`0009`（0011 采纳后标为「已取代」）、`README.md`（已知限制、双宿主说明）、`docs/server-mode.md`（对等后的残余差异）、`docs/runbook.md`（服务宿主部署与升级）、`docs/security/command-capabilities.md`（进程层矩阵）、`docs/specs/README.md`（索引表已加两行）、`docs/compatibility/acp-backends.md`（后端治理矩阵）。

### 8.4 门禁脚本影响

- `scripts/check-capabilities.mjs`：H5 若新增 Tauri 命令（如服务宿主侧的拒绝原因命令）必须**三点同步**（`main.rs` 注册、`build.rs` 声明、`capabilities/*.json` 允许）。
- `scripts/check-redaction-parity.ps1`：从三处比对扩为四方（新增服务宿主）；改为「清单为真源 + 校验阶段断言」，**不在构建时改写 `.patch`**。
- `scripts/check-complexity-tracking.mjs`：新增源码目录 `apps/governance-core/`、`apps/governance-win/` 必然触发门禁；两份新规格的复杂度跟踪已是实质内容。
- `scripts/check-doc-facts.mjs`：`docs/specs/README.md` 索引须覆盖两个新目录且状态与 PRODUCT 一致（已加行，状态为「草稿」）。
- `scripts/check-i18n-visible.mjs`：新增文案（拒绝原因、形态名称、推送状态）全部进 `ui/src/i18n.ts` 中英成对。
- `docs/model-visible-surface.md` + `check-model-surface.mjs --strict`：拒绝原因进入模型上下文属模型可见面，需 `docs/evaluation/` 留评测记录。

---

## 9. 已定稿（2027-01-01 评审）

- **不要求服务宿主跑打补丁的 goose**：护栏主体在宿主侧，Linux 补丁适配是独立可选工作项（ADR 0012 决策 8）。H0 探针只为**量化差距**，不作为前置。
- **进程层在服务宿主标「不可用」**，不实现 Linux 进程层，不引入 cgroup/seccomp（宪法 IV/VII）。
- **「双宿主对等」= 语义层 + 事后层对等**，不是全栈等价；三处文档必须如实标注残余差异。
- **`allow` 自动放行的判定依据是后端标识**，与宿主无关；服务宿主上的上游 `goose-acp` 保留人工审批。
- **治理不可用（含裁决超时）一律按 `forbidden`**，不降级为 `prompt`。
- **脱敏清单是宿主侧真源**；goose 补丁 `0048` 因进程内脱敏只能在进程内做，**保持原样不改写**，四方一致性由门禁断言。
- **crate 布局用 path 依赖**（仓库根无 `Cargo.toml`，两个 package 各自独立）；`apps/governance-core` **不含 tauri 依赖**，由 `EventSink` trait 解耦。
- **形态分层不改桌面端与既有 Web 端行为**；遥控端只做推送、审批、进度观察三件事。
- **推送首选复用 `/acp` 连接内消息**（不预先引入新连接类型），若验证发现「会话已结束仍需通知」不可用，再在 C3 批次内切到独立 `/events`。
- **手机端先 PWA**，原生 App 待需求验证后另议；Web Push 是可选增强，不可用即降级。
- **多用户 / RBAC / 租户隔离不在本方案**，留作后续决策。

## 10. 待验证前提

- ADR 0011 是否采纳（决定 H 批是否成立）。
- `governance` 四个文件的 tauri 依赖能否全部经 `EventSink` 解耦（`proc.rs` 走 crate 拆分而非 trait）。
- 服务宿主上上游 `goose-acp` 的权限请求时机与形态（是否发 `session/request_permission`、是否支持 hooks）——进 FR-009 的探测项，未探测即标「未探测」。
- 前端构建链是否支持按形态裁剪的多入口产物（影响 SC-003 的 40% 体积目标）。
- Web Push 在目标浏览器与企业环境下的授权率与送达率。
- crate 无 workspace 带来的 CI 时间增量。
- `apps/server` 跑上游 `goose-acp` 时，`backends.json` 中内置 goose 条目与外部条目的可区分性（影响 H5 的 `allow` 判定）。
