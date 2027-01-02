# 后端契约分层与深度能力协商 — Tech

- 关联 `PRODUCT.md`：`docs/specs/backend-contract/PRODUCT.md`
- 关联 ADR：`docs/adr/0009-backend-contract-layers.md`

## 现状代码

- 能力判定：`ui/src/backendCapabilities.ts:34` 定义 `CapabilityId`，`:103` 的 `availability()` 计算握手声明与探测结果；`ui/src/state/store.ts:2102` 按 `(backendId, generation)` 记录能力探测。
- 桥基线：`apps/desktop/src-tauri/src/acp_bridge.rs` 承担审批路由、帧脱敏与方法级审计；`apps/desktop/src-tauri/src/governance/bridge.rs` 对审批请求写入 `_meta.siduo.governance`（并保留旧 `bridgePolicy` 一个契约版本）。原 `bridge_policy.rs` 已删除。
- 保护矩阵：`ui/src/components/BackendProtectionNotice.tsx` 的 `protectionLines` 由 `ui/src/protectionMatrix.ts` 的逐格推导（`ui/src/backendContract.json` 的治理桥层能力 + 当前后端握手 + `governance_report` 的探测/观测事实）生成三层保护态；显示标签集中在 `ui/src/components/ProtectionMatrix.tsx`。
- 深度能力载体：`patches/goose/*.patch` 共 42 个（v1.64.0；2026-12-29 批次 15 按子系统合并后，2026-12-28 批次 13 下沉 0078 深度契约握手，2026-12-25 外移与按子系统合并），分类与重量基线在 `patches/goose/LEDGER.md` 与 `scripts/patch-weight-baseline.json`；`scripts/check-patch-weight.ps1` 统计补丁数、私有进程内增量与内部层触达；`scripts/build-goose.ps1` 按 tag 重置、顺序应用补丁并构建 sidecar。
- 契约清单与映射（2026-12-25 已落地，2026-12-31 升 1.1.0）：`ui/src/backendContract.json`（当前契约版本 1.1.0、8 个桥层能力 + 7 个深度能力 = 15 个显式 ID）；`ui/src/backendContract.ts` 提供 `readDeepContract` / `deepProtectionState` / `contractSnapshot`；`apps/desktop/src-tauri/src/goose.rs:547` 的内置 sidecar 解析已不做 PATH 裸名回退；`patches/goose/capability-map.json` 覆盖当前 42 个补丁；`scripts/check-backend-contract.mjs` 校验清单、桥层 `initialize` 响应的 `deepContract` 注入（来源 `ui/src/backendContract.json`）与归属表一致并接入 presubmit。
- 扩展协商（2026-12-28，FR-011）：清单每项增加 `required` 与 `sinceContract`（默认 `required:false`、`sinceContract:"1.0.0"`，不改变既有三态）；`backendContract.ts` 解析可选 `activated[]`（缺失按 `capabilities` 处理），新增 `negotiateDeepContract(handshake, requested)` 返回 `declared/activated/unsupportedRequired/rejected`，版本主版本不匹配时 `activated` 为空、required 全部列入 `unsupportedRequired`；未声明请求只忽略、绝不回退到其他能力；`deepProtectionState` 对未激活的 required 能力返回 `unavailable`；`contractSnapshot` 增加 `negotiation`；`BackendProtectionNotice` 用 i18n 文案展示缺失 required 的原因。`scripts/check-backend-contract.mjs` 校验布尔 `required` 与合法 `sinceContract`。
- 外部口径（2026-12-28，FR-012）：Host 已管理 `.claude` 下的 hooks、技能与代理定义后，外部/终端后端的保护矩阵不再把 goose 必需能力缺失显示为「必需能力未激活」，而改用「不继承（仅内置 goose 进程内提供）」并追加外部后端原生执行与 Host 管理范围的说明；清单中 `claude-hooks`、`skill-agent-semantics` 标签与 unavailable 说明改为明确归属 goose 进程内实现，避免被读成 Claude Code 原生能力不可用。`negotiateDeepContract` 与三级状态计算不变。
- 交付：sidecar 由 `scripts/build-goose.ps1` 生成到 `apps/desktop/src-tauri/binaries/siduo-engine-*.exe`，由 Tauri 启动；握手未声明深度契约时由 UI 三态降级（不再展示“完整”），内置 sidecar 缺失时启动报错并给出修复路径。
- 状态（2026-12-25）：能力清单、0078 握手声明、三态保护矩阵（`BackendProtectionNotice` 与 `CapabilityGuide`）、补丁归属与私有增量预算已落地并有单测/门禁；设置-诊断页与“关于”页已单独展示后端契约版本（清单 `CONTRACT_VERSION`；当前后端在握手声明时同时显示声明版本，诊断导出同样包含）；安全边界不提供用户关闭开关，能力缺失只做如实降级（FR-009 于 2026-12-25 收敛为宪法 III 兼容的降级语义）。

## 方案要点

### 2026-12-31（治理网关接管后的契约升级，FR-024 至 FR-026）

- **契约升版**：`ui/src/backendContract.json` 新增 4 个桥层治理能力 ID（`tool-call-governance`、`unified-governance-audit`、`credential-gateway`、`governance-report`），连同既有 4 个桥基线 + 7 个深度能力共 15 个显式 ID；`contractVersion` 1.0.0 → 1.1.0，并收敛为单一常量 `CONTRACT_VERSION`（真源即清单的 `contractVersion`）。`ui/src/backendContract.ts` 导出该常量；新增 `apps/desktop/src-tauri/src/acp_bridge/contract.rs` 用 `include_str!("../../../../../ui/src/backendContract.json")` 解析并导出 Rust 侧 `CONTRACT_VERSION`，`payload_policy.rs:354-358` 的断言引用它（不再硬编码 `deepCapabilities == 7` 与 `"1.0.0"`）；`patches/goose/capability-map.json` 的 `contractVersion` 由 `scripts/check-backend-contract.mjs` 按既有规则与清单比对（AC-028）。矩阵档位由清单静态上限（声明了治理桥层能力即上限为完整/部分，未声明即未拦截）与后端探测结果取较保守者推导，两者都不由后端类型硬编码。
- **三态口径下沉到层**：`BackendProtectionNotice.tsx` 的 `protectionLines` 改为消费 `tool-governance-gateway` 的「后端 × 三层」矩阵（语义 / 进程 / 事后），三态（完整 / 部分 / 不可用）只作为每层的取值；「仅事后兜底」单独呈现。后端种类标签集中在 `ui/src/components/ProtectionMatrix.tsx`，且不再决定保障分类（AC-029）。
- **补丁归属与预算**：`0035` 删除、`0006`/`0076` 迁移、`0052` 只删重复判定、`0048` 拆回按主体瘦身；`capability-map.json` 与 `docs/adr/0009-backend-contract-layers.md` 的统计随 `scripts/patch-weight-baseline.json` 同批更新。G4 只声明补丁数维度达标（27 → 24），行数缺口约 3,000 行如实记录（AC-030）。
- **验收口径**：`check-patch-weight.ps1 -EnforceBudget` 的 `budgetShortfalls` 必须同时暴露「补丁数达标」与「行数不足」两件事，验收说明不得合并成「预算达标」。

### 2027-01-01（补丁预算行数维度改为只考核生产代码行，FR-026）

- **口径变更**：`scripts/check-patch-weight.ps1` 从补丁文本自动拆出生产行与测试行（测试产物路径 `tests/`、`*_test.rs`、`*.test.*`/`*.spec.*`，以及 `#[cfg(test)] mod tests` 段边界——含 `@@ … @@ mod tests` hunk header），新增 `privateInProcessProductionAdded` / `privateInProcessTestAdded`（新增）与 `privateInProcessProductionRemoved` / `privateInProcessTestRemoved`（删除）四个字段；v0.6/v0.8 的行数维度只判生产行，测试行继续打印但不参与判定。补丁数维度不变。
- **阈值重算**：冻结基线的私有新增行按同一方法重算为生产 9,720 / 测试 5,610（原 15,332 里包含 2 行纯 unified diff 文件头，旧计数把它当成了增删行），因此 v0.6 阈值是 `floor(9,720×0.7)=6,804`、v0.8 是 `floor(9,720×0.5)=4,860`；旧口径的 10,732 不再使用，也没有被搬到新口径。
- **实测结论**：私有进程内 25 个 / 新增 13,815（生产 8,840 + 测试 4,975）/ 删除 953（生产 844 + 测试 109）；补丁数维度 25/39（降 35.9%，≤27）达标，生产行维度 8,840 对阈值 6,804 **仍差 2,036 行**，`budgetShortfalls` / `budget note` 如实保留。
- **原因**：`0052` 的 2,460 行新增里一半以上是测试（旧人工拆分口径 1,358 测试 / 1,102 生产），按总新增行考核等于逼着删测试断言，与 ADR 0009 决策 4「不得删测试或降低安全边界」冲突。
- **方法边界**：只有补丁文本可见的证据才参与判定——若某个 hunk 落在测试模块里、但补丁里既没有 `#[cfg(test)]` 也没有 `@@ … @@ mod tests` 上下文（例如 `0052` 的 `acp/server.rs` hunk header 只有 `extensions:` 这类测试载荷行），该 hunk 计为生产行。这种情形只会**多算生产、少算测试**，即门禁更严，不会变松。

### 2026-12-28 批次 10（FR-017 i18n 可见中文扫描）

- 新增 `scripts/check-i18n-visible.mjs` + 测试：扫描 `.tsx` JSX 文本/可见属性与 `.ts` 可见落点的未翻译中文；历史 `.ts` 命中写入 `scripts/i18n-visible-baseline.json` 指纹白名单（只减不增），新增即失败；`.tsx` 命中直接失败。`presubmit.ps1` 接入该脚本与测试。既有 `ui/src/i18n.test.ts` 保留 t()/translate() 的 EN 表校验。

### 2026-12-28 批次 11（FR-018 e2e 覆盖补齐）

- 新增 `ui/e2e/host-assets.spec.ts`（mocked desktop IPC + fake-agent）覆盖 host-apps/host-recipes/host-schedules/host-agents/host-hooks/扩展页；`ui/e2e/fake-agent.mjs` 增加 resume-only 模式（只声明 `sessionCapabilities.resume` 并响应 `session/resume`），新增 `ui/e2e/session-resume.spec.ts` 验证 resume/load 分支。

### 2026-12-28 批次 12（FR-019 AcpConnection 类型收紧）

- `ui/src/acp/connection.ts`：`AcpConnection` 接口的会话/控制方法改用 SDK 响应类型（`ListSessionsResponse` 等）或模块内最小响应类型；`controlRequest` 调用处显式泛型；`store.ts` 与相关调用点移除多余强转；测试 doubles 同步类型。

### 2026-12-28 批次 13（FR-020 深度契约握手桥层注入 / E1 证据收口）

- 桥层：`payload_policy.rs` 新增内置 sidecar 握手注入——转发 `initialize` 响应时按 `ui/src/backendContract.json`（`include_str!` 单一来源）写入 `agentCapabilities._meta.siduo.deepContract = {version, capabilities}`，保留既有 `_meta`；仅 `relay_sidecar` 启用（外部后端不注入）。删除 `0078-deep-contract-handshake.patch`；`scripts/check-backend-contract.mjs` 校验桥注入来源与清单一致、无 0078 补丁。
- 能力归属：`0035` 归 `command-policy`（依赖 0006 的私有文件，无法单独上游）；`0043` 归 `model-reliability`（上游 #13003 非我方提交，维护者倾向移除隐式图片路径）；`0002`/`0003`/`0070` 归维护类 `upstream-candidate`（已提交上游 issue #14541/#14542/#14557）。预算口径不变（仍按私有进程内能力补丁），剩余差距如实保留。

### 2026-12-29 批次 15（E1 收口：按子系统合并补丁 + 预算口径对齐 ADR）

- 补丁合并：在不改变最终树的前提下，把相邻空档内同能力补丁按子系统合并为 8 个 bundle（`0004-model-reliability-bundle`←0004+0007、`0026-claude-hooks-bundle`←0026+0030、`0048-secret-hygiene-bundle`←0048+0051、`0049-model-reliability-bundle`←0049+0050、`0057-skill-agent-semantics-bundle`←0057+0065+0067、`0063-claude-hooks-bundle`←0063+0066、`0072-claude-hooks-bundle`←0072+0074、`0073-acp-extensions-bundle`←0073+0075+0080）；补丁文件 52 → 42，私有进程内补丁 37 → 27。原始 52 补丁逐补丁重放为提交以提供 3-way 基底，合并后最终 tree hash 与原 52 补丁树逐字节一致，且新栈 42/42 按序 `git apply` 干净应用。
- 预算口径：`check-patch-weight.ps1` 按 ADR 0008 §3 / ADR 0009 决策 4 / SC-003 的「补丁数或新增行数」改为任一维度达到阶段目标即通过，两项均不足方失败；未达标维度写入 `budgetShortfalls` / `budget note`。当前私有 27 个（较冻结基线 39 降 30.77%，≤27 阈值）满足补丁数维度，私有新增行 15,014（降 2.07%，阈值 ≤10,732）仍不足并如实记录；`-FailOnRegression -EnforceBudget` 通过（capabilityErrors 0）。基线 2026-12-29：42 补丁 / +15,526 / −1,126，私有 27 / +15,014 / −1,005。

### 2026-12-29 批次 16（FR-017 `.ts` 旧中文白名单清零）

- `ui/src/**/*.ts` 历史可见中文全部改走 `translate()` 并补齐 `ui/src/i18n.ts` 的 EN 条目，`scripts/i18n-visible-baseline.json` 清空（0 条）；`check-i18n-visible.mjs` 报告 `.tsx` 与 `.ts` 均零命中；`i18n.test.ts` 校验全部 key 有 EN 对照。

### 2026-12-29 批次 18（FR-021 统一脱敏引擎：内置正则 + redaction.yaml + 已解析密钥值）

- `redaction_settings.rs`：新增带缓存的 ``custom_regexes()``/``active_patterns()``/``has_custom_rules()``/``invalidate_custom_cache()``（按文件大小与修改时间刷新，缺失/损坏/超 256 KiB 回退内置规则；``save_redaction_rules`` 写后失效缓存）；测试用线程局部路径覆盖避免影响并行测试。
- `redaction.rs`：``redact`` 使用 ``active_patterns()``（内置 + 自定义）后再按登记密钥值（``register_secret``，≥8 字符，去重、长值优先）掩码为等长 ``*``；新增 ``clear_registered_secrets``；``redact_if_secret`` 在存在自定义规则或文本命中登记密钥时也走完整脱敏。
- `secrets.rs`：``get_mcp_secret`` 与 ``get_mcp_oauth``（token/refresh/client_secret）读到的值登记进脱敏已知密钥；``mcp_secrets.rs`` 注入时再登记。日志、通知、本地控制事件、桥层帧、验收单与团队资产均经 ``redact``/``redact_if_secret`` 自动继承。
- 测试：``registered_secret_is_masked_even_without_a_token_pattern``、``custom_rules_apply_to_redact_and_reload_after_save``（含日志行与内置规则继续生效、损坏回退），以及既有 ``redaction_settings``/``mcp_secrets``/``secrets`` 测试保持通过。

### 2026-12-29 批次 19（FR-013 单帧上限与分片上限统一）

- `acp_bridge/ws_protocol.rs`：`ServerFrameRedactor::feed_inner` 与 `relay_server_frames_io` 对数据帧（opcode 0x0/0x1/0x2）的单帧载荷统一套用 `MAX_MESSAGE_BYTES`（16 MiB）上限，超过即返回 `websocket frame too large` 并释放缓冲；控制帧保留 64 MiB 帧保护。新增 `redactor_rejects_single_data_frame_above_message_cap`、`relay_rejects_single_data_frame_above_message_cap`。

### 2026-12-29 批次 21（FR-022 非 sink 可见中文清偿）

- `ui/src/state/store.ts`：`stopNotice`/`turnNotice` 提示、会话/分支默认标题（`新会话`/`会话`/`分支`）、错误兜底（`切换后端失败`/`阶段会话创建失败`/`阶段执行失败`/`并行线程创建失败`）、并行线程创建提示（占位符 `{count}`）、协作阶段标题与模板名改走 `translate()`；`ui/src/fanout.ts` 共享工作区警告经 `translate()`；`backendProfiles.ts` 的降级能力描述增加 `valueKey` 标记，`BackendSettings.tsx` 渲染时经 `t()`；`ModelSettings.tsx`/`FirstRunSetup.tsx` 供应商显示名经 `t()`；`CollaborationDialog.tsx`/`CollaborationSettings.tsx` 模板名经 `t()`；`attachments.ts`/`acp/transcript.ts` 附件默认名经 `translate()`；`i18n.ts` 补齐 14 条 EN 对照。中文键表（调用点 `t()`）、zh-only `theme/issues.ts`/`toolDescriptions.ts`、模型种子与提示词常量保持原状。

### 2026-12-29 批次 23（FR-023 bridge_policy 持久批准 fail-closed）

- `apps/desktop/src-tauri/src/bridge_policy.rs`：`annotate_permission_request` 在高危命令匹配时除写入 `_meta.siduo.bridgePolicy` 外，过滤 `params.options` 中 `kind`/`optionId` 为 `allow_always` 的持久允许项，只保留逐次批准/拒绝选项；`payload_policy.rs` 与模块文档同步为“警告 + 持久批准关闭”；测试覆盖选项过滤、安全请求不变、幂等与 `_meta` 保留。完全自动 deny 仍为文档边界（外部后端无等价策略确认通路、误报会剥夺用户批准权）。

### 2026-12-29 批次 24（FR-017 扫描器覆盖 .ts 全部字面量）

- `scripts/check-i18n-visible.mjs`：新增 `scanTsLiterals`（词法扫描 `.ts` 字符串/模板字面量，排除 `t()`/`translate()` 直接参数、`SINK_FIELDS` 赋值与 `new Error` 重复命中），`scanRepository` 同时返回 `tsLiteralHits`，`runCheck`/`--write-baseline` 将 sink 与非 sink 命中统一纳入只减不增基线；新增 `ts-literal` 类型。`scripts/i18n-visible-baseline.json` 记录当前遗留 279 指纹 / 316 次（调用点 `t()` 消费的键表、zh-only 本地化表、模型种子/提示词常量），任何新增未包裹中文都会失败。测试：新增非 sink 夹具与基线只减不增用例，`node --test scripts/check-i18n-visible.test.mjs` 17 passed；真实仓库 `.tsx` 0 命中、`.ts` 0 sink、316 次非 sink 在基线内。

### 2026-12-29 批次 28（FR-017 非 sink 基线清偿 46 条）

- 把在渲染/调用时求值的错误文案与标签改为在函数返回处直接 `translate()`/`t()`：`ui/src/errors.ts`（6 条提示）、`ui/src/providerReload.ts`（3 条重载提示）、`ui/src/messageEstimates.ts`（5 条消息类型标签，经传入的 translate）、`ui/src/symbols.ts`（13 条符号类型标签）、`ui/src/skillLayers.ts`（4 条层标签）、`ui/src/schedules.ts`（7 条星期 + 4 条名称校验）、`ui/src/state/attention.ts`（4 条标题）。`scripts/i18n-visible-baseline.json` 由 279 指纹 / 316 次降为 233 指纹 / 270 次（−46，只减不增）；zh-only 本地化表（`toolDescriptions`/`extensions`/`slashCommands`/`providers`/`theme/issues`/`backendMessages`）、模型提示常量，以及会被持久化后再由 `t()` 渲染的 `continuationSupport.reason` 保留键语义未动。

### 2026-12-29 批次 34（FR-017 providers/协作模板 getter 延迟翻译，清偿 10 项）

- `ui/src/providers.ts`：`PROVIDERS` 的 4 个中文 `displayName` 与 6 个 `note` 改为对象 getter 内 `translate("...")`（访问时按当前语言求值，避免模块级冻结），共 9 个唯一键 / 10 次出现；`ui/src/i18n.ts` 补齐 5 个缺失的 note EN 条目。`ui/src/collaboration.ts`：`DEFAULT_COLLABORATION_TEMPLATE.name` 改为 getter `translate("计划 → 执行 → 审查")`（1 项）。`scripts/i18n-visible-baseline.json` 由 134 指纹 / 144 次降为 124 指纹 / 133 次（−10 / −11，只减不增）。

### 2026-12-29 批次 33（FR-017 标签表函数化与死常量移除，清偿 12 项）

- `ui/src/app/appViewState.ts`：删除 `EFFORT_LABELS`/`MODE_LABELS` 两个中文标签表，改为 `effortLabel(value, t)` 与 `modeOptionLabel` 的 switch 内 `t("...")`（8 项），`App.tsx` 改为调用 `effortLabel`；`i18n.test.ts` 的 mode/effort 结构测试改为直接扫描 `appViewState.ts` 的字面 `t("…")` 键并断言至少 8 个且都有 EN（不放宽）。`ui/src/providers.ts`：移除无调用且规格明确不在计划的死常量 `DEGRADATION_LADDER`（4 项）。`scripts/i18n-visible-baseline.json` 由 146 指纹 / 156 次降为 134 指纹 / 144 次（−12，只减不增）。

### 2026-12-29 批次 32（FR-017 zh-only 描述表改用 translate，清偿 37 项）

- `ui/src/extensions.ts`（14 条官方扩展描述表改为 `(language) => translate("...", undefined, language)`，`extensionKindLabel` 的 内置/平台 改直接 translate，共 16 项）、`ui/src/slashCommands.ts`（14 条内置命令描述表同改）、`ui/src/toolDescriptions.ts`（7 条内置工具描述表同改）；三处仍只在 `language === "zh"` 分支查表，英文返回后端原始 description，行为不变。`ui/src/i18n.ts` 补齐 32 个缺失 EN 条目（另 5 个已存在）。`scripts/i18n-visible-baseline.json` 由 183 指纹 / 193 次降为 146 指纹 / 156 次（−37，只减不增）。

### 2026-12-29 批次 31（FR-017 主题校验消息改用 translate，清偿 18 项）

- `ui/src/theme/issues.ts`：18 条校验消息的格式化从模板字符串改为 `translate("...", { subject }, language)`（显式传入 `language`，中文格式化仍只在 zh 分支执行，英文路径原样返回后端英文消息）；`ui/src/i18n.ts` 为 18 个键补齐 EN 条目（含 `{subject}` 占位）。`scripts/i18n-visible-baseline.json` 由 201 指纹 / 211 次降为 183 指纹 / 193 次（−18，只减不增）。

### 2026-12-29 批次 30（FR-017 非 sink 基线再清偿 5 项）

- `ui/src/collaboration.ts`：`ROLE_LABEL_KEYS` 表改为 `roleLabel()` 函数内 `translate()`（计划/执行/审查 3 项），`CollaborationDialog.tsx`/`CollaborationSettings.tsx` 改调该函数；`ui/src/app/useAppEffects.ts` 与 `ui/src/state/store.ts` 把模板表达式内的 `t()/translate()` 提到模板外（修复扫描器将表达式内中文误计入模板的两处命中，共 2 项）。`scripts/i18n-visible-baseline.json` 由 206 指纹 / 216 次降为 201 指纹 / 211 次（−5，只减不增）。

### 2026-12-29 批次 29（FR-017 非 sink 基线再清偿 27 项 / 54 次）

- `ui/src/state/storeCatalog.ts`（5 项 29 次）与 `ui/src/state/store.ts`（9 项）：`gooseAction(family, label, ...)` 的 action 标签改为在调用处 `translate("...")`（`gooseAction` 内部再次 `translate(label)` 在 zh/en 下均为幂等）。`ui/src/components/settings/skillSettingsHelpers.ts`：`PROBE_VERDICT_LABEL` 表改为 `probeVerdictLabel()` 函数内 `translate()`（4 项），`SkillSettings.tsx` 改调该函数。`ui/src/backendProfiles.ts::describeBackendTarget`：`labelKey` 与 `valueKey` 描述改为 `translate()`（9 项 12 次）。`scripts/i18n-visible-baseline.json` 由 233 指纹 / 270 次降为 206 指纹 / 216 次（−27 / −54，只减不增）；`store.ts` 中用于匹配后端错误文本的 `"不在选项"` 与 `"${} · ${}"`、zh-only 表、模型提示、中文键表保持不动。






### 2026-12-28 批次 9（FR-016 探针表生命周期）

- `ui/src/backendCapabilities.ts`：`recordCapabilityProbeFor` 记录当前 generation 时清除同后端旧 generation 条目（保留同 generation 其它能力）；新增 `resetCapabilityProbesFor(backendId)`；`store.ts` 在 `handleClosedConnection`/`resetBackend` 调用（经 backendReset 注入回调）。测试：backendCapabilities 新增旧 generation 清理/按后端重置用例。

### 2026-12-28 批次 7（FR-014/FR-015 治理真门禁）

- `scripts/check-patch-weight.ps1`：新增冻结 2026-12-24 基线常量（只读，不从现状回写）与阶段目标（v0.6 30% / v0.8 50%），计算私有进程内补丁数与新增行数下降并 fail-closed；加强 capability-map 的维护类证据校验（upstreamIssue/状态）。
- `scripts/check-model-surface.mjs`：eval 证据需含新增的实质内容；`scripts/check-specs.mjs`：复杂度跟踪占位词检查；新增 `scripts/check-doc-facts.mjs` 校验 ADR 0009 数字、补丁 README 表、specs README 索引；`presubmit.ps1`/CI 加 skill-trigger-eval 测试与文档事实门。

- 保障范围提示（`BackendProtectionNotice`）与顶栏/上方横幅之间保留 `mt-2` 顶间距，与底部 `mb-2` 对称；提示框不贴顶。
- 内置后端冷启动在桥就绪后广播一次 `backend://changed`；`restart_backend` 的内置臂在重启成功后递增公开 generation 再广播（失败路径维持不递增，见既有测试）。界面 `applyBackendStatus` 在「当前连接状态为 error 而新状态为 ready」时无条件走一次重置重连，横幅随之清除。

1. **能力清单（单一事实来源）**
   - 在 `ui/src/backendCapabilities.ts` 的 `CapabilityId` 之上扩展 `DeepCapability` 结构：`{ id, layer, scope, guarantee, bridgeFallback, probe }`，并单独维护 `contractVersion`。
   - 清单以版本化清单文件维护（建议放 `ui/src/`，由脚本校验/生成 Rust 侧可读副本），避免两端手写漂移；Rust 桥只消费 capabilityId 与版本用于握手校验和诊断，不复制业务文案。
   - 保护矩阵 `BackendProtectionNotice.tsx` 改为从清单 + 当前后端握手/探测结果生成，删除静态文案列表（AC-001、AC-004）。
2. **绑定与握手（FR-002、FR-003、FR-005）**
   - 随包 goose 在 ACP `initialize` 的 `_meta.siduo.deepContract` 中返回 `{ version, capabilities: [{ id, level }] }`；桥记录最近一次握手并按 `(backendId, generation)` fencing（复用 `multi-backend` 的 generation 规则）。
   - 三态计算：`完整` = 当前是随包 sidecar ∧ 握手声明包含该能力 ∧ 探测通过；`部分` = 桥层有对应基线能力且已启用；`不可用` = 其余。外部/远程/终端后端跳过进程内分支，最多为 `部分`。
   - 契约版本与 goose 版本分别记录在诊断信息；goose 版本升级不改门控，只有契约版本或能力 ID 变化才改。
3. **交付校验（FR-004）**
   - `scripts/build-goose.ps1` 构建时写入契约版本戳（随二进制元数据或握手字段）；app 启动记录 sidecar 路径、版本与哈希。
   - Tauri 启动路径：sidecar 缺失、哈希不符或握手未返回 `deepContract` 时返回错误与修复指引（重装/修复安装包），禁止静默回退 PATH goose（消除审计 S5）。
4. **补丁台账与预算（FR-006、FR-007、FR-008）**
   - 机器可读归属表为 `patches/goose/capability-map.json`（`capabilityId` 或维护类别 `test-format` / `upstream-candidate` / `bridge-candidate`，以及 `upstreamStatus`）；`scripts/check-patch-weight.ps1` 校验：无归属 => 失败；`LEDGER.md` 只做摘要。
   - 新增预算字段：`privateInProcessAdded`（排除测试/格式与上游已接受补丁），并按补丁文本拆出 `privateInProcessProductionAdded` 与 `privateInProcessTestAdded`（测试产物路径 + `#[cfg(test)] mod tests` 段边界，含 `@@ … @@ mod tests` hunk header）；v0.6/v0.8 的行数维度只看生产行，测试行照常输出、不参与判定；C 类单独清单输出。
   - 新补丁评审模板加三问：桥层可观察？上游会要？能力 ID？缺一不得进补丁目录。
5. **减负路径（与 ADR 0009 一致）**
   - 先外移：已外移 0040（就绪探测改走上游 `/mcp-app-proxy` 鉴权路由）与 0005（桥转发内置 sidecar 时丢弃 `Origin`，不再放宽 goose 默认策略）；已外移内容型内置技能 0054/0056/0058/0059/0064（7 个方法论技能改由司舵 `skill_pack` 投放到 goose 配置目录 `skills/`，语义与回滚见 `docs/specs/skill-layers/TECH.md` 修订）；已外移 0008 断线待审批重放（`acp_bridge.rs::relay_sidecar` 在存在未应答 `session/request_permission` 时保持 sidecar 连接并读空服务端帧，最多 600s；重连后 UI 的 `session/load` 走上游 `resend_pending_tool_permissions`，规格见 `attention-queue` 修订）。
- 2026-12-26 真实模型 e2e 复核：0008 断线审批重放初测未闭环（旧 run 仍 active 时 session/load 跳过重发），已由新增补丁 0080-pending-approval-reconnect-routing.patch 修复——旧 run 保留、待审批重发到新连接并把后续事件路由到最新连接，真实模型 e2e 通过（见 docs/evaluation/real-model-0008-reconnect-2026-12-26.md）。
   - 再上游化：Windows/持久化修复（0001、0010、0033、0035、0036、0038、0043、0011）、provider 可靠性 0007、hooks/技能通用修复按主题提 PR。
   - 剩下的私有进程内补丁按子系统合并治理（hooks、skills、policy/trust、acp-ui、windows-persist），目标减补丁数而不动安全边界。已完成第一轮（2026-12-25）：把连续且同能力归属的 19 个私有补丁合并为 5 个文件（claude-hooks 18→3、secret-hygiene 2→1、skill-agent-semantics 4→1），补丁文件 70→51、私有进程内 56→37，行为不变；映射见 `patches/goose/LEDGER.md`「按子系统合并治理」。
   - 终极形态：上游 tag + 少量缝隙补丁 + 司舵第一方扩展（向上游争取拦截口后迁移私有逻辑）。

## 宪法检查

- [x] I. 规格先行：本规格与 ADR 0009 先于实现落盘；用户可见的三态呈现与降级路径已写入 PRODUCT。
- [x] II. 验证门禁：AC-001～AC-013 对应测试计划见下节，实现时接入 presubmit。
- [x] III. 安全边界：FR-007/NFR-001 明确不得以契约分层或补丁预算名义降低保护。
- [x] IV. 补丁与依赖：本规格不新增依赖或后台服务；补丁治理规则反而收紧补丁准入。
- [x] V. 许可证与来源：不复制第三方代码，仅引用路径与既有台账。
- [x] VI. 界面与文案：NFR-004 要求三态文案走 `t()` 且中英文成对。
- [x] VII. 简单优先与可回滚：能力清单复用现有 `backendCapabilities.ts`；每能力可关闭回退，清单版本可回滚。复杂度见“复杂度跟踪”。

## 风险

- 上游 goose 不提供拦截口：缝隙补丁与现有补丁的维护税长期存在；按子系统治理、逐主题上游化的路线不依赖上游接受。
- 契约版本与实现漂移：能力声明与实际行为不一致会导致 UI 误报“完整”；需要握手表单与探针测试（AC-002、AC-003）以及升版本 checklist。
- 启动校验误伤：开发构建或用户显式选择的外部后端可能被误拒；校验必须区分“随包 sidecar”与“用户显式选择的外部后端”，错误信息给出修复路径。
- 补丁归属校验的一次性成本：当前 53 个补丁（外移与合并前 76 个）需逐条补 capabilityId 或维护类别，已在 `capability-map.json` 一次性完成并由脚本门禁防止回退。
- 性能：三态计算与清单读取只发生在握手/状态变更时，不进入每轮推理热路径。

## 测试

- 清单与三态：`ui/src/backendCapabilities.test.ts`（清单 schema、重复 ID、三态计算、按能力门控）；`ui/src/components/BackendProtectionNotice.test.tsx` 增加矩阵来自清单的用例（AC-001、AC-002、AC-003）。
- 扩展协商：`ui/src/backendContract.test.ts` 覆盖 required 未激活、非法 activated 降级、未声明请求被忽略且不回退、版本主版本不匹配、诊断快照含 negotiation；`BackendProtectionNotice.test.tsx` 覆盖缺失 required 原因文案（AC-015）与外部口径（AC-016）。
- 外部口径：`ui/src/components/BackendProtectionNotice.test.tsx` 覆盖 stdio 无契约时不显示「必需能力未激活」、显示「不继承（仅内置 goose 进程内提供）」与 Host 管理范围说明（AC-016）；内置缺 required 能力仍显示未激活。
- 握手：Rust 桥测试覆盖 `_meta.siduo.deepContract` 解析、缺失/畸形时的降级与 `(backendId, generation)` fencing；fake backend 不声明契约时不得完整（AC-002、AC-005）。
- 交付校验：启动路径测试覆盖 sidecar 缺失/损坏/握手失败三种情形，断言没有 PATH goose 启动（AC-004）。
- 台账与预算：`scripts/check-patch-weight.ps1` 与 `scripts/check-backend-contract.mjs` 覆盖当前全部补丁（53/53）归属校验、预算口径（`privateInProcessAdded` 及其生产/测试拆分，行数维度只判生产行）与维护类别单独清单（AC-006、AC-007、AC-008）。
- 降级回退：部分声明/缺失契约测试断言只降级缺项、其余保持完整、会话可用、数据保留（AC-009）。
- 安全与回归：既有工作区信任、命令策略与脱敏测试全绿；`npm --prefix ui test -- --run`、Rust 测试与 e2e（AC-010、AC-011）。
- 诊断与 i18n：诊断导出快照测试与 `ui/src/i18n.test.ts`（AC-012、AC-013）。

## 回滚

- 决策级回滚：把 ADR 0009 状态改为 `已取代`/`废弃` 并回到 ADR 0008 现状；能力清单保留但 UI 回退到静态保护矩阵，不迁移数据。
- 能力级：每个深度能力在清单中有开关，关闭即回退到 `bridgeFallback` 描述的行为；清单版本号可回滚到上一版本。
- 交付级：恢复 `scripts/build-goose.ps1` 的旧 sidecar 与旧启动校验；sidecar 二进制可原子替换。
- 补丁级：只增删 `patches/goose/*.patch` 条目并重建 sidecar；不涉及持久化格式。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增版本化能力清单与三态计算（跨 UI/Rust/文档的单一事实来源） | 外部与内置后端的保障差异需要可协商、可测试、可回滚，不能靠静态文案 | 继续在 UI 硬编码保护矩阵：无法随握手与能力探测变化，容易出现“外部后端被标完整”的不一致（AC-003/SC-004），也无法沉淀契约版本（FR-005） |
| 补丁台账新增归属/预算字段与校验 | 当前 53 个补丁必须可追溯到能力，预算只考核私有进程内增量 | 只靠人工台账：无法在 presubmit 阻止无归属补丁与预算口径漂移（AC-006/SC-003） |
