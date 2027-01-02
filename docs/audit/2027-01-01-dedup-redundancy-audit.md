# 司舵（Siduo）重复与冗余专项审计报告

- 审计日期：2027-01-01
- 审计范围：`ui/src/`（React/TypeScript 前端）、`apps/desktop/src-tauri/src/`（Rust/Tauri 后端）
- 排除项：`node_modules`、`.build/`、生成代码、第三方库、测试 fixture、跨后端解耦所需的有意独立适配
- 审计依据：项目"同一功能域常量/纯函数/类型应收敛到共享模块、命令层保持薄、跨后端适配为解耦有意独立属合理重复"约束

---

## 一、总体结论

项目整体去重水平较高，主要共享机制执行到位：

- **前端脱敏**：完全收敛在 `ui/src/redaction.ts`（`redactText` / `redactErrorDetails`），全仓无第四处散落正则，测试 fixture 例外合理。
- **错误映射**：收敛在 `ui/src/errors.ts` 与 `ui/src/providerErrors.ts`，组件层统一走 `errorText`。
- **模型 ID 归一化**：收敛在 `ui/src/state/storeHelpers.ts`（`normalizeModelId` / `resolveModelId` / `providerAdvertised`）。
- **版本化存储**：`ui/src/settings/schema.ts` 的 `createVersionedStorage` 被 40+ 处使用（mcp.ts、providers.ts、drafts.ts、workspace.ts、theme/*、shortcuts/store.ts 等），是项目主力存储抽象。
- **Rust 命令层**：校验已下沉到 `check_credential_profile_id` / `check_credential_env_name` / `features::require(EXTERNAL_BACKEND)` 等辅助函数，命令层保持薄。
- **后端适配器**：本地 sidecar relay 与远程 WS relay 已共享 `pump_ws_client_frames` / `relay_server_frames` / `encode_client_masked_frame` / `audited_transform` / `InterruptibleStream`，核心 pump 抽象已收敛。
- **Rust 未使用导出**：`cargo check` 无 `dead_code` / `never used` 警告，Rust 侧无未使用导出问题。

**主要问题集中在三处**：Rust 端 WebSocket URL 双重校验规则漂移（D-01，High）、前端 settings 面板 React 组件层的 state 管理样板重复（S-01/S-02，High）、前端少量未使用导出（U 系列，Low）。

---

## 二、审计发现表

| 编号 | 类型 | 级别 | 位置 | 代码证据 | 重复对象/冗余原因 | 差异点 | 影响 | 合并/删除建议 | 合并风险 |
|---|---|---|---|---|---|---|---|---|---|
| D-01 | 语义重复（平行校验） | High | backend_profile.rs L500-537 vs remote_transport.rs L64-121 | profile 版：`parsed.scheme()` 限 ws/wss、拒绝 username/password/fragment、host 非空、`is_token_query_key`、明文 ws 限 `LOOPBACK_HOSTS`；transport 版：同一组规则 + 端口校验 + 默认路径 `/acp` + 构造 `RemoteWsTarget` | 同一安全规则（external-backend/TECH.md L227："非回环明文 ws:// 一律拒绝"）两处独立实现 | profile 版收集中文问题列表（不校验端口）；transport 版构造拨号目标（强制端口、处理默认路径） | 任一处改规则（如新增 scheme、新 token query key）另一处不跟进；回环判定一处用常量一处硬编码 | 抽 `ws_url_violations(url) -> Result<UrlProfile, Vec<String>>` 公共判定，两函数各自叠加专属逻辑 | 低-中：保留两处文案分支（中文用户文案 vs 内部英文） |
| D-02 | 完全重复 | Medium | acp_bridge.rs L266-276 vs remote_transport.rs L169-174 | 两处均为 `token.filter(\|t\| !t.is_empty())` + `token.contains(['\r','\n'])` -> `"backend token contains a control character"` | token 注入防护逐字重复，错误文案也相同 | 无差异 | token 注入防护散落两处，放宽时需改两处 | 抽 `sanitize_remote_token(Option<String>) -> Result<Option<String>, String>` 放 remote_transport.rs | 低：纯提取，行为等价 |
| D-03 | 重复常量 | Medium | backend_profile.rs L352 vs remote_transport.rs L97 | profile 版用 `LOOPBACK_HOSTS.contains(&host)`；transport 版硬编码 `matches!(connect_host, "127.0.0.1" \| "localhost" \| "::1")` | 同一组回环地址一处常量一处硬编码 | transport 版用 `matches!` 宏 | 新增回环地址（如 `::ffff:127.0.0.1`）时两处需同步，transport 版不会跟进 | transport 版改用 `crate::backend_profile::LOOPBACK_HOSTS.contains(&connect_host)` | 低 |
| S-01 | 近似重复 | High | 13 个面板 / 41 处：AgentSettings, ClaudeAgentSettings, BackendSettings, ModelSettings, HooksSettings, PromptSettings, RecipeSettings, ScheduleSettings, ServerSettings, RemoteWorkspaceSettings, SkillSettings, AutonomySettings, OrchestrationPolicySettings | `setSaving(true); try { await ...; setSaving(false); } catch(e) { setSaving(false); setError(errorText(e)); }` 四段式 | saving/error 状态机各自手写 | 各面板的 save 函数体不同 | 样板代码 60+ 行分散，新增面板需复制粘贴 | 抽 `useSettingsAction()` hook 返回 `{ saving, run, error }`，放 `ui/src/settings/useSettingsAction.ts` | 中：需先用 1-2 个面板做迁移样板（推荐 HooksSettings、McpSettings） |
| S-02 | 近似重复 | High | ≥9 处：LibraryProjection L216/278, GlobalSkillLibrary L44/94, LibrarySettings L127, McpRegistrySettings L232, BackendSettings L188/1409, DiagnosticsSettings L122, SkillSettings L306/451, HooksSettings L42-48 | `catch(e) { logError("label", e); setError(errorMessage(e)); }` 三段式 | 错误处理样板重复；HooksSettings L46 手写 `loadError instanceof Error ? loadError.message : String(loadError)` 未复用 `errorText` | 各面板的 log label 不同 | 错误处理不一致风险（HooksSettings 手写 instanceof 会漏掉 Error 子类的 cause） | 与 S-01 合并为同一 hook；HooksSettings 改用 `errorText` | 低 |
| S-03 | 重复文案 | Medium | 8 个面板：AgentSettings "已保存，重启应用后生效"、McpSettings "已保存修改，新建或重新打开会话后生效"、SkillSettings "技能已保存"、RecipeSettings "配方已保存"、WorkflowSettings "工作流已保存"、ClaudeAgentSettings "已保存代理{name}" | "已保存"成功提示字面量散落 6+ 种变体 | 各面板各自 setMessage(t("…")) | 文案变体已分裂 | 文案不统一，i18n key 散落 | 抽 `useSavedMessage(kind)` 返回 i18n key 常量 | 低 |
| S-04 | 近似重复 | Medium | 25 个面板 / 45 处：SkillSettings(4), ModelSettings(5), RecipeSettings(5), BackendSettings(3) 等 | `confirmDialog({ title, message, danger: true }).then(ok => { if(ok) { await deleteX(); setMessage("已删除"); } })` 删除确认 | 删除确认样板重复 | 各面板的 delete 函数体不同 | 样板代码分散 | 抽 `useConfirmDelete()` hook | 低 |
| S-05 | 近似重复 | Medium | 4 个面板：BackendSettings, RemoteWorkspaceSettings L35-38, McpSettings L37-39, ModelSettings | "测试连接"三态状态机（running/done/failed）各自实现；ConnectionTestResult 组件已共用渲染层但状态机未共用 | 三态 union + 调用入口各自实现 | RemoteWorkspaceSettings 自写 TestState union；McpSettings 用 statuses Record | 状态机不一致风险（超时/取消逻辑各自实现） | 抽 `useConnectionTest(tester)` hook，放 ConnectionTestResult.tsx 旁 | 中：需处理 AbortController 取消 |
| S-06 | 近似重复 | Low | 4 个面板：HooksSettings L31-52, ClaudeAgentSettings, AgentSettings, ExtensionSettings | workspace 空值守卫 + loaded/error 状态机 | 空 workspace 短路逻辑各自手写 | 各面板的 loader 函数不同 | 样板代码分散 | 抽 `useWorkspaceScopedLoader(workspace, loader)` hook | 低 |
| S-07 | 冗余代码 | Low | 20 个文件 | `errorText as errorMessage` 别名 import 不一致；HooksSettings L46 未 import 而手写 instanceof | 命名不一致 + 手写 instanceof | 各文件 import 名不同 | 可读性差；HooksSettings 手写 instanceof 漏 cause | 统一命名为 `errorText`；HooksSettings 改用 `errorText` | 低 |
| U-01 | 冗余代码（历史残留） | Low | backendAdmin.ts L284 + mcp_registry.rs L1700-1707 | `mcp_secret_present(host_id, server_id, field) -> bool`：查询"指定主机/服务器/密钥字段是否已存密钥" | Rust 命令存在且已注册（main.rs L514），前端封装存在但组件未调用（只在 test 被 mock）。**2027-01-02 复核修正**：本条原判「前后端两端死代码，可删」**有误**——`ui/src/mcp.ts` 的 `migrateLegacyMcpServers`（旧版 MCP 服务器配置迁移到注册表）通过 `call("mcp_secret_present", ...)` 以**命令字符串**直接调用，不经过 `backendAdmin.ts` 封装，因此「Grep 全仓无 import」的判据漏掉了它。该命令在迁移路径上是活的：它决定已存在的密钥字段是否要写入，避免覆盖用户已存凭据 | `backendAdmin.ts` 的 TS 封装无真实消费者；Rust 命令本身有真实消费者 | 仅前端封装是死代码 | **保留 Rust 命令**（迁移路径依赖）；可删的只有 `backendAdmin.ts` 的 TS 封装与对应 test mock | 低 |
| U-02 | 冗余代码（功能缺口） | Low | backendAdmin.ts L349 + mcp_oauth.rs L1897-1901 | `mcp_oauth_status(host_id, server_id) -> OAuthStatus`：查询 MCP 服务器 OAuth 令牌当前状态（未授权/已授权/需刷新/失败） | Rust 命令存在且已注册（main.rs L522）。**已核实**：OAuth 登录全套流程命令（`mcpOauthBegin`/`mcpOauthCompleteLoopback`/`mcpOauthDeviceBegin`/`mcpOauthDevicePoll`/`mcpOauthCompletePaste`/`mcpOauthSignOut`）组件全部接入（McpRegistrySettings.tsx L12-17），唯独状态查询未接——组件 state `oauthStatus`（L180）只在登录流程成功后写入，从不主动查询 | 唯独状态查询未接入 | 重启应用后 UI 不知道哪些 MCP 服务器已授权，OAuth 状态徽标为空 | **保留命令、补接 UI**：组件挂载/列表刷新时对条目调用 `mcp_oauth_status` 填充 `oauthStatus` | 低：只新增调用，不改命令 |
| U-03 | 未使用导出 | Low | backendContract.ts L13 | `export type CapabilityLayer = "product" \| "bridge" \| "deep"` | Grep 全仓无 import | 无 | 死代码 | 删除 | 低 |
| U-04 | 未使用导出 | Low | collaboration.ts L568 | `export function deleteCollaborationRun(id: string): void` | Grep 全仓无 import（可能被 store 内联实现替代） | 无 | 死代码 | 删除 | 低 |
| U-05 | 未使用导出 | Low | library.ts L95 | `export function copyLibrarySkillRemote(...)` | Grep 全仓无 import | 无 | 死代码 | 删除 | 低 |
| U-06 | 未使用导出 | Low | rightPanelModes.ts L9 | `export const CORE_RIGHT_PANEL_MODES = {...}` | Grep 全仓无 import（可能被 registry 动态读取替代） | 无 | 死代码 | 删除或确认 registry 是否动态读取 | 低 |
| U-07 | 未使用导出 | Low | promptQueue.ts L101 | `export type PromptQueueState = Pick<AppState, PromptQueueKey>` | Grep 全仓无 import | 无 | 死代码 | 删除 | 低 |
| U-08 | 未使用导出 | Low | turnRuntime.ts L148 | `export type TurnRuntimeState = Pick<AppState, "running">` | Grep 全仓无 import | 无 | 死代码 | 删除 | 低 |

### 合理重复（不报为问题）

| 编号 | 位置 | 原因 |
|---|---|---|
| R-01 | reconnect.ts L38 `RECONNECT_DELAYS_MS=[1000,3000,6000,12000,20000]` vs connectionPool.ts L38-42 `CONNECT_RETRY_DELAYS_MS=[250,500,1000,2000,3000,5000]` + `BUDGET=60_000` | 断线重连（慢退避、可重启后端）vs 初始握手（快退避、总预算 60s）职责不同，有意设计 |
| R-02 | redaction.ts L28-37 vs remote_ssh.rs `sanitize_stderr` | 前端注释自述"a second line of defence, never a replacement for the Rust-side filter (NFR-005)"，有意的纵深防御 |
| R-03 | local_transport.rs vs remote_transport.rs relay 函数体 | 已共享 pump/frame 核心抽象，linger/governance Transport 枚举差异是后端解耦所需 |
| R-04 | bootstrap.rs L1017-1062 `backend_env_set/clear/present`、`backend_token_set/clear/present` | 命令层已调用 `check_credential_*` 辅助函数，符合"薄命令层"约束 |

---

## 三、Top 5 优先处理项

1. **D-01（High）**：合并 WebSocket URL 双重校验的公共判定。这是唯一会导致"保存放行但拨号拒绝"缺陷传播的问题。先做 D-03（transport 版改用 `LOOPBACK_HOSTS` 常量）和 D-02（抽 `sanitize_remote_token`），再做 D-01 抽公共判定。
2. **S-01 + S-02（High）**：抽 `useSettingsAction()` hook，封装 saving/error/logError 状态机。预计消除 60+ 行样板代码，覆盖 13+ 面板。先用 HooksSettings 和 McpSettings 做迁移样板。
3. **D-02 + D-03（Medium）**：纯提取/改一行，零风险，快速清理。
4. **U-03~U-08（Low）**：删除 6 个确认未使用的导出符号，零风险。
5. **S-04 + S-05（Medium）**：按需抽 `useConfirmDelete` / `useConnectionTest`，优先级低于 S-01+S-02。

---

## 四、建议重构顺序

1. **第一批（零风险清理）**：
   - D-03：remote_transport.rs L97 改用 `LOOPBACK_HOSTS.contains`
   - D-02：抽 `sanitize_remote_token` 公共函数
   - U-03~U-08：删除 6 个未使用导出符号
   - S-07：统一 `errorText` 命名，HooksSettings 改用 `errorText`

2. **第二批（样板抽取）**：
   - S-01+S-02：**已完成（2027-01-02）**——创建 `ui/src/settings/useSettingsAction.ts`，迁移 HooksSettings、AgentSettings
   - S-04：**已完成（2027-01-02）**——创建 `ui/src/settings/useConfirmDelete.ts`（默认 destructive、确认后才执行 action），迁移 12 个面板的删除确认：ModelSettings(4)、McpSettings(1)、BackendSettings(1)、RemoteWorkspaceSettings(1)、WorkflowSettings(1)、SkillSettings(1)、RecipeSettings(1)、ScheduleSettings(2)、ExtensionSettings(1)、AppSettings(1)、GlobalSkillLibrary(1)、LibraryProjection(1)、McpRegistrySettings(1)
   - S-05：**已完成（2027-01-02）**——创建 `ui/src/settings/useConnectionTest.ts`，两种形态：`useConnectionTest`（单目标）与 `useConnectionTestTable`（按 key 的表）。承载面板自有的结果载荷（泛型 `T`）与失败原文，迁移 ModelSettings、McpSettings、BackendSettings、RemoteWorkspaceSettings

3. **第三批（规则合并）**：**已完成（2027-01-02）**——
   - D-01：抽出 `ws_url_policy` 模块作为唯一判定源，profile 层与拨号层都消费它，各自保留文案分支；补双向守卫测试，断言两层对同一 URL 的结论一致
   - D-02：`sanitize_remote_token` 抽为共享函数，去掉 `acp_bridge.rs` 与 `remote_transport.rs` 的重复实现
   - D-03：拨号层的回环地址判定改用 `LOOPBACK_HOSTS` 常量，不再硬编码 `127.0.0.1 | localhost | ::1`

4. **待确认项**：
   - ~~U-01/U-02~~：**已闭环**——U-01 的 Rust 命令**有真实消费者**（`ui/src/mcp.ts` 的 `migrateLegacyMcpServers` 以命令字符串直接调用，见上表修正），只有 `backendAdmin.ts` 的 TS 封装是死代码；U-02 是 OAuth 状态查询未接入的功能缺口（保留命令、补接 UI）
   - S-03：确认"已保存"文案变体是否需要统一

---

## 五、需要补充的上下文

1. ~~**D-01 的行为漂移是真实缺陷还是有意分层？**~~：**已核实（2027-01-02）**——两处规则**当前行为一致**（profile 层与拨号层对同一 URL 给出相同的接受/拒绝结论），不是已分叉的 bug；风险是**规则双处维护**，改一处忘另一处就会产生「保存放行但拨号拒绝」。已修：抽出 `apps/desktop/src-tauri/src/ws_url_policy.rs` 作为唯一判定源，profile 层与拨号层都消费它（保留各自文案分支：中文用户文案 vs 内部英文），并加双向守卫测试 `the_editor_and_the_dialer_agree_on_every_websocket_url`（14 个 URL 用例，断言两层结论一致）。`port_or_known_default()` 补 443/80 的行为**两侧本就一致**，无需改动。
2. ~~**U-01/U-02 的产品意图**~~：**已核实闭环**——
   - **U-01 `mcp_secret_present`**：查询"指定 MCP 服务器的指定密钥字段是否已存密钥"。**2027-01-02 复核修正**：原结论「已被 `item.hasSecretValues` 字段取代，是前后端死代码，可删」**有误**——`ui/src/mcp.ts` 的 `migrateLegacyMcpServers` 在旧配置迁移时以 `call("mcp_secret_present", ...)` 直接调用该命令（不走 `backendAdmin.ts` 封装，故「Grep 全仓无 import」的判据漏判），用于判断已存密钥字段是否需要写入以免覆盖用户凭据。**结论改为：保留 Rust 命令，仅前端 TS 封装可删。**
   - **U-02 `mcp_oauth_status`**：查询 MCP 服务器 OAuth 令牌当前状态（未授权/已授权/需刷新/失败）。OAuth 登录全套流程命令（begin/complete/device/paste/signOut）组件全部接入，唯独状态查询未接——组件 `oauthStatus` state 只在登录成功后写入，重启后不恢复，**功能缺口，保留命令、补接 UI**。
3. **S-03 的文案变体**："已保存"6+ 种变体是产品有意（不同面板不同提示）还是历史遗留。需查 i18n.ts 对应 key 的设计。
4. ~~**S-05 的测试连接状态机**~~：**已核实并统一（2027-01-02）**——RemoteWorkspaceSettings 自写的 TestState union（`running`/`done{view}`/`failed{message}`）与 BackendSettings 的 TestState（多一个 `unconfirmed`）与 McpSettings 的 statuses Record（`checking`/`connected`/`missing`）确实是同一条状态机的不同投影：都是「idle → running → 终态」。已统一到 `useConnectionTestTable`，差异由 hook 的泛型载荷（`done{value}`）与 `skipped` 相位（对应原 `unconfirmed`：命令未确认就不探测）承载，面板只保留渲染。

---

## 六、与 shared.ts 规则相关的违规统计

项目实际无 `shared.ts` 文件，"shared"角色由按域拆分的共享模块承担（`storeHelpers.ts`、`redaction.ts`、`errors.ts`、`providerErrors.ts`、`mcp.ts`、`settings/schema.ts`）。

- **前端页面/组件层违规**：未发现明显应提升到共享模块却散落的拷贝。脱敏、错误映射、模型 ID 归一化均无第四处实现。
- **Rust 后端违规**：D-01 是唯一的"同一业务规则两处独立维护"问题；D-02/D-03 是具体实现层面的重复，已列入第一批清理。
- **settings 面板**：存储层（load/save）已收敛在 `createVersionedStorage`，问题在 React 组件层的 state 管理样板（S-01/S-02），不是存储层重复。

---

