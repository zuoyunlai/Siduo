# 后端契约分层与深度能力协商

- ID：`backend-contract`
- 状态：已实现
- 关联 ADR：`docs/adr/0009-backend-contract-layers.md`、`docs/adr/0011-tool-invocation-governance-gateway.md`（已采纳）、`docs/adr/0012-dual-host-parity-client-tiers.md`（提议；契约将新增「宿主维度」字段区分桌面与服务宿主的能力可达性；`contractVersion` 升版时三处同步：`payload_policy.rs` 断言、`capability-map.json`、`ui/src/backendContract.json`）
- 关联规格：`docs/specs/multi-backend/PRODUCT.md`、`docs/specs/differentiation-visibility/PRODUCT.md`、`docs/specs/host-parity/PRODUCT.md`（待批准）、`docs/specs/client-tiers/PRODUCT.md`（待批准）

## 意图

司舵是多后端总控台：外部 ACP 后端是一等公民，内置 goose 是集成度最高的随包 CLI。本规格让“哪些保障是所有后端共享的桥基线、哪些是内置 goose 的进程内深度能力、缺能力时如何降级”成为一份有版本、可协商、可测试的契约，而不是散落在 UI 文案与 76 个补丁里的隐式假设。

## 目标

- 用户在一个界面里同时使用内置与外部后端时，能准确看到每项能力处于「完整 / 桥层部分 / 不可用」哪一态，外部后端不会被宣传成与内置 goose 等价。
- 内置 goose 的深度能力以版本化能力清单在握手时声明；UI 与宿主按能力而非按后端名称/版本号门控。
- 内置 sidecar 与 App 同安装包、同版本、同签名，缺失或握手失败时明确报错，不静默退回 PATH 上的裸 goose。
- 补丁与能力一一可追溯；补丁预算只考核司舵私有进程内增量，通用能力按主题回上游。
- 任一深度能力缺失或未声明时只降级该能力的呈现与行为，不阻断会话、不丢数据；安全边界不提供放宽开关。

## 非目标

- 不以“零补丁”为目标；内置 goose 的深度集成是产品差异点，不放弃。
- 不给外部 CLI 打补丁、不要求外部后端实现司舵私有协议，也不在桥层假装等价于进程内保证。
- 不把工作区信任、命令策略、模型上下文脱敏等进程内能力下沉到桥层。
- 不引入新的后台服务、常驻进程或运行时下载 sidecar。
- 不在本规格内重新设计具体深度能力的行为（信任、命令策略、hooks、技能等仍以各自规格为准）；本规格只管分层、声明、三态呈现与补丁归属。

## 功能需求

- **FR-010**：对内置后端触发「重连」（重启）成功后必须递增该后端的公开 generation 并广播状态；界面收到 `ready` 且此前连接处于失败状态时必须自动重新初始化连接，不得停留在失败横幅等待手动刷新。内置后端冷启动完成（桥就绪）时也必须广播一次状态。
- **FR-001**：系统必须维护一份版本化的后端能力清单，每项至少包含 `capabilityId`、层级（product / bridge / deep）、三态保障状态、来源说明与降级说明；保护矩阵、能力徽章与设置页说明只从该清单与握手结果渲染，不得在 UI 硬编码“仅内置 goose”的静态列表。
- **FR-002**：随包内置 goose 必须在启动/握手时声明 `deepContract` 版本与其支持的能力 ID 列表；宿主记录该声明，UI 以“握手声明 + 实际能力探测”判定可用性；功能门控不得按 `agentInfo.name`、版本号或后端种类单独决定（延续 `multi-backend` FR-005）。
- **FR-003**：每个深度能力必须在界面上呈现为三态之一：完整（该层在该后端真实可达）、部分（该层只能覆盖可中介的一部分）、不可用（外部与终端托管后端不继承的项显示为「不继承（仅内置 goose 进程内提供）」）；外部、远程与终端托管后端最多为「部分」，不得显示「完整」；能力缺失时必须优雅降级且会话仍可使用，不得静默成功或阻断会话启动。2026-12-31 起三态计算依据改为「后端 × 三层深度」，见 FR-025。
- **FR-004**：内置 sidecar 必须随安装包分发且与 App 同版本、同签名、哈希锁定、可离线使用；sidecar 缺失、损坏或握手失败时，启动必须报错并给出可操作修复路径，不得静默回退到 PATH 中的 goose 或其他后端。
- **FR-005**：`deepContract` 版本必须独立于 goose 版本记录，并可在关于/诊断信息中查看；goose 升级但契约版本与能力 ID 不变时，UI 门控与文案不得变化；契约变更必须升版本并在能力清单中说明差异。
- **FR-006**：每个 `patches/goose/*.patch` 必须在台账中归属到一个能力 ID 或维护类别（测试/格式、上游候选、桥层候选），并记录上游状态（未提/已提/已接受/已合入）；不得存在无归属补丁。
- **FR-007**：补丁预算只统计“司舵私有进程内增量”；测试/格式维护与上游候选单独记账；预算只能通过迁移到桥层、上游化、删除被取代补丁达成，不得删除测试或降低安全边界。
- **FR-008**：新增深度能力或补丁前，必须在 TECH 或台账记录三问结论：桥层能否只凭 ACP JSON-RPC 消息观察并确定性执行（不依赖后端进程内状态）？上游是否会接受？是否必须进程内且挂在哪份能力 ID 下；若桥层已有等价能力，不得新增进程内补丁。
- **FR-009**：任一深度能力缺失、未声明或探测失败时，系统必须只降级该能力的呈现与行为：三态如实显示、会话仍可用、既有用户数据与资产不丢失；不得因单一能力缺失阻断会话，也不得提供放宽安全边界的用户开关（宪法 III：安全边界只能收紧不能放宽）。
- **FR-011**：能力清单每项必须声明 `required`（布尔）与 `sinceContract`（不超过当前契约版本的 semver）；握手 `_meta.siduo.deepContract` 可附带 `activated[]` 表示本次已激活的能力，缺失时按 `capabilities` 等价处理。协商结果必须区分 `declared`、`activated`、`unsupportedRequired` 与 `rejected`：未声明的请求能力被忽略且不得回退到其他能力；`required` 能力未声明或未激活时该能力不得被标为完整、必须在保护矩阵与诊断快照中给出原因（内置 goose 在保护矩阵中显示「必需能力未激活」；外部/终端后端不适用深度契约，见 FR-012）；非法 activated 载荷按缺失处理并降级。
- **FR-012**：外部与终端托管后端不实现 goose 深度契约，保护矩阵不得把 goose 的必需能力显示为「必需能力未激活」故障；必须另起一句说明 hooks、技能与代理是否加载由外部后端自身决定，司舵 Host 仅在工作区信任门禁下管理对应文件（Claude Code 为 `.claude` 目录），不继承内置 goose 的进程内语义；深度能力标签须标明「goose 进程内」以区别于外部后端原生能力。
- **FR-013**（2026-12-28 修订）：桥层显示脱敏必须覆盖 WebSocket 分片：服务端文本消息无论是否分片（`FIN=0` 起始帧 + 续帧）都必须先按连接重组为完整消息、对完整消息执行脱敏、再以完整文本帧下发；单连接的重组缓冲必须有上限，超限即断开该连接并记录原因；控制帧原样透传且不得打断重组；不得因消息被分片而绕过脱敏。 服务端数据帧（文本/二进制/续帧）的单帧载荷与分片消息共用 `MAX_MESSAGE_BYTES`（16 MiB）上限，超限即断开连接或返回错误，不得出现分片受 16 MiB 约束而单帧可到 64 MiB 的放大窗口（32 条连接 × 64 MiB）。
- **NFR-001**：安全边界只能收紧不能放宽：密钥、路径、命令权限与工具输出约束不因契约分层而降低（延续宪法 III）。
- **NFR-002**：契约层不新增后台进程、常驻服务或自动网络请求；仅配置内置后端时的启动路径与性能不退化。
- **NFR-003**：能力清单版本、最近握手结果与三态快照必须进入用户显式触发的诊断信息，且不包含密钥、prompt 正文与文件内容。
- **NFR-004**：新增用户可见文案走 `t()` 且中英文成对；三态展示与降级提示键盘可达、状态有反馈。

- **FR-014**（2026-12-28 修订）：补丁预算门禁必须对齐 ADR 0009 目标并不可自我达标：2026-12-24 初始基线冻结为只读常量（总补丁 77、+15,493/−1,133、触内层 32；私有进程内 39 个/+15,332/−1,064，审计核证未下降），现状不得回写该常量；门禁按阶段目标（v0.6 较基线下降 ≥30%，v0.8 ≥50%）计算私有进程内补丁数与新增行数两项下降比例，按 ADR 0008 §3 / ADR 0009 决策 4 / SC-003 的「补丁数或新增行数」口径：任一维度达到目标即通过，两项均不足时以非 0 退出（fail-closed，不因 default REPORT_ONLY 而放过）；不达标维度在输出 budgetShortfalls / budget note 中如实记录；基线更新只能显式评审修改并保留原因；`upstream-candidate` 维护类别豁免必须同时提供非空 upstreamIssue/证据链接且 upstreamStatus 为 submitted/accepted/merged，`test-format`/`bridge-candidate` 也需对应状态/证据，否则 capability 校验错误并 fail-closed（不允许只改分类洗出预算）。
- **FR-015**（2026-12-28 修订）：治理门禁必须考实：`scripts/presubmit.ps1` 与 CI 必须运行 `scripts/skill-trigger-eval.test.mjs`；`docs/evaluation/` 下的变更只有在包含非空实质证据内容（新增了非空白说明/结果）时才算模型可见面变更的 eval 证据，空文件或仅索引改名不算；复杂 specs 的 `## 复杂度跟踪` 不得仅以「无」/占位词通过（必须给出不新增抽象的说明或更简单的替代方案及不足）；ADR 0009、`patches/goose/README.md` 补丁表与 `docs/specs/README.md` 规格索引必须与机读真源（补丁目录/能力映射/`docs/specs/` 目录）一致，由脚本校验（漂移即失败）。

- **FR-016**（2026-12-28 修订）：能力探针表必须有界并随运行时生命周期清理：同一后端记录新 generation 的探针时删除该后端旧 generation 的探针条目（不得误删同 generation 其它能力探针）；提供 `resetCapabilityProbesFor(backendId)` 只清指定后端，并在后端连接关闭（`handleClosedConnection`）与 `resetBackend` 时调用；其它前端仍按 generation/incarnation fencing。

- **FR-017**（2026-12-29 修订）：i18n 门禁必须覆盖未走 `t()`/`translate()` 的中文：`scripts/check-i18n-visible.mjs` 扫描 `ui/src` 非测试 `.tsx` 的 JSX 文本节点与可见属性（`title`/`aria-label`/`placeholder`/`label`/`alt`/`description`/`confirmLabel`/`cancelLabel` 等），`.tsx` 可见中文零白名单；扫描非测试 `.ts` 中所有中文字符串/模板字面量——包括原有可见落点（`error`/`notice`/`suggestion`/`message`/`description`/`title`/`label`/`summary`/`detail`/`text` 赋值与 `new Error(...)`）与任意非 sink 位置（键表、常量等），排除 `t()`/`translate()` 直接参数与注释；历史遗留以版本化基线（`scripts/i18n-visible-baseline.json`，按指纹记录，只减不增）允许——当前 `.ts` sink 命中为 0，基线仅保留调用点 `t()`/`translate()` 消费的中文键表、仅中文场景本地化表与模型种子/提示词常量（124 指纹 / 133 次）；新增未包裹中文必须失败（exit 1）；`t()`/`translate()` 包裹的文案及其 EN 表由既有 `i18n.test.ts` 校验。

- **FR-018**（2026-12-28 修订）：e2e 必须覆盖 Host 资产与扩展入口及 session/resume：`ui/e2e/` 新增基于 mocked desktop IPC + fake-agent 的用例，覆盖 host-apps（列表/导入/导出/删除）、host-recipes（列表/保存/删除）、host-schedules（列表/保存/暂停/立即执行并确认）、host-agents（列表/新建/编辑/删除）、host-hooks（列表/添加/删除）与扩展页只读列表；`fake-agent.mjs` 支持仅声明 `sessionCapabilities.resume` 的模式并实现 `session/resume`，e2e 验证打开已有会话走 `session/resume`（无回放、保留本地视图）且 `session/load` 能力后端仍走 load。

- **FR-019**（2026-12-28 修订）：`AcpConnection` 接口的会话与控制方法必须返回具体类型而不是 `unknown`：使用 SDK 已有响应类型（如 `ListSessionsResponse`、`NewSessionResponse`、`LoadSessionResponse`、`ResumeSessionResponse`、`ForkSessionResponse`、`SetSessionConfigOptionResponse`、`SetSessionModeResponse`/`DeleteSessionResponse` 等 SDK 提供者；SDK 未提供的方法可在 `ui/src/acp/connection.ts` 内定义最小响应类型）并在 `connectAcp` 实现中让 `controlRequest` 泛型返回该类型；store 与组件调用点移除不必要的 `as`/`unknown` 强转；测试 doubles 同步返回类型（不得靠放宽接口回到 unknown）。
- **FR-020**（2026-12-28 修订）：深度契约握手必须由桥层为内置 goose 注入：桥转发内置 sidecar 的 `initialize` 响应时，按单一来源 `ui/src/backendContract.json`（`contractVersion` 与 `deepCapabilities[].id`）向 `result.agentCapabilities._meta.siduo.deepContract` 注入 `{version, capabilities}`，保留既有 `_meta`（如 `goose`）；外部后端（stdio/远程/直连）的响应不注入。内置 goose 不再用补丁声明该握手（删除 `0078-deep-contract-handshake.patch`）；`scripts/check-backend-contract.mjs` 校验桥注入以清单为单一来源。
- **FR-021**（2026-12-29 修订）：宿主脱敏必须统一走同一引擎：`redact`/`redact_if_secret` 同时应用内置令牌正则、用户在 `redaction.yaml`（由 `get_redaction_rules`/`save_redaction_rules` 管理，最多 50 条、每条 ≤500 字符）配置的自定义正则，以及运行时登记的已解析密钥值（`register_secret`：MCP 凭据的 env/header 值与 OAuth `token`/`refresh`/`client_secret`；少于 8 字符或全为掩码/空白的值不登记）；日志、通知、本地控制事件、桥层出站帧、验收单/审查包与团队资产展示等所有调用脱敏的路径都必须继承这两类扩展；`redact_if_secret` 的快速路径在存在自定义规则或文本含已登记密钥时不得跳过脱敏；`redaction.yaml` 缺失/损坏/超过 256 KiB 时回退为仅内置规则且不阻断宿主；`save_redaction_rules` 后缓存立即失效，自定义规则修改无需重启即生效（同时按文件大小与修改时间刷新缓存）。
- **FR-022**（2026-12-29 修订）：用户可见文案不得只在直接 sink 处走 `t()`/`translate()`：凡在界面上直接渲染的提示与通知（如回合结束提示、并行线程创建提示、共享工作区警告）、错误兜底、会话/分支默认标题、附件默认名、供应商显示名、后端详情行的能力描述与协作模板名，也必须经 `t()`/`translate()` 并补齐 EN 对照；以中文常量作为 i18n key 供调用点翻译的键表（`t(key)` 后再显示）、仅中文场景的本地化函数（按 `language === "zh"` 选择）与模型种子/提示词常量不在此列，但不得把键表或 zh-only 常量直接渲染到英文界面。
- **FR-023**（2026-12-29 修订）：桥层对外部/远程后端的 `session/request_permission` 命中高危命令模式时不得只做提示：除写入 `params._meta.siduo.bridgePolicy` 警告外，必须移除请求中的持久允许选项（`kind` 或 `optionId` 为 `allow_always`），使高危命令只能由用户逐次批准（`allow_once`）或被拒绝；普通命令的选项保持不变；不得自动替用户拒绝合法请求或伪造选择。完全自动拒绝（fail-closed deny）因外部后端没有等价策略确认通路、误报会剥夺用户批准权而保留为文档边界；对桥层告警请求的持久批准关闭是本条的可执行约束。2026-12-31 起该条由 `tool-governance-gateway` FR-007/FR-008 取代：桥层升级为一等裁决者（forbidden 拒绝、prompt 转发、allow 仅内置自动放行、无 `reject_*` 时回 JSON-RPC error + `blocked` 通知）。
- **FR-024**（2026-12-31 修订）：能力清单必须保持显式字面量，并新增 4 个桥层治理能力 ID——`tool-call-governance`（宿主统一裁决工具调用，含审批与 fail-closed）、`unified-governance-audit`（跨后端决策级审计与回放）、`credential-gateway`（后端凭据只驻留网关，子进程仅得短时票据）、`governance-report`（一页保护报告与保护自检导出）——连同 4 个桥基线 + 7 个深度能力共 **15 个能力 ID**。`contractVersion` 升 `1.1.0`，且版本号必须收敛为单一常量 `CONTRACT_VERSION`（真源为 `ui/src/backendContract.json` 的 `contractVersion`）：UI 与 Rust 两侧都引用该常量，`apps/desktop/src-tauri/src/acp_bridge/payload_policy.rs:354-358` 的断言不得再手写版本号或能力个数；`patches/goose/capability-map.json` 按既有规则与清单做版本相等比对（`scripts/check-backend-contract.mjs`）。保护矩阵必须能从该清单推导每个后端的治理覆盖档位（完整 / 部分 / 未拦截 / 未探测）：先由清单中治理桥层能力是否声明得出该后端的静态可达上限，再与该后端最近一次能力探测结果取较保守者；缺探测记录的一律为「未探测」，不得由后端类型推导。
- **FR-025**（2026-12-31 修订）：三态（完整 / 部分 / 不可用）的计算依据必须改为「后端 × 三层深度」：语义层、进程层、事后层各自独立给出可达深度，矩阵与保护提示由 `tool-governance-gateway` 的矩阵驱动；「完整」只能用于该层在该后端真实可达，「仅事后兜底」必须单独呈现而不得折算为「部分」或「完整」。外部、远程与终端托管后端在同一层上仍不得显示为「完整」（远程无进程层与事后层，终端托管无语义层）。
- **FR-026**（2027-01-01 修订）：补丁归属与预算必须随治理网关接管更新：`0035` 随 `0006` 删除而失效（删除），`0006`/`0076` 迁移到网关（求值删除、补丁退化为上报缝隙），`0052` 只删重复判定（进程内过滤保留），`0048` 拆回按主体瘦身并在同批重算预算；G4 验收只允许声明「补丁数维度达标」，不得写成两条腿都达标。行数维度只考核私有进程内**生产代码**新增行：生产/测试行由补丁文本自动拆分（`tests/` 等测试产物路径与 `#[cfg(test)] mod tests` 段边界，含 `@@ … @@ mod tests` hunk header），测试行照常输出但不参与判定，禁止靠删测试断言降低读数；阈值必须用同一方法从 v0.6 基线的生产行重算（基线私有新增行 15,332 = 生产 9,720 + 测试 5,610，故 v0.6 阈值 `floor(9,720×0.7)=6,804`、v0.8 为 `floor(9,720×0.5)=4,860`），不得沿用总新增行口径的 10,732，也不得为了让门禁变绿而调阈值或回写基线。当前实测：私有补丁 25 个（≤27 达标）、生产行 8,840（对阈值 6,804 仍差 2,036 行），缺口必须在门禁输出与验收文案里如实记录。

## 验收标准

- **AC-014**（FR-010）：内置后端就绪后广播 `backend://changed`；界面在「连接失败 → ready」转换时自动重建连接并清除失败横幅；对内置后端的成功重启使 generation 递增一次，失败的重启不递增。
- **AC-015**（FR-011）：清单每项都含合法 `sinceContract` 与布尔 `required`；`negotiateDeepContract` 对完整握手返回全部激活、对缺项握手把未激活的 required 能力列入 `unsupportedRequired`、忽略未声明请求且不回退、对非法 activated 降级；`contractSnapshot` 含协商结果，保护矩阵对内置 goose 缺失的 required 能力显示原因。
- **AC-016**（FR-012）：`kind="stdio"` 且无深度契约时，保护矩阵显示「不继承（仅内置 goose 进程内提供）」、列出带「（goose 进程内）」后缀的 hooks 与技能代理项、显示外部后端与 Host 管理范围的说明，且不出现「必需能力未激活」；内置 goose 缺 required 能力时仍显示「必需能力未激活」。
- **AC-017**（FR-013）：服务端把含敏感值的 JSON-RPC 文本拆成 `FIN=0` 起始帧 + `0x0` 续帧（含 ping 控制帧穿插）时，经桥转发后 WebView 收到的完整消息中敏感值被 `[redacted]` 且 JSON 仍可解析；单连接重组超过上限被断开；单帧文本消息脱敏行为不变。 单帧数据载荷超过 16 MiB 在重组器与直通中继两条路径都被拒绝（`websocket frame too large`），小控制帧不受影响。
- **AC-001**（FR-001）：修改测试用能力清单的层级或状态后，保护矩阵与设置页对应文案随之变化而无需改 UI 代码；清单包含全部既有深度能力且无重复 `capabilityId`。
- **AC-002**（FR-002）：接入名称为 `goose` 但握手未声明 `deepContract` 的测试后端时，深度能力不显示为完整；声明对应能力 ID 且探测通过后入口可用；门禁按名称硬编码的断言为 0。
- **AC-003**（FR-003）：内置、外部、远程、终端托管四类后端分别渲染三态：外部/远程/终端不出现「完整」；对内置后端撤掉一个深度能力后该项显示「部分」或「不可用」，会话仍可启动并完成一轮对话。
- **AC-004**（FR-004）：重命名/移除 sidecar 后启动返回可见错误与修复指引，进程列表中没有 PATH goose 被拉起；安装包内 sidecar 版本与 App 版本一致且签名/哈希校验通过。
- **AC-005**（FR-005）：仅把 goose 版本从 v1.63.0 提升到测试值而 `deepContract` 版本不变时，UI 门控结果不变；同时升契约版本时，诊断信息分别显示两个版本且差异说明可查。
- **AC-006**（FR-006）：对 `patches/goose/*.patch` 跑台账校验，每个补丁都有能力 ID 或维护类别与上游状态，未归属数为 0。
- **AC-007**（FR-007）：补丁重量报告的预算口径只含私有进程内增量；C 类测试/格式补丁不出现在预算分母中但出现在单独清单中。
- **AC-008**（FR-008）：新增补丁的评审记录包含三问答案与对应能力 ID；对一项已在桥层有等价实现的候选补丁，检查脚本给出拒绝。
- **AC-009**（FR-009）：内置后端只声明部分深度能力时，仅缺项显示桥层部分或不可用，已声明项保持完整，会话继续可用，线程、资产与配置不丢失；界面不存在放宽安全边界的关闭开关。
- **AC-010**（NFR-001）：既有信任、命令策略、密钥与脱敏测试保持通过；引入契约层前后安全边界用例失败数为 0。
- **AC-011**（NFR-002）：默认内置后端路径无新增进程或网络请求；单后端 UI/Rust/e2e 回归通过，提示延迟相对基线增幅 ≤ 20%。
- **AC-012**（NFR-003）：用户显式导出诊断信息时包含能力清单版本、握手结果与三态快照；扫描产物不含密钥、prompt 正文与文件内容。
- **AC-013**（NFR-004）：新增文案中英文成对、`i18n.test` 通过；三态徽章与降级提示可 Tab 到达且有可读状态文本。

- **AC-018**（FR-014）：对冻结基线运行 `check-patch-weight.ps1` 的预算门禁：按阶段目标计算私有补丁数与私有新增行数下降比例，任一维度达到目标即通过（另一维度不足时以 `budgetShortfalls` / `budget note` 记录），两项均不足时退出码非 0；当前仓库经批次 15 按子系统合并后私有补丁 27 个（≤27，较冻结基线降 30.77%，满足『或』口径），私有新增行 15,014 仍超出阈值（降 2.07%）并如实记录；仅把 capabilityId 改 upstream-candidate 且无证据会在 capability 校验失败；基线常量无写接口/回写路径（脚本不修改常量文件）。
- **AC-019**（FR-015）：`presubmit.ps1` 与 CI 含 `skill-trigger-eval.test.mjs` 步骤；check-model-surface 对仅空文件或纯索引改动的 `docs/evaluation/` 不视为证据并有测试；check-specs 对 Complexity Tracking 仅写「无」给出 finding 并有测试；`check-doc-facts` 校验 ADR 0009 数字、补丁 README 表覆盖全部补丁与 specs README 覆盖全部规格目录，故意改错数字时失败。

- **AC-020**（FR-016）：先给 backend a 的 gen 1 记录探针再在 gen 2 记录探针后，a 的 gen 1 条目被清除而 gen 2 其他能力探针保留；backend b 的条目不受影响；`resetCapabilityProbesFor("a")` 只清 a；模拟连接关闭/后端重置后该后端探针不再影响新运行，且现有 fencing 测试保持通过。

- **AC-021**（FR-017）：扫描器对夹具中的 JSX 文本/可见属性、TS sink 与非 sink 字面量未走 `t()` 中文报错、`t("中文")`/`translate(...)` 不报错、白名单内旧条目放行、新增条目失败、基线只减不增；`node scripts/check-i18n-visible.mjs` 在当前仓库通过（`.tsx` 0 命中；`.ts` 0 sink、非 sink 133 次均在 124 条基线内），`node --test scripts/check-i18n-visible.test.mjs` 17 passed；改动 `.tsx` 或 `.ts` 新增未包裹中文即失败。

- **AC-022**（FR-018）：新增 e2e 用例在 Chrome + fake-agent 下通过（或按环境限制记录未运行原因）；host 资产各入口通过 mocked IPC 完成对应 CRUD 往返并断言命令参数；扩展页只读展示授权 MCP；resume-only fake agent 下打开已有会话调用 `session/resume` 且不调用 `session/load`，`loadSession` 为 true 的默认 fake agent 仍走 `session/load`。

- **AC-023**（FR-019）：`AcpConnection` 中 `listSessions`/`listAllSessions`/`searchSessions`（及可行的 setMode/deleteSession/archive/rename/steer 等）声明为具体 SDK/最小响应类型，`connection.ts` 对应实现无 `Promise<unknown>`，调用点无新增 `as never`；`npm --prefix ui run build`（tsc -b）通过、全量 UI 单测通过；剩余仍为 `unknown` 的方法（如有）在台账列出原因。
- **AC-024**（FR-020）：桥层对内置 sidecar 的 `initialize` 响应注入 `agentCapabilities._meta.siduo.deepContract`，其 version 与 capabilities 与 `ui/src/backendContract.json` 完全一致且保留既有 `_meta.goose`；对非 initialize 响应与外部后端响应不改写；不存在 0078 补丁；UI `readDeepContract` 仍能读取该握手；`node scripts/check-backend-contract.mjs` 通过且断言桥注入来源为清单。
- **AC-025**（FR-021）：登记一个不匹配任何内置令牌模式的密钥值后，`redact`、`redact_if_secret`、`logging::format_line` 均把它掩码为等长 `*`，过短值不登记也不误伤普通文本；临时 `redaction.yaml` 写入自定义规则后 `redact` 与日志行立即掩码匹配文本且内置规则继续生效；`save_redaction_rules` 写入新规则后无需重启即生效；损坏的 YAML 回退为仅内置规则且 `redact` 仍正常；`redaction_settings` 现有测试保持通过。
- **AC-026**（FR-022）：`stopNotice`/`turnNotice` 生成的提示经 `translate()`；`fanout` 的共享工作区警告经 `translate()`；后端详情降级能力描述通过 `valueKey` 经 `t()`；`ModelSettings`/`FirstRunSetup` 的供应商显示名与 `CollaborationDialog`/`CollaborationSettings` 的模板名经 `t()`；`attachments`/`acp/transcript` 的附件默认名经 `translate()`；上述新增 key 在 `ui/src/i18n.ts` 的 EN 表成对存在，`i18n.test.ts` 通过。
- **AC-027**（FR-023）：含 `allow_once`/`allow_always`/`reject_once` 选项的高危命令请求经 `annotate_permission_request` 后：`bridgePolicy` 元数据写入、`allow_once` 与 `reject_once` 保留、`allow_always` 被移除；普通命令请求的选项不变；同一请求经 `annotate_permission_request` 处理两次与处理一次的选项集合相同（幂等）；既有 `_meta` 中未被本函数写入的键保持原值不变。
- **AC-028**（FR-024）：`ui/src/backendContract.json` 含 15 个能力 ID 字面量（其中 `tool-call-governance`、`unified-governance-audit`、`credential-gateway`、`governance-report` 为新增桥层治理能力）且 `contractVersion == "1.1.0"`；UI 与 Rust 两侧解析到同一 `CONTRACT_VERSION`，`payload_policy.rs` 断言引用常量且源码中搜不到 `"1.0.0"`/`"1.1.0"` 或能力个数的字面量；`patches/goose/capability-map.json` 的 `contractVersion` 与清单相等；只改清单、只改 Rust 或只改 capability-map 任一处时 `check-backend-contract.mjs` 失败；给定该后端探测记录时，矩阵档位等于「清单静态上限与该探测结果中较保守者」，无记录时为「未探测」。
- **AC-029**（FR-025）：四类后端 × 三层的矩阵逐格渲染；外部 stdio 的语义层为「部分」、进程层为「完整」、事后层为「完整」；远端进程层与事后层为「不可用」；终端托管语义层为「不可用」、事后层为「完整」；任一层出现「完整」但该层实测不可达时计为缺陷。
- **AC-030**（FR-026）：`check-patch-weight.ps1 -EnforceBudget` 输出的私有补丁数为 25（≤27，补丁数维度达标）且 `budgetShortfalls` 仍记录生产行缺口（8,840 > 阈值 6,804）；`privateInProcessTestAdded` 单独输出但不参与判定（把测试行改成 0 不改变 `budgetPassed`）；`capability-map.json` 无悬空条目；验收文案同时出现「补丁数维度达标」与「生产行维度缺口」两项。

## 成功标准

- **SC-001**：补丁台账归属覆盖率 100%（当前全部补丁 42/42 含能力 ID 或维护类别与上游状态（2026-12-28 批次 13 将 0078 深度契约握手下沉桥层并删除该补丁；2026-12-29 批次 15 按子系统合并补丁、最终树不变，当前 42/42）；2026-12-25 外移与合并前为 76/76（2026-12-26 新增 0080 修复重连审批路由））。
- **SC-002**：按 `agentInfo.name` 硬编码功能门禁的出现数 = 0（静态检查）。
- **SC-003**：私有进程内补丁数或**生产代码**新增行数较 2026-12-24 基线在 v0.6 前下降 ≥30%，v0.8 前下降 ≥50%；测试行数照常报告但不计入该指标（拆分与阈值重算口径见 FR-026）。
- **SC-004**：外部/远程/终端后端标为「完整」的保护项数 = 0；保护矩阵与能力清单一致率 100%。
- **SC-005**：静默回退到 PATH goose 的次数 = 0（启动路径测试覆盖缺失、损坏、握手失败三种情形）。

## 不变量

- 产品层只维护一份资产；桥层承担 ACP JSON-RPC 可观察且可确定性执行的部分（2026-12-31 起包含策略裁决、凭据投放与治理审计）；「司舵私有」不等于「必须在进程内」——只有模型上下文前置脱敏、子进程 env 清理、hooks/技能/代理语义这类技术上不可替代项留在随包 goose 进程内。
- 任何外部、远程或终端托管后端都不得被标注为拥有进程内深度保障。
- 内置 sidecar 与 App 同版本随包；sidecar 不可用时显式失败，不静默替换为其他二进制。
- 补丁预算不通过删除测试或降低安全边界达成；每个补丁有归属、上游状态与回滚方式。
- 契约版本独立于 goose 版本；能力清单版本化，旧清单可回滚。
- 关闭任一深度能力只降级该能力的呈现与行为，不丢数据、不阻断会话。

## 假设

- 外部 CLI 不接受司舵深度契约，最多获得桥基线；goose 上游可能接受通用修复与拦截口，也可能长期不接受，方案在两种情形下都成立（不接受时缝隙补丁长期维护）。
- 现有 `ui/src/backendCapabilities.ts` 的能力 ID 与探测、`multi-backend` FR-005 的握手判定、`patches/goose/LEDGER.md` 与 `patches/goose/capability-map.json` 的 76 个补丁归属是本契约层的落地基线。
- 能力清单与三态呈现可在不新增后台服务的前提下由现有桥与 UI 状态实现。

## 修订记录（2026-12-31）

- 能力清单新增 4 个桥层治理能力 ID（契约共 15 个）、`contractVersion` 升 `1.1.0`，并把版本号收敛为单一常量 `CONTRACT_VERSION`、三处引用列为 G1 显式任务（FR-024）；三态口径从「桥基线 / 进程内」改为「后端 × 三层深度」，矩阵档位由清单 + 该后端探测结果推导（FR-003、FR-025）；补丁归属与预算按删除 `0035`、迁移 `0006`/`0076`、瘦身 `0052`、拆 `0048` 更新，且只声明补丁数维度达标（FR-026）。FR-023 的桥层「仅提示 + 移除 `allow_always`」由 `tool-governance-gateway` FR-007/FR-008 取代。
- 2026-12-31（评审定稿）：保留显式能力清单并新增 4 个桥层治理能力 ID（`tool-call-governance`、`unified-governance-audit`、`credential-gateway`、`governance-report`，共 15 个）；版本号收敛为单一常量 `CONTRACT_VERSION`（真源 `backendContract.json`，Rust 侧 `include_str!` 解析），UI 与 Rust 引用同一常量、`capability-map.json` 按既有规则做版本相等比对（FR-024、AC-028 重写）。
