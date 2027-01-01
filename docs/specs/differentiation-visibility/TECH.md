# 差异化可见与首次体验 — Tech

- 关联 `PRODUCT.md`：`docs/specs/differentiation-visibility/PRODUCT.md`

## 现状代码

- 功能开关默认值：`apps/desktop/src-tauri/src/features.rs:42` 的 `DEFAULTS` 与 `ui/src/features.ts` 的 `FEATURE_DEFINITIONS`；Rust 侧 `features.json` 是界面开关的服务端镜像，缺失或损坏时回退已文档化的默认值（风险与新开关关闭）。
- 功能设置页：`ui/src/components/settings/FeatureSettings.tsx`（单项开关列表，无分组与影响说明）。
- 发现向导：`ui/src/components/onboarding/BackendDiscoveryWizard.tsx`（已有版本化「已展示」状态；只检测候选、不启动进程）。
- 保护矩阵：`ui/src/components/BackendProtectionNotice.tsx`（按「语义 / 进程 / 事后」三层重写，档位来自 `ui/src/protectionMatrix.ts`）、`ui/src/components/ProtectionMatrix.tsx`（引导、设置页与线程页共用的四类后端 × 三层表格）。
- 保护自检：`apps/desktop/src-tauri/src/governance/selfcheck.rs`（`governance_selfcheck`，三条演示 + `report::build`）、`ui/src/protectionSelfCheck.ts`（导出与冲突提示）、`CapabilityGuide.tsx` 的自检卡片。
- Provider 保存：`ui/src/components/settings/ModelSettings.tsx:416` 保存后提示「已保存，重启应用后生效」；Rust 侧为 `provider_models.rs`、`engine_settings.rs` 与凭据管理器写入。
- 启动与重连：`apps/desktop/src-tauri/src/bootstrap.rs` 的 sidecar 重启路径；`goose.rs` 启动时注入 provider 环境变量。
- 设置与引导存储：`ui/src/settings/schema.ts` 的版本化设置模式；`ui/src/onboarding.ts` 已扩展 `guideShownVersion`、`setupShownVersion` 版本化记录。
- 已实现（2026-12-24）：`ui/src/components/onboarding/CapabilityGuide.tsx`、`FirstRunSetup.tsx`、`ui/src/examples.ts`、`apps/desktop/src-tauri/src/example_workspace.rs`（`prepare_example_workspace`，只创建缺失文件）、`ui/src/providerReload.ts` 与 `state/store.ts::reloadAfterProviderChange`（含 `softReconnectAfterRestart` 与忙碌延后）；`BackendProtectionNotice.tsx` 导出三类保障分类；`features.ts` / `features.rs` 版本 2 迁移。
- 已实现（2026-12-24，R2）：`ui/src/metrics.ts`（`siduo.metrics` 版本 1 本地指标，store 在回合完成/失败、新会话、审批回答与并行扇出处记录）、`ui/src/components/settings/MetricsPanel.tsx`（设置 → 本地指标）、`ui/src/diagnosticsExport.ts` + `DiagnosticsSettings` 的「导出诊断包」（复用 `save_file_as`，已扩展可选 `extension` 参数并保存 `.json`）；`.github/ISSUE_TEMPLATE/` 与关于页「反馈问题」链接；`docs/evaluation/strategy-metrics.md` 指标定义与访谈提纲。

## 收敛核实（2027-01-01）

按代码事实逐条核对 `PRODUCT.md` 的 AC，结论：**部分实现**，状态维持「草稿」。2027-01-01 第二轮：AC-004 / AC-014 / AC-015 已实现并跑过界面与 Rust 测试，其余 AC 结论沿用上一轮；未验证项仍不计为通过。

| AC | 结论 | 代码 / 测试证据 |
| --- | --- | --- |
| AC-001 | 已实现 | 首次启动打开引导并写入已展示记录：`ui/src/App.tsx:422-433`、`markCapabilityGuideShown`（`ui/src/onboarding.ts`）；引导自身只读写功能开关，不启动进程、不写 `backends.json`（`ui/src/components/onboarding/CapabilityGuide.tsx:82-95`）；组件测试 `CapabilityGuide.test.tsx` |
| AC-002 | 已实现 | 三个开关默认开启：`ui/src/features.ts:79-104`；版本 2 迁移把旧版本的隐式默认重设为开启、之后的显式关闭保留：`features.ts:145-157`；`ui/src/features.test.ts` |
| AC-003 | 已实现 | 三组分组与说明：`ui/src/components/settings/FeatureSettings.tsx:23-31`、`:139-158`；`SiduoMcp`/`TerminalBackend`/`RemoteWorkspace` 默认 `false`（`features.ts:40`、`:75`、`:89`） |
| AC-004 | 已实现 | 逐格推导在 `ui/src/protectionMatrix.ts`（`deriveProtectionMatrix` / `protectionCell`，档位排序 full > partial > postHocOnly > unintercepted > unavailable，两者皆无则 `unknown`）；渲染入口唯一：`ui/src/components/ProtectionMatrix.tsx`（`useProtectionMatrix`，引导、设置页与线程页共用）；`BackendProtectionNotice.tsx` 按三层重写，不再有 `BRIDGE_TEMPLATE` / `FULL_TEMPLATE` / `PARTIAL_TEMPLATE` 分类；测试 `ui/src/protectionMatrix.test.ts`（四类后端 × 三层无缺项、清单缺 `tool-call-governance` 时 ACP 行降为未拦截、探测降档、`unprobed` 不参与、远端 process/postHoc 无事实为 `unknown`）与 `BackendProtectionNotice.test.tsx` |
| AC-005 | 已实现 | 保存 provider 后自动重连、忙碌延后、失败保留配置：`ui/src/components/settings/ModelSettings.tsx:540-553`、`ui/src/providerReload.ts`、`ui/src/state/store.ts:3122` 起，测试 `ui/src/state/providerReload.test.ts:110-210` |
| AC-006 | 已实现 | 分步首次配置引导与 `reloadAfterProviderChange`：`ui/src/components/onboarding/FirstRunSetup.tsx:198`、`:272`，测试 `FirstRunSetup.test.tsx` |
| AC-007 | 未验证 | 示例工作区生成与「打开示例工作区」入口存在（`apps/desktop/src-tauri/src/example_workspace.rs`、`ui/src/examples.ts:11`、`FirstRunSetup.tsx:574-591`、`CapabilityGuide.tsx:213-221`），但「3 分钟内完成一次审批与一次 diff 渲染」属真机流程，无自动化或人工记录可引用 |
| AC-008 | 已实现 | 本地面板与清除：`ui/src/components/settings/MetricsPanel.tsx`、`ui/src/metrics.ts:19`、测试 `metrics.test.ts`；诊断包导出经 `redactText` 与上限丢弃：`ui/src/diagnosticsExport.ts` |
| AC-009 | 已实现 | 文案全部 `t()`；焦点陷阱与 Esc 关闭：`CapabilityGuide.tsx:56-75`；无硬编码颜色（使用主题变量类） |
| AC-010 | 未验证 | 实现没有放宽信任/审批/MCP 授权的路径（引导只改本地开关），但「既有安全边界测试全绿」需实跑测试，本轮未执行 |
| AC-011 | 未验证 | 无启动耗时埋点或记录可引用，无法断言「≤ 200ms」 |
| AC-012 | 未验证 | 指标只落 `localStorage`、诊断包经 `redactText` 且无自动上报（结构事实），但「扫描断言无密钥/prompt/文件内容」无对应测试 |
| AC-013 | 已实现 | `createVersionedStorage`（`siduo.metrics` version 1 + 上限 + 损坏回退）：`ui/src/metrics.ts`，测试 `metrics.test.ts`（含损坏负载）；已展示记录版本化：`ui/src/onboarding.ts` |
| AC-014 | 已实现 | 「无用户级治理网关开关」成立（`ui/src/features.ts` 无网关开关，`FeatureSettings` 分组未变）；`CapabilityGuide.tsx` 新增「保护在哪」三层说明并指向矩阵，测试 `CapabilityGuide.test.tsx`（`保护在哪` + 三层 + 「任何一格都不代表该后端已被隔离」）；设置页同一矩阵见 `ui/src/components/settings/DiagnosticsSettings.tsx` |
| AC-015 | 已实现 | `CapabilityGuide.tsx` 的「保护自检」卡片点击后调用 `governance_selfcheck`（`apps/desktop/src-tauri/src/governance/selfcheck.rs`，三条演示 + `report::build`），报告渲染与导出复用 `ui/src/governanceReport.ts` + `ui/src/protectionSelfCheck.ts`；测试 `CapabilityGuide.test.tsx`（未点击不调用、点击后三条演示与报告、导出两次 `save_file_as` 为同名 `.md`/`.json`）、`ui/src/protectionSelfCheck.test.ts`、Rust `governance::selfcheck::tests` |

缺实现（保持草稿的原因）：

- AC-007 / AC-010 / AC-011 / AC-012 属真机流程或需实跑测试，本轮仍标「未验证」，不计为通过。
- 治理网关侧的「每后端能力探测」（`tool-governance-gateway` 的「能力探测与逐项标注」需求与 AC-015）仍未实现：`kind=probe` 目前只有进程层冒烟与本次自检的演示事件（`transport=demo`），因此矩阵的语义/进程/事后格在真实后端上只由清单静态上限与审计观测得出，探测字段为空即显示「未探测」。本规格按该口径推导，没有代替网关补探测。

## 方案要点

- **开关默认值与迁移（FR-002）**：仅当用户没有显式值时采用新默认值；`ui/src/features.ts` 的读取逻辑区分「未设置」与「显式 false」，`features.rs` 同步默认值并让 `is_enabled` 读取显式值。同步修订 `multi-backend` 的开关默认值需求与验收、`external-backend` 的开关断言及界面与 Rust 测试；关闭路径回归旧行为。
- **功能开关分组（FR-003）**：在 `ui/src/features.ts` 的开关定义增加分组元数据（推荐 / 高级 / 实验）与说明键，在 `FeatureSettings.tsx` 渲染；文案进入 `ui/src/i18n.ts`；不新增存储格式。
- **能力发现引导（FR-001）**：复用 `ui/src/settings/schema.ts` 的版本化存储新增一个「已展示版本」键；组件放在 `ui/src/components/onboarding/`；不调用启动或配置类命令；只在窗口可交互后渲染（NFR-002）；引导页内嵌保护矩阵摘要与前往配置动作。
- **保护矩阵分类（FR-004，2026-12-31 修订，2027-01-01 实现）**：模板已按「语义 / 进程 / 事后」三层重写，`PROTECTION_MATRIX_KINDS` 已删除。`ui/src/protectionMatrix.ts` 的每格 = min(清单静态上限, 该后端最近一次 `kind=probe` 结果)，两者皆无时用审计观测兜底（只把空格抬到「部分」），再没有事实就 `unknown`。静态上限的输入只有两类事实：清单是否声明 `tool-call-governance`（未声明则 ACP 行的语义层就是「未拦截」），以及该传输是否有本地子进程 / 本地副本（决定进程层与事后层是否存在可达上限）；内置行只有在 `command-policy` 深层能力被握手激活时才到「完整」，并标注「仅内置」。探测输入来自 `governance_report` 矩阵行的新增 `probe` 字段（读 `kind=probe` 事件），因此报告与界面逐格同源。
- **保护自检（FR-011，2027-01-01 实现）**：`governance_selfcheck` 在应用数据根的 `governance-selfcheck/` 一次性目录里跑三条演示（恶意 `.git/config` 的 `core.fsmonitor`、指向目录外的 junction、不发审批的 fake agent），每条写一条 `kind=probe` 事件（`transport=demo`，因此不会改写四条真实矩阵行），随后用同一个 `report::build` 产出报告；目录在前后都清空。导出走既有 `save_file_as`，文件名 `siduo-protection-report-<UTC>.md|.json`，导出前过 `redactText`。演示无法运行时结果为 `unavailable`，不当作通过。
- **治理网关不引入开关（FR-010）**：首次体验中的「保护在哪」说明放在 `CapabilityGuide` 内，指向矩阵而非给结论；`features.ts` / `features.rs` 的默认值与分组不变（治理网关不提供用户级关闭开关，见 `tool-governance-gateway` 的非目标与不变量）。
- **保护自检入口（FR-011）**：在 `ui/src/components/CapabilityGuide.tsx` 增加「保护自检」卡片，按钮调用 Tauri 命令 `governance_selfcheck`（实现见 `tool-governance-gateway/TECH.md`），结果就地渲染三条演示结论 + 矩阵快照 + 报告摘要；「导出」按钮调用 `governance_report` 并把导出路径写到同一卡片。导出格式固定为同名的 `.md` 与 `.json`（`siduo-protection-report-<UTC 时间戳>`），与设置 → 诊断页导出同一实现，不复制第二套报告逻辑。卡片文案固定含「本次演示」，且组件挂载时不自动请求自检。
- **Provider 热生效（FR-005）**：保存成功后，若无活动生成回合，自动调用现有侧车重启或重连路径并显示重连状态；若存在活动回合，先提示并等待用户确认或回合结束；重连失败时恢复保存前的配置备份并显示错误。不新增常驻服务；依赖现有会话恢复（`session/load`）保留界面状态，草稿与待审批沿用现有持久化。
- **首次配置引导（FR-006）**：只在本机检查是否存在可用模型来源（内置配置或凭据存在性）；无则展示分步对话框，复用现有 provider 保存命令；每步可跳过；不自动创建会话。
- **示例（FR-007）**：随应用打包只读示例目录（Tauri resources），首次「打开示例」时复制到应用数据目录的版本化路径并按现有工作区打开流程加载；包含一个小文件、可触发工具调用的任务提示与预期 diff 说明；不网络加载。
- **本地指标（FR-008）**：新增轻量本地指标模块，复用版本化存储（版本、大小上限、原子写）；事件来源复用现有会话、审批与用量状态；成本按 provider 已有价格与用量估算，缺少价格时只显示 token 数并标注未估算；设置页只读面板与清除动作；诊断包导出复用现有脱敏（工具输出与密钥规则），打包版本、开关状态、后端配置摘要（不含秘密）与有上限的日志尾部。
- **引导顺序**：`App.tsx` 串行化三个一次性界面——能力发现引导（`CapabilityGuide`）→ 无可用模型来源时的首次配置引导（`FirstRunSetup`）→ 后端发现向导；后两者在前一个关闭后才评估，避免模态叠层。首次配置引导保存密钥后复用 `reloadAfterProviderChange` 热重连；工作区步骤调用 `pick_workspace_folder` 后经 `setWorkspace` 打开（触发既有信任提示）。
- **热重连实现**：`store.ts` 的 `reloadAfterProviderChange` 仅在活动后端为 `bundled` 时调用现有 `restart_backend`；`applyBackendStatus` 在受控重连期间跳过 `resetBackend` 硬重置，由 `softReconnectAfterRestart` 重新建立连接、刷新会话列表并调用 `openSession(currentId)` 重放当前会话；忙碌（流式生成、待审批或结构化提问）时用 500ms UI 定时器延后到空闲再执行，不新增后台服务。重连失败置 `status=error` 并返回错误原因；已保存的配置不回退。
- **示例工作区**：`prepare_example_workspace` 在 `%LOCALAPPDATA%\\Siduo\\examples\\hello-3min` 写入 README、`package.json`、`src/greeting.js`、`test.js`，只创建缺失文件，保留用户修改；命令加入 `build.rs` 基线组、capabilities 与生成权限。
- **本地指标（FR-008）**：`ui/src/metrics.ts` 用 `createVersionedStorage`（`siduo.metrics`，version 1）保存固定字段与最多 32 个后端 ID（每个 ≤64 字符）；解析时把负值/非有限数重置、数值上限 1e12/1e15，损坏回退空快照。记录点：`promptNow`/`regenerate` 的响应（`stopReason` 非 `cancelled` 记完成并取回合 token/成本，异常记失败）、`newSession` 成功、`answerPermissionForSession`（允许/拒绝选项计数）、`submitFanout` 创建的线程数。面板订阅模块级 listener，清除需 `window.confirm`。
- **诊断包（FR-008 / R2-4）**：`buildDiagnosticsExport` 输出 `{version, exportedAt, metrics, features, diagnostics}`，始终经 `redactText`；超过 512 KiB 时先丢弃 `diagnostics.logs`，仍超限则丢弃 `diagnostics` 并置 `truncated`。`save_file_as` 增加可选 `extension` 参数（仅接受 ASCII 字母数字，默认 `html`），诊断导出保存为 `.json`。
- **反馈入口（R2-5）**：`.github/ISSUE_TEMPLATE/{bug_report,feature_request}.md` 要求不粘贴密钥；关于页新增 GitHub Issues 链接，应用不发起自动上报。
- **未选方案**：把能力发现引导做成不可关闭的模态（打扰用户，否决）；把开关默认变更交给后端发现向导统一携带（向导需要探测与确认，启动路径更长，否决）；在 goose 进程内热加载环境变量（broker 缓存无失效通道、补丁面更大，否决）；为示例工作区引入 Tauri resource 打包（增加打包面，按需生成更简单，否决）；把指标放 Rust 侧持久化（需要新增命令与权限，UI localStorage 版本化信封已满足本机、有上限与可清除要求，否决）。

- **默认值变更的兼容性**：对 `features.rs` 与 `ui/src/features.ts` 的读取逻辑做同构修改，确保已写入的显式 `false` 不会被新默认值覆盖；界面与 Rust 侧默认值必须一致（`ui/src/features.test.ts` 与 `features.rs` 测试互相对照）。

## 宪法检查

- [x] I. 规格先行：用户可见行为已写入 PRODUCT（FR-001 至 FR-009），实现时同步修订受影响规格。
- [x] II. 验证门禁：组件测试、Rust 测试、e2e 与 presubmit 覆盖；见「测试」。
- [x] III. 安全边界：不降低信任、命令策略与密钥规则；指标与诊断包复用脱敏且不自动上报。
- [x] IV. 补丁与依赖：不新增补丁与依赖；热生效复用现有重启与重连路径。
- [x] V. 许可证与来源：无外部源码复制。
- [x] VI. 界面与文案：文案走 `t()` 且中英文成对，键盘与焦点可达，沿用主题变量。
- [x] VII. 简单优先与可回滚：复用现有存储与组件模式；默认值可一键回退，引导与指标可删除文件回到旧行为。

**结论**：无违反。

## 风险

- 默认开启开关可能改变老用户体验：显式值保留；关闭路径测试覆盖；如出现问题可把默认值改回 `false` 并保留引导作为唯一入口。
- Provider 热重启与正在进行的回合竞态：只在空闲时自动执行，忙碌时显式确认；重启失败回退旧配置。
- 指标与诊断包可能泄露隐私：只存摘要计数与脱敏日志；测试扫描断言；不自动上传。
- 示例资源随包分发增加安装包体积：限制为小文本与脚本文件，测试检查大小。

## 测试

- 界面组件测试：`FeatureSettings` 分组与说明、`CapabilityGuide` 显示/跳过/启用推荐/焦点恢复/「保护在哪」/保护自检卡片（未点击不执行、三条演示、导出双格式）、`FirstRunSetup` 三步与跳过/连接测试、保护矩阵四类后端 × 三层（`ui/src/protectionMatrix.test.ts` 与 `BackendProtectionNotice.test.tsx`）、`onboarding.ts` 两类一次性记录、`protectionSelfCheck.test.ts`（文件名、演示文案、冲突提示与导出内容）（FR-001、FR-003、FR-004、FR-006、FR-009、FR-010、FR-011、NFR-004）。
- 状态测试：`src/state/providerReload.test.ts` 覆盖热重连保留工作区/当前会话、忙碌延后与外部后端跳过（FR-005）；`features.test.ts` 覆盖默认值、版本 2 信封（FR-002）；`metrics.test.ts`、`MetricsPanel.test.tsx` 覆盖记录、持久化、清除、损坏/越界字段与面板渲染（FR-008）；`diagnosticsExport.test.ts` 覆盖脱敏与 512 KiB 截断（FR-008、NFR-003）。
- Rust 测试：`features.rs` 默认值、版本 1→2 迁移与显式关闭读取（FR-002）；`example_workspace.rs` 只创建缺失文件并保留用户修改（FR-007）；`save_dialog.rs` 扩展名清洗与过滤器（NFR-004）；`governance::selfcheck::tests` 覆盖三条演示的 id/结果集合、`kind=probe` 事件只落在 `transport=demo`、演示目录清理、演示不计入决策统计（FR-011）；`governance::report` 覆盖 `probe` 字段只读 `kind=probe` 且拒绝进程冒烟的 `ok/failed`。
- e2e：全新安装或无已展示记录首启引导零进程且 `backends.json` 未变更；保存 provider 后自动重连可用；示例任务完成审批与 diff；诊断包经系统保存对话框导出（FR-001、FR-005、FR-007、FR-008）待 e2e 补齐。
- 手工与真机：真实 provider 下热重连与成本估算；签名与升级路径（SC-001 样本访谈记录在 `docs/evaluation/`）。

## 回滚

- 关闭能力发现引导：发布时可把引导默认开启改为版本化开关关闭，或回退组件；删除已展示记录不会恢复自动展示。
- 恢复开关默认值：把 `features.rs` 与 `features.ts` 默认值改回 `false`；显式用户值无需迁移。
- Provider 热重启出问题：恢复保存后的「重启后生效」提示与手动重启入口，保留原有配置写入流程。
- 指标与诊断包：删除对应存储文件并隐藏面板即可，不影响会话与其他设置。

## 复杂度跟踪

- **矩阵推导模块（`ui/src/protectionMatrix.ts`）**：新增一个纯函数模块，代价是比原来「三个模板」多一层间接；更简单的方案（在组件里按后端种类写死档位）被 AC-004 明确禁止，且会让清单与探测结果无法参与推导，否决。
- **共享矩阵组件（`ui/src/components/ProtectionMatrix.tsx`）**：把同一张表抽成组件，是因为规格要求引导、设置页、线程页三处逐格一致；三处各写一份渲染无法保证不漂移，否决。
- **自检命令（`apps/desktop/src-tauri/src/governance/selfcheck.rs`）**：新增一个宿主内模块与一个命令（三点同步：`main.rs` / `build.rs` / `capabilities/default.json`）。更简单的方案（只展示报告里的固定基线引用）无法满足「三条攻击演示的实际结果」，否决；不复用 `probe_stdio` 之外的新进程机制，演示目录一次性使用并在前后清理。
- 报告矩阵新增 `probe` 字段是加字段而不是换口径：`semantic` / `process` / `postHoc` 仍按 `tool-governance-gateway` AC-013 输出 `observed` / `unknown`，未改动该规格的语义。其余（引导、面板、存储、i18n）复用现有模式，不新增依赖与后台服务。

## 修订记录（2027-01-01，保护矩阵档位口径）

- 矩阵档位改为按探测态如实呈现：FR-004 / AC-004 与方案要点同步为「能力清单静态上限 + 该后端最近一次能力探测结果取较保守者，两者皆无则 `unknown`」，不再按后端类型写死「完整」「不可用」「语义层不可用」，也不新增「仅审批裁决与审计」这类专属档位；唯一来源是 `tool-governance-gateway` 的「能力探测与逐项标注」需求。缺实现结论不变（三层模板、远端一行、逐格推导均未落地），未删除或放宽任何 AC。
