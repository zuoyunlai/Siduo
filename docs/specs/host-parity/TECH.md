# 宿主护栏对等 — Tech

- 关联 `PRODUCT.md`：`docs/specs/host-parity/PRODUCT.md`
- 关联 ADR：[`docs/adr/0012-dual-host-parity-client-tiers.md`](../../adr/0012-dual-host-parity-client-tiers.md)

## 现状代码

**治理实现目前完全在桌面 crate 内**：

- `apps/desktop/src-tauri/src/governance/` 共 **4721 行 / 10 个文件**：`audit.rs`、`bridge.rs`、`config.rs`、`hooks.rs`、`intent.rs`、`mod.rs`、`policy.rs`、`proc.rs`、`report.rs`、`selfcheck.rs`。
- `governance/bridge.rs:43` 定义 `Transport` 枚举，含 `Sidecar`、`ChildStdio`、`RemoteWs` 三种传输——**桥层裁决已经覆盖外部 stdio 与远端 wss**，缺的只是服务宿主这个宿主形态。
- `governance/policy.rs` 是唯一的策略求值实现；`governance/proc.rs` 是 Windows 进程层（Job Object、受限令牌）；`governance/report.rs` 生成治理报告。
- 桌面 crate 有 `compile_error!("Siduo desktop currently supports Windows only")` 闸门，`governance/` 位于该 crate 内，因此**当前无法被 Linux 侧引用**。

**服务宿主的现状**：

- `apps/server/` 是独立 crate `siduo-serve`，无头 HTTP + WebSocket，不依赖 Tauri/WebKit/GTK。
- `apps/server/src/bridge.rs:112` 把后端 stdout 行**原样** `send_text` 给客户端；stderr 只进日志（`:169` 走 `LogSink` 的 `redact`）。
- `apps/server/src/redaction.rs:18` 有与桌面相同的 10 条内置令牌正则，但 `:1` 的注释自述「applies them to its own log output; tool output redaction parity for the external ACP backend is tracked separately」——**脱敏只作用于日志，不作用于转发给客户端的工具输出**。
- `apps/server/src/runtime_config.rs:198` 的 `capabilities()` 是服务端能力声明；`apps/server/src/config.rs:188` 的 `read_only` 是**配置级全局开关**。
- 服务宿主跑上游未打补丁的 `goose-acp`，因此**没有**进程内缝隙：工作区信任过滤（补丁 `0052`）、工具结果进入模型上下文前脱敏（`0034`/`0041`/`0048`）、hooks/技能语义都不继承。

**桌面端的脱敏链路**：

- `apps/desktop/src-tauri/src/acp_bridge/payload_policy.rs:204` 的 `transform_server_payload` 是服务端帧的 JSON 级脱敏入口。
- `apps/desktop/src-tauri/src/acp_bridge/ws_protocol.rs:192` 在写端调用它。
- 规则真源当前是三处手改：`ui/src/redaction.ts`、`apps/desktop/src-tauri/src/redaction.rs`、`patches/goose/0048-secret-hygiene-bundle.patch`，由 `scripts/check-redaction-parity.ps1` 比对。

**已有的跨宿主共享物**：

- 前端 `ui/dist` 被桌面与服务宿主共用。
- `apps/server/src/backends.rs` 的后端配置 schema 与桌面 `backend_runtime.rs` 同版本。
- `apps/server` 的 25 个设置分区与桌面同源（`SERVER_SETTINGS_SECTIONS`）。

## 方案要点

### 1. 治理抽为独立 crate（FR-001）

把 `apps/desktop/src-tauri/src/governance/` 提升为独立 crate `apps/governance/`（以 path 依赖被两个 package 引用，不作为 Cargo 仓库成员加入），桌面与服务宿主引用同一份代码。

- **可行性依据**：`governance/` 已经是「宿主进程内、与 Tauri 无关」的纯逻辑（策略求值是纯函数；审计写文件；报告生成文本），只有 `proc.rs` 依赖 Win32。**实测 `governance/` 共 4721 行 / 10 文件，其中 4 个文件依赖 tauri**（`hooks.rs:29` 的 `use tauri::Emitter` 与 `:90` 的 `tauri::AppHandle` 静态槽、`proc.rs:400,410` 与 `report.rs:334`、`selfcheck.rs:218` 的 `#[tauri::command]`）——抽 crate 时必须一并剥离，否则服务宿主会被拖入 Tauri 依赖树。
- **拆分方式**：`governance/` 拆为 `governance-core`（跨宿主：策略、意图、审计、报告生成、桥接裁决、快照与脱敏规则清单，约 3.6k 行）与 `governance-win`（仅桌面：Job Object、受限令牌、ACL，约 0.5k 行），后者通过 trait 注入；`hooks.rs` 的 `tauri::Emitter` 改为 `EventSink` trait。服务宿主只依赖 `governance-core`，进程层能力返回「不可用」。
- **crate 布局约束**：仓库根**没有** `Cargo.toml`，`apps/desktop/src-tauri/Cargo.toml` 与 `apps/server/Cargo.toml` 各自是**独立 package**（后者还显式写了空 `[workspace]` 表）。因此 `apps/governance-core` 只能作为 **path 依赖**被两个 package 各自引用，**不能**作为 Cargo 仓库成员加入；依赖版本需在两个 package 分别声明并保持一致，需门禁校验。
- **进程层降级不得用 `compile_error!` 表达**：改为运行期能力声明（`Capability::Unavailable`），否则服务宿主连编译都过不了。这与 FR-007 的矩阵口径一致。
- **迁移路径**：先原样搬迁（不改行为），再逐个宿主接线；每步保持 presubmit 绿。搬迁涉及桌面端全部治理调用点与 30 余处测试的 crate 归属，这是本规格最大的单项成本。
- **依赖 ADR 0011**：若 0011 未采纳（治理裁决尚未确立为宿主进程内唯一裁决者），抽出的边界会立刻再变，本项应推迟。

### 2. 服务宿主接入脱敏与裁决（FR-002、FR-004）

- `apps/server/src/bridge.rs` 的 stdout/stderr 转发路径改为调用共享的 `transform_server_payload` 等价处理；由于服务侧转发的是**纯文本行**而非 ACP JSON 帧，需要在共享 crate 内提供「行模式」入口（正则直接作用于原始文本），与桌面侧的 JSON 级处理共用同一份规则清单但各自保留合适的承载形式。**规则清单同一份，正则集同一份**。
- 脱敏失败按 `forbidden` 处理（FR-005），即该次输出不以原文转发，向客户端推送一条明确的「输出因脱敏失败被抑制」通知。
- `session/request_permission` 的裁决：服务宿主当前把权限请求**原样转发**给浏览器（`server-web-mode` FR-006 明确「含工具调用/权限请求原样转发」）。接入裁决后改为由共享网关求值：`forbidden` 直接拒绝并向客户端推 `blocked` 通知；`prompt` 转发人工审批并移除 `allow_always`；`allow` **仅内置 goose 自动放行**（服务宿主上的 `goose-acp` 保留人工审批）。判定依据是**后端标识**而非宿主标识（FR-010）。

### 3. 脱敏规则单一真源（FR-003）

- 新增机器可读清单（例如 `apps/governance/redaction.toml` 或 JSON），集中内置正则、用户自定义规则的位置与运行期登记密钥的来源。
- 三处消费点改为读清单：`ui/src/redaction.ts`（渲染兜底）、`apps/desktop/src-tauri/src/redaction.rs`（宿主全链路）、服务宿主。goose 补丁侧**不改为在构建时改写 `.patch`**（会破坏补丁哈希与 `check-patch-compat.ps1` 的可复现性），而是保持补丁原样、靠宿主侧保证。
- `scripts/check-redaction-parity.ps1` 从「三处比对」改为「清单为真源 + 校验阶段断言」，并**新增覆盖服务宿主**。规则集变严不算失败、变松算失败。

### 4. 事后层跨宿主一致（FR-006、FR-014）

- 快照用独立 `--git-dir` 方案：快照存储在宿主自己的数据目录，**不读工作区配置**（工作区的 `core.hooksPath`、`core.fsmonitor` 不得影响快照），与桌面 `apps/desktop/src-tauri/src/snapshots.rs:17`（上限 100）同构。
- 服务宿主用 `git` 命令行实现（Linux 已有 git 依赖），不依赖 Windows API。
- 快照存储位置按宿主隔离（桌面在 `%LOCALAPPDATA%`，服务在 `$XDG_DATA_HOME`），互不可见。

### 5. 保护矩阵与残余差异标注（FR-007、FR-008、FR-009）

- 矩阵档位由「清单静态上限」与「该后端探测结果」取**较保守者**推导（与 ADR 0011 已定稿口径一致）。
- 探测写 `kind=probe` 审计事件（`governance/audit.rs` 已有该事件类型）。
- 服务宿主进程层一律「不可用」；未探测一律「未探测」。
- 三处标注：`ui/src/components/BackendProtectionNotice.tsx`（矩阵）、`README.md` 已知限制、`docs/server-mode.md`。**文案黑名单**：「等价」「同等保护」「完全一致」等表述不得出现（可用 `scripts/check-doc-facts.mjs` 扩展断言）。

### 6. 治理报告跨宿主一致（FR-011）

- `governance/report.rs` 的报告生成本身已是宿主无关的纯逻辑；服务宿主接入后导出 `.md` + `.json`（同桌面格式）。桌面导出入口在「设置 → 诊断」，服务宿主在网页端对应入口。

### 7. 未选方案

- **让服务宿主跑打过补丁的 Linux goose 作为对等前置**：技术上可行（2027-01-01 WSL2 试打 40/40 全部应用成功，Windows 专属行为均已 `#[cfg(windows)]` 隔离）；但宿主侧脱敏已覆盖工具输出脱敏，goose 进程内缝隙是**重复覆盖**而非**新增覆盖**——按宪法 IV「能通过 ACP 或配置解决的，不写补丁」，不值得为此新增 Linux 构建链（详见 ADR 0012 决策 8）；**且治理主体已不在补丁里**，做完仍得不到进程层。收益与方案 1 重复。降级为独立可选工作项，不阻塞本规格。
- **服务宿主实现 Linux 进程层**（cgroup / seccomp / 独立低权账户）：能真正围住文件系统，但引入新机制与新依赖，违反宪法 IV/VII，且与「不承诺完整沙箱」的既有立场冲突。本版本进程层标「不可用」。
- **把治理做成独立常驻守护进程**：与宪法 IV/VII 冲突，多一套生命周期与升级路径；ADR 0011 已明确默认不做。网关仍随宿主启停。
- **在渲染层（UI）做脱敏与裁决**：WebView 被 XSS 或恶意技能内容攻破即失效，且无法约束终端托管后端的按键流。否决。

## 宪法检查

- [x] I. 规格先行：用户可见行为（服务宿主的保护等级、矩阵档位、文案表述）已写入 `PRODUCT.md`；抽取重构本身无用户可见行为变化的部分在本规格说明中标注。
- [x] II. 验证门禁：行为变更带对应测试（AC-001～AC-014），`scripts/presubmit.ps1` 纳入 `check-host-parity.mjs` 新脚本。
- [x] III. 安全边界：**只收紧不放松**——服务宿主从「原样透传」收紧到「脱敏 + 裁决 + fail-closed」；桌面端既有判定语义与默认值不变；`forbidden > prompt > allow` 与「项目级只能收紧」不变；只读与配对默认状态不变。
- [x] IV. 补丁与依赖：不新增补丁（Linux 补丁适配不在本规格）；不新增运行时依赖、后台进程与异步运行时；新增依赖时须更新 `THIRD_PARTY_NOTICES.md`。**新增跨宿主 crate 是「复用现有 crate」而非新造轮子，符合「优先复用」。**
- [x] V. 许可证与来源：不复制 AGPL/GPL/商业许可代码；上游 `goose-acp` 版本与许可保持在第三方声明。
- [x] VI. 界面与文案：矩阵与残余差异文案走 `t()`，中英文成对添加；交互状态（不可用、未探测、降级）有明确反馈。
- [x] VII. 简单优先与可回滚：不新增常驻服务与投机抽象；高风险项（进程层）默认标不可用而非实现半套；回滚路径见下。

## 风险

- **抽取重构的回归面大**：`governance/` 搬家牵动桌面端全部治理调用点与 30 余处测试的 crate 归属，可能出现「行为未变但依赖方向变错」的隐性回归。缓解：搬迁分步、每步保持 presubmit 绿、优先补决策一致性测试。
- **进程层降级被误读为「已保护」**：矩阵文案是唯一的用户可见防线，一旦渲染错误就会产生虚假安全感。缓解：档位取值由代码推导而非手写字符串；「不可用」不得出现在语义层格位。
- **上游 `goose-acp` 的行为漂移**：若上游改变权限请求时机（例如不再发 `session/request_permission`），服务宿主将退化为无裁决。缓解：把「该后端是否发审批请求」纳入探测项（FR-009），未发审批且不支持 hooks 的后端在矩阵标「未拦截」。
- **脱敏清单化后的规则漂移**：从三处手改收敛为一处，若清单格式有误可能同时影响三处。缓解：清单纳入版本校验（`check-doc-facts.mjs` 同源校验），解析失败 fail-closed。
- **性能**：转发路径新增脱敏可能增加延迟。缓解：NFR-004 给出 100 ms 上限；脱敏为纯内存正则，不引入磁盘 I/O。
- **并发**：多个客户端同时连接同一宿主时，审计写入与快照存储需并发安全。缓解：沿用现有 `Mutex`/`OnceLock` 模式，快照按宿主隔离目录。

## 测试

- 单元测试（`apps/governance`）：策略求值三态、fail-closed（含裁决超时按 `forbidden`）、脱敏行模式与 JSON 模式、快照 `--git-dir` 隔离、报告生成。
- 集成测试：桌面宿主与服务宿主对同一 fixture 集逐条比对判定结果（AC-001）；服务宿主转发路径的脱敏（AC-002）；只读/写客户端并存（属 `client-tiers` 规格）。
- e2e：`ui/e2e/fake-agent.mjs` 驱动同一高危命令经两端，比对结果；治理报告导出结构比对。
- 契约测试：每个后端类型 × 每层的可达深度断言，防止档位随上游漂移而无人发现。
- 脚本门禁：新增 `scripts/check-host-parity.mjs`（断言共享 crate 被两边引用、无服务端专有副本）；扩展 `scripts/check-redaction-parity.ps1` 覆盖服务宿主；扩展 `scripts/check-doc-facts.mjs` 断言残余差异文案三处一致且无「等价」表述。
- 人工验证（无法自动化的部分）：真实 Ubuntu 主机上的 `siduo-serve` 部署与 `ui/dist` 加载；Web Push 在目标浏览器的授权与送达；真实签名与证书链不属本规格。
- 对应 FR/AC：FR-001→AC-001、FR-002→AC-002、FR-003→AC-003、FR-004→AC-004/AC-012、FR-005→AC-005、FR-006→AC-006、FR-007→AC-007、FR-008→AC-008、FR-009→AC-009、FR-011→AC-010、FR-012/FR-013→AC-011、FR-014→AC-006、NFR-004→AC-013、NFR-006→AC-014。

## 回滚

- **决策级**：本规格状态置为 `暂缓`，`apps/governance/` 保留为共享 crate 但仅被桌面引用，或整体回迁 `apps/desktop/src-tauri/src/governance/`；行为回到「桌面单一宿主、服务宿主护栏不对等」。**必须同时恢复** `docs/server-mode.md` 与 `README.md` 的「不对等」表述，不得留下「对等」字样。
- **能力级**：语义层复用与端分层各自有内部开关（配置文件，不是用户界面开关）；关闭后服务宿主回落为「仅桌面等价」形态，矩阵对应格降为「部分」并说明原因，**不得显示为完整**。
- **脱敏级**：脱敏规则清单回滚到上一版本；清单解析失败即 fail-closed，不放行原文。
- **补丁级**：本规格不改变补丁集合，无需补丁回滚。
- **数据级**：治理审计流、快照与治理报告均为派生数据，可删除重建；策略规则文件保持兼容读取，回滚不丢用户规则；服务宿主数据目录与桌面数据目录互相隔离，回滚不产生跨目录残留。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增跨宿主 crate `apps/governance`（把治理从桌面 crate 抽出） | 服务宿主需要与桌面**同一份**治理实现，否则策略求值、凭据取用、审计与脱敏会变成两套逻辑——这正是宪法 III「哪一层说了算」失去答案的情形，也是本规格 FR-001 的核心 | 更简单方案：服务宿主复制一份治理代码。否决——复制即产生第二套策略求值与第二份脱敏规则，后续每次规则变更都要改两处，且两处漂移会让「保护等级对等」这句话失去可验证性（FR-003 的单一真源要求直接被破坏） |
| 新增 `governance-core` / `governance-win` 的 crate 拆分与能力注入 trait | 进程层（Job Object、受限令牌、目录 ACL）是 Win32 专属，服务宿主在 Linux 上无等价实现；不拆分则服务宿主无法编译 | 更简单方案：整个 `governance` 留在桌面 crate，服务宿主只复用「纯函数」部分（策略求值、脱敏正则）。否决——纯函数之外还有审计写入、报告生成、快照与桥接裁决，这些都要复用；只复制部分会让复用边界随实现细节漂移，且无法保证「一次实现」 |
| 新增 `scripts/check-host-parity.mjs` 门禁 | 「两宿主引用同一实现、无服务端专有副本」是本规格最容易被静默破坏的不变量（新增一个服务侧辅助函数就破了） | 更简单方案：不加门禁，靠 code review。否决——该不变量违反时**用户可见行为不变**（保护等级悄悄分叉），code review 抓不住这种「看起来无害」的改动 |
