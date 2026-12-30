# MCP 服务器专项审计报告（2026-12-30）

- 审计对象：`G:\Siduo` @ 分支 `fix/model-config-audit`，HEAD `89f02f2b`（含工作区未提交的模型配置修复，其中 `mcp_secrets.rs` / `McpSettings.tsx` 已有少量改动；行号以当前工作区为准）
- 审计范围：
  - Rust MCP 核心：`apps/desktop/src-tauri/src/mcp_registry.rs`、`mcp_secrets.rs`、`mcp_import.rs`、`mcp_oauth.rs`、`mcp_oauth_proxy.rs`、`siduo_mcp.rs`
  - Rust 集成点：`acp_bridge/credential_pipeline.rs`、`acp_bridge.rs`（凭据上下文构造）、`secrets.rs`（MCP 账户与读写）、`library.rs`（司舵 stub 投影）、`orchestration.rs`（消息/决策门/唤醒与校验）、`local_http.rs`、`main.rs`（命令注册）
  - 前端：`ui/src/mcp.ts`、`mcpAuth.ts`、`backendAdmin.ts`（MCP 封装）、`components/settings/McpSettings.tsx`、`McpRegistrySettings.tsx`、`acp/connection.ts`（`session/new|load|resume`）、`state/store.ts`、`state/runtime/reconnect.ts`（MCP 解析与线程 ID 传递）
  - 规格与测试：`docs/specs/multi-backend/`（FR-011/013/014/017/024/026/027/028/029/034/035）、`acp-session-resume`、`host-extensions`、`install-import-safety`、`ui/src/mcp*.test.ts`、`Mcp*Settings.test.tsx` 与 Rust 模块内测试
- 审计方式：静态只读精读 + 交叉调用链核对 + 对照 2026-12-28 完整审计与整改台账去重；**本轮未改动代码、未运行测试或构建**。

## 总体结论

**无 P0；P1 4 条，P2 12 条，P3 7 条。**

主干设计整体扎实：注册表/授权/待清理记录走 `persist.rs` 的锁、原子写、版本与大小上限；桥层凭据注入已绑定注册表条目目标（`validate_target` + `trusted_hash`，历史审计 B1/B3 已修）；OAuth PKCE/state/单飞刷新/写入回滚/失败持久化较完整；导入扫描做了路径 canonicalize、symlink 拒绝、工作区信任门禁与写前备份；司舵 MCP server 具备真实 `inputSchema`、`isError`、协议版本协商与线程/任务权限模型。

主要缺口集中在六类：

1. **会话恢复链路的司舵 MCP 调用者作用域丢失**：`session/load` / `session/resume` 没有传 `_meta.siduo.threadId`，注入的令牌 `thread_id = None`，而服务端把 `None` 当成“无限制/ coordinator”，既让线程工具失效，又放大了越权面。
2. **内置司舵 MCP 缺少供给与保留 ID 机制**：没有任何生产代码创建 `serverId = "siduo"` 的注册表条目，用户必须在表单里手工猜这个隐藏 ID，且任意自定义条目占用 `siduo` 就会成为内置服务的信任锚。
3. **OAuth 令牌与代理目标未绑定条目 URL/目标变化**：编辑 URL/关闭 OAuth 只撤销 grant，不清令牌、不作废代理目标；旧代理 URL 或新地址可能拿到当前令牌。
4. **旧 localStorage 路径与桥层强校验不一致**：关闭 `SharedLibrary` 后 `resolveMcpServers` 仍发送旧本地配置，而桥层无条件按注册表校验并拒绝未知条目，新建会话直接失败。
5. **导入/迁移的边界与原子性**：`~/.claude.json` 常超过 1 MiB 上限、单源失败拖垮全部；Move 改写 TOML 丢注释；跨来源重名会部分成功后再失败；迁移回滚副本仍以明文保留秘密。
6. **校验、兼容性与运维可达性**：HTTP 地址仅做前缀校验；`cwd` 是已保存但不生效的死字段；OAuth 发现不遵循按路径的 well-known 与 `resource` 参数；Rust 侧中文错误直出英文界面；待清理重试命令没有 UI/启动自动重试入口。

---

## 问题清单（按严重度）

### P1（4 条）

1. **P1 · `session/load` 与 `session/resume` 注入的司舵 MCP 令牌缺少线程作用域，`thread_id = None` 被当成全权限** — `ui/src/acp/connection.ts:677-712`、`ui/src/state/store.ts:4379`、`:4501-4508`、`ui/src/state/runtime/reconnect.ts:175`、`apps/desktop/src-tauri/src/acp_bridge/credential_pipeline.rs:135-149`、`apps/desktop/src-tauri/src/siduo_mcp.rs:251-287,1130-1146,1682-1693`
   - 现象：`newSession` 会带 `_meta.siduo.threadId`（`ui/src/acp/connection.ts:645-665`），但 `loadSession`/`resumeSession` 的签名与请求体都没有该字段；桥层 `inject_siduo_server` 只在 `params._meta.siduo.threadId` 存在且合法时写入 `thread_id: Some(..)`，否则 `injection_entry` 发放 `thread_id: None` 的绑定令牌（`credential_pipeline.rs:135-139`）。
   - 影响：
     - 重启/重连/打开已有会话后，`thread_list/thread_read/thread_send/thread_interrupt` 一律报“调用者令牌缺少线程作用域”（`visible_threads` 要求 `thread_id`，`siduo_mcp.rs:1085-1088`），司舵 MCP 协作能力降级。
     - 更严重的是 `tool_task_status` 把 `scope.thread_id == None` 视为 `authorized = true`（`siduo_mcp.rs:1682-1690`），可读取**任意任务**的 `task/dispatches/gates/messages`；`authorize_coordinator` 在任务 `parent_thread_id` 为 `None` 且 `scope.thread_id` 为 `None` 时判定为协调者（`siduo_mcp.rs:1141-1145`），可用于对顶层任务执行 `task_gate_create`/`task_gate_resolve`/`task_cancel`。违反 FR-013「调用者只能访问自身线程子树」与 AC-013/SC-009。
   - 修复：
     - `connection.ts` 的 `loadSession`/`resumeSession` 增加 `siduoThreadId` 参数并写入 `_meta.siduo.threadId`；`store.ts` / `reconnect.ts` 从线程绑定（`thread_store` 按 `acpSessionId` 反查）取值传入；已在桥层也可按 `params.sessionId` 在 `threads.json` 反查线程，不依赖渲染端自报。
     - 服务端 fail-closed：不再把 `thread_id: None` 当作通配；区分主票据（显式 `master: bool` 或独立 scope 类型）与绑定令牌，绑定令牌缺少线程作用域时拒绝所有任务/线程类工具，`task_status`/`authorize_coordinator` 的 `None` 分支改为仅主票据可用。
     - 补测试：`session/load`/`session/resume` 注入令牌的 `thread_id` 正确；`thread_id = None` 的绑定令牌无法读/取消他人顶层任务。

2. **P1 · 内置司舵 MCP 没有任何供给路径与保留 ID，正常流程无法授予** — `apps/desktop/src-tauri/src/siduo_mcp.rs:202-245,264-267`、`apps/desktop/src-tauri/src/mcp_registry.rs:896-903`、`apps/desktop/src-tauri/src/library.rs:1503-1520`、`ui/src/components/settings/McpRegistrySettings.tsx:58-76,674-795`
   - 现象：注入条件要求注册表存在 `server_id == "siduo"` 的条目且 grant 的 `trusted_hash` 与该条目一致（`expected_siduo_hash`，`siduo_mcp.rs:212-222`）；`grant_set` 又要求条目已存在（`mcp_registry.rs:897-903`）。但全仓生产代码没有任何地方创建这条内置条目——只有测试里手工 `upsert_entry`（`library.rs:1840`、`credential_pipeline.rs:249`、`siduo_mcp.rs:2232` 等）；`McpRegistrySettings` 只提供普通手工表单/导入，界面无「司舵 MCP」内置卡片或一键授权。
   - 影响：
     - 用户即使打开 `SiduoMcp` 功能开关，也无法从资产页授予内置服务，除非手工新建一条 `serverId` 恰为 `siduo`、命令/URL 随手填的假条目；填错 ID 时 grant 看似成功但注入静默不发生。
     - 反向风险：任何自定义服务器只要占用 `serverId = "siduo"`（`valid_id` 不保留该 ID），就会成为内置服务的信任锚；确认页展示的是这条伪条目的命令/URL，`trusted_hash` 指纹也覆盖的是假目标而非真实回环服务，破坏 FR-013「资产页显式授予并交付本机 MCP 条目」与确认语义。
   - 修复：
     - 新增内置条目供给（如迁移/启动时 `ensure_builtin_entries` 写入 `serverId = "siduo"`、`source = "builtin"`、不可编辑/不可删除且 `trusted_hash` 覆盖真实内置契约——回环服务标识、工具清单版本、`GUIDE_VERSION`）；在注册表 UI 顶部展示固定的「司舵 MCP 协作」行与一键 grant，确认文案说明注入的是 `127.0.0.1` 短期令牌条目。
     - `validate_entry` 拒绝非 builtin 来源占用保留 ID（如 `siduo`）；`upsert_entry` 保护 builtin 条目目标不可被改写。
     - 补测试：一键授予后可注入、撤销后不再注入、普通条目不能占用 `siduo`。

3. **P1 · OAuth 令牌与回环代理目标未绑定条目 URL，目标变更/撤销后仍可外发当前令牌** — `apps/desktop/src-tauri/src/mcp_registry.rs:366-377,399-417,812-870`、`apps/desktop/src-tauri/src/mcp_oauth_proxy.rs:56-73,111-154,156-195`、`apps/desktop/src-tauri/src/mcp_secrets.rs:264-318`
   - 现象：
     - `upsert_entry` 在 `url/transport/oauth` 变化时只撤销 grants（`mcp_registry.rs:408-417`），既不清 OAuth 令牌/客户端元数据，也不通知代理作废旧目标；OAuth 令牌账户只按 `(host_id, server_id)` 命名（`secrets.rs:323-324`）。
     - 本地 OAuth 条目的代理映射 `url_for(host, server, target_url)` 以随机 id 存入全局表，之后从不移除（只有 256 条上限时的最旧淘汰，`mcp_oauth_proxy.rs:128-137`）；代理收到请求只看路径随机 id，直接 `tokens.current(host, server)` 取**当前**令牌（`mcp_oauth_proxy.rs:63-72,171-179`），不校验条目是否仍存在、grant 是否仍有效、目标是否仍匹配。
     - 结果是三条泄漏/残留路径：① 编辑 URL 并重新授权后，旧会话仍持有旧代理 URL，代理会把新令牌发往**旧 URL**；② 编辑 URL 但未重新登录时，旧令牌仍有效，重新 grant 后会被转发到新主机（令牌的受众/资源已变）；③ 关闭 `oauth` 或撤销最后一个 grant 失败/重登录后，代理旧目标仍可能继续持有并使用新令牌。
   - 影响：OAuth bearer 令牌可能被发送给原本未获授权的第三方端点；FR-011/FR-034 的“令牌按授予注入、撤销即失效”边界被绕过。
   - 修复：
     - 目标变化（`url`/`transport`/`oauth`）时：先作废该 `(host, server)` 的全部代理目标（代理表增加 `remove_for(host, server)`），再清理 OAuth 令牌与客户端元数据（复用 `clear_entry_credentials`/待清理记录，失败可重试），将“需要重新登录”写回状态。
     - 令牌存储绑定目标指纹：写入时记录条目 `trusted_hash`（或规范化后的 token endpoint/resource URL）作为 `oauth` 元数据，`token_for_bridge` / 代理取令牌前校验与当前条目一致，不一致按需重新授权而非外发。
     - 代理按请求（或缓存短 TTL）校验条目存在 + 目标一致 + 至少一个 state=on 的 grant 仍覆盖；或至少在撤销/删除/编辑路径同步作废目标。
     - 补测试：改 URL 后旧代理 URL 返回 410/404 且不命中新令牌；改 URL 后旧令牌不被注入新主机；关闭/重开 oauth 清空旧令牌。

4. **P1 · 关闭 `SharedLibrary` 后旧本地 MCP 配置被桥层整体拒绝，导致新建会话失败** — `ui/src/state/store.ts:1784-1813`、`ui/src/mcp.ts:102-116`、`apps/desktop/src-tauri/src/acp_bridge/credential_pipeline.rs:191-227`、`apps/desktop/src-tauri/src/mcp_secrets.rs:185-214`、`apps/desktop/src-tauri/src/bootstrap.rs:315-331`
   - 现象：`resolveMcpServers` 在 `SharedLibrary` 关闭时对 bundled 走 `toAcpMcpServersForBackend`，直接发送 localStorage 旧列表（含真实 env/header 值，不在注册表）。但桥层的 `BridgeCredentialContext` 始终随运行时构造，`apply_bridge_credentials` 对每条 `session/new|load|resume` 无条件加载注册表/授权并对每个 `mcpServers[]` 调用 `resolve_server`；`resolve_server` 对注册表里找不到的名称直接返回“未授权的 MCP 条目：{name}”（`mcp_secrets.rs:197-203`），整条请求被拒。
   - 影响：只要用户关闭共享库开关并在旧本地列表里添加/保留条目（或注册表被清空/损坏后以空表启动），所有新建会话都会失败；开关语义与桥层 fail-closed 校验冲突。
   - 修复：
     - 明确单一事实源：`SharedLibrary` 关闭时要么仍统一走注册表（localStorage 仅作只读迁移源），要么桥层仅在 `SHARED_LIBRARY` 启用时执行注册表校验/改写（并在功能关闭时对旧条目做本地直通，但必须保持无秘密日志），二者选一并写进规格与测试。
     - 推荐方案：移除“双轨发送”路径，客户端始终从注册表构造 `${secret:...}` 引用；`SharedLibrary` 只控制编辑 UI/资产功能。
     - 补跨模块测试：关闭开关 + 仅 localStorage 有 MCP 配置时不阻断新会话；或明确迁移后不再以旧格式发送。

### P2（12 条）

5. **P2 · 修改条目删除 env/header 名称后，旧凭据成为永久孤儿；secret/OAuth 命令缺少 ID 与字段格式校验** — `apps/desktop/src-tauri/src/mcp_registry.rs:366-421`、`apps/desktop/src-tauri/src/secrets.rs:319-369`、`apps/desktop/src-tauri/src/mcp_registry.rs:1185-1206`、`apps/desktop/src-tauri/src/mcp_oauth.rs:1151-1214`
   - 现象：upsert 目标变化时只撤销 grant，不计算 `old.env_names/header_names` 与新的差集，被移除字段的凭据留在凭据管理器（删除条目才会清理）；之后同名重新加回会“复活”旧值。`mcp_secret_set/clear/present` 直接接受任意 `host_id/server_id/field`，不校验 `valid_id` 或 `env.`/`header.` 前缀；账户格式是点拼接，`field = "oauth.token"` 与 `mcp_oauth_account(host, server, "token")` 同名（`siduo.mcp.{host}.{server}.oauth.token`），可通过 secret 命令覆盖/清除 OAuth 令牌；`host_id` 含 `.` 时不同 host/server 组合也可撞账户。`mcp_oauth_status/refresh/sign_out/complete_paste` 不校验条目是否存在、ID 是否合法。
   - 修复：`upsert_entry` 对移除字段生成待清理记录（复用 `PendingCleanup`/`retry_pending_cleanups`，同时清理不再需要的 OAuth 字段）；所有 secret/OAuth 命令入口校验 ID 正则与 `^(env|header)\.` 前缀，OAuth 命令校验条目存在；账户命名改为长度前缀或转义编码避免点歧义（或至少校验并禁止 `.` 以外的边界组合）。
   - 补测试：删字段后凭据被清理/持久待清理；`mcp_secret_set("oauth.token")` 被拒；非法 ID/字段被拒。

6. **P2 · 旧配置迁移：明文秘密长期滞留 localStorage，且中途失败后重试会永久跳过未迁完的 secret** — `ui/src/mcp.ts:377-441`、`apps/desktop/src-tauri/src/mcp_registry.rs:310-321`
   - 现象：
     - 迁移成功后只写 `migrationStorage.save({ migrated: true })`，原始 `siduo.mcpServers`（含 env/header 明文值）原样保留，作为“回滚副本”长期存在 WebView 本地存储中，与 NFR-001「env 值/header 秘密不得进入 localStorage」及设置页“秘密只进系统凭据库”的承诺冲突；关闭 `SharedLibrary` 后 `McpSettings` 还会继续读写明文 localStorage。
     - 失败重试不可恢复：循环逐条 `mcp_registry_save` → `mcp_grant_set` → `mcp_secret_set`，任一调用抛错即中止且 `migrated` 标记为 false；重试时已存在的条目走 `if (existing)` 分支只补 grant 后 `continue`（`mcp.ts:396-407`），**不再补写该条目的 env/header 秘密**——若上次在存 secret 前失败，这些秘密永久漏迁。
     - `const registry` 只在循环前读一次，两个旧名称清洗成同一 `serverId`（如 `a b` 与 `a-b`）时第二个 `mcp_registry_save` 按同 `(host, server_id)` 覆盖第一个条目（`upsert_entry` 无重复 ID 拒绝），造成静默丢条目。
   - 修复：迁移改为 Rust 侧单命令或「每条目幂等」（存在也按名称比对 env/header 补齐 secret，且 secret 已存在可跳过/覆盖可控）；`serverId` 在全量去重后再保存；全部成功后将 localStorage 的 secret 值清空（仅保留名称/结构）或把回滚副本移到数据目录受控文件并在 UI 提示；失败错误逐条汇总而非中断。
   - 补测试：在 secret 写入失败后重放迁移能补齐值；清洗冲突 ID 不覆盖；迁移后 localStorage 不再含明文值。

7. **P2 · 原生配置导入扫描：1 MiB 上限对 `~/.claude.json` 过小，且单源失败拖垮全部来源** — `apps/desktop/src-tauri/src/mcp_import.rs:19,74-86,273-277,310-322,640-654`
   - 现象：`MAX_CONFIG_BYTES = persist::DEFAULT_MAX_BYTES = 1 MiB`。真实 `~/.claude.json` 含项目历史/统计，常见数 MB 以上；超限时 `scan_home_configs` 直接 `Err`，`mcp_import_scan` 整个失败，Codex 与工作区来源也拿不到结果。任一来源 JSON/TOML 损坏或非 UTF-8 同样中止全部扫描；`scan_home_configs` 先 claude 后 codex，claude 报错即短路。
   - 修复：扫描聚合各来源结果与错误（返回 `{candidates, warnings}`），单源失败只跳过并提示；对已知巨型配置提高读取上限（如 16 MiB，流式/按 key 提取更佳）或只解析顶层 `mcpServers`；超限/损坏错误附带来源路径并继续其余来源。
   - 补测试：claude 超限/损坏时仍返回 codex 与工作区候选并带警告。

8. **P2 · Move 导入会重写整个原生配置文件（TOML 丢注释/顺序），批量应用非事务性且重名必然半途失败** — `apps/desktop/src-tauri/src/mcp_import.rs:383-410,551-619,324-335`、`apps/desktop/src-tauri/src/mcp_registry.rs:379-421`
   - 现象：
     - `remove_toml_server` 把整个 `config.toml` 解析为 `toml::Value` 再 `to_string_pretty`，注释、空行、键顺序全部丢失；`remove_json_server` 同样重排/重格式化整个文件（serde_json 默认 BTreeMap 键排序）。
     - 批量导入逐个 `upsert_entry` 并逐个从原文件删除；若第二个候选因同 host 同名冲突（不同来源都叫 `github`，`seen` 只按 `(origin, name)` 去重，`upsert_entry` 在第一个成功后拒绝第二个同名）或删文件失败，则第一个已导入/已从原文件移除、后续未处理，整体返回 Err 且无回执，重试又会因同名冲突卡死。`unique_id` 基于加锁前的注册表快照，并发导入/编辑可能生成相同 `server_id`，随后 `upsert_entry` 直接覆盖已有条目（同 key 替换，不拒绝）。
     - 二次 `remove_*` 失败（条目已 upsert）没有补偿，原生配置与注册表状态不一致。
   - 修复：Move 用注释保留型编辑（TOML 用 `toml_edit`；JSON 可只做最小文本区间删除或至少保留键顺序/格式）；应用前先做全量预校验（跨来源同名、ID 唯一、origin 合法、目标可写）并锁定一次性完成，或按条目返回结构化成功/失败清单；发现同名冲突时提供“重命名/跳过/覆盖确认”而不是硬失败；`upsert_entry` 增加 insert-only 导入变体或冲突检测，防止静默覆盖。
   - 补测试：带注释的 Codex 配置 Move 后注释保留；同名跨来源批量导入返回明确结果且不半途污染；并发/已存在 ID 不覆盖。

9. **P2 · 条目校验偏弱：HTTP 明文非回环、URL 未解析、名称控制字符与 args/cwd 无上限** — `apps/desktop/src-tauri/src/mcp_registry.rs:212-268`、`apps/desktop/src-tauri/src/mcp_secrets.rs:86-179`、`apps/desktop/src-tauri/src/mcp_oauth.rs:289-298`
   - 现象：`validate_entry` 对 http 只检查 `starts_with("http://") || starts_with("https://")`：允许非回环 `http://`（env/header 秘密与 OAuth 后的数据将明文出网）、`https://user:pass@host` 形态、含控制字符/空白的地址；不要求主机存在。名称只限长度不拒绝控制字符/换行（可污染确认页与列表）；stdio `args` 数量/单项长度、`cwd` 长度/控制字符均无上限（仅受 1 MiB 文件上限兜底，超限后保存报错且原因不直观）；`oauth`/`status`/`source` 任意字符串直接接受。
   - 修复：用 `url::Url` 解析：非回环强制 `https`（明文回环需显式确认），拒绝 userinfo 与异常 scheme/端口；名称/`cwd`/`args` 禁止控制字符并设数量/长度上限；`status`/`source` 用枚举；`source` 的 `imported:` 前缀规范化。
   - 补测试：`http://example.com`、userinfo、换行 URL/名称、超长 args 被拒；回环 http 行为明确。

10. **P2 · 注册表 `cwd` 是死字段：可编辑、参与信任哈希，但从不进入后端配置** — `apps/desktop/src-tauri/src/mcp_registry.rs:42-43,273-307`、`ui/src/components/settings/McpRegistrySettings.tsx:734-742`、`ui/src/mcp.ts:296-340`、`apps/desktop/src-tauri/src/mcp_secrets.rs:153-162`、`ui/node_modules/@agentclientprotocol/sdk/dist/v1/schema/types.gen.d.ts:4292-4308`
    - 现象：ACP `McpServerStdio` 类型没有 `cwd` 字段，`toAcpMcpServersForGrant` 也不输出它（`mcp.ts:321-338`）；桥层只校验“请求若显式带 cwd 则等于条目”（注释亦承认正常请求不带），最终后端总是以默认目录启动。从 Claude/Codex 导入或用户手填的工作目录被静默忽略，而 UI 表单继续把它当可配置项展示，`trusted_hash` 还把它算入目标指纹。
    - 修复：短期：UI 标注“当前版本 ACP 不支持工作目录，已忽略”或移除输入并把 `cwd` 从哈希/校验中排除；中期：在启动命令侧通过后端支持的机制（包装命令注入 `cwd`/shell `cd`、或推动 goose 侧支持）落地，否则导入时明确提示丢失。
    - 补测试：含 `cwd` 的导入条目在会话请求中的实际行为；UI 不再显示无效字段。

11. **P2 · OAuth 协议兼容面偏窄，且 http 回环授权端点必然被浏览器启动拦截** — `apps/desktop/src-tauri/src/mcp_oauth.rs:289-298,300-320,346-414,416-468,679-706`
    - 现象：
      - `discover_metadata` 只请求 `{origin}/.well-known/oauth-protected-resource`，忽略服务器 URL 路径；按 MCP 2025-06-18（RFC 9728 路径插入规则）需尝试 `{origin}/.well-known/oauth-protected-resource{path}`，否则挂在子路径（如 `https://host/mcp`）且不提供根级元数据的服务器全部发现失败。授权/令牌请求也不带 RFC 8707 `resource` 参数，部分服务端会拒绝无 audience 的令牌。
      - `valid_endpoint` 允许 `http://127.0.0.1|localhost|[::1]`，但 `open_browser` 仅允许 `https`（`mcp_oauth.rs:684-687`）。因此 http 回环授权服务器能通过校验、存储 client 元数据并创建 pending flow，最后在打开浏览器时报错“只允许打开 HTTPS 授权地址”，流程不可用且遗留状态。
      - IPv6 字面量在 `discover_metadata` 用 `format!("{}://{}", scheme, host_str)` 拼 origin，`host_str` 对 `[::1]` 返回 `::1`，得到非法 `http://::1:port`，发现必然失败。
      - 不支持无动态客户端注册（DCR）的服务端手工填 `client_id/client_secret`（`register_client` 直接报错），也没有设备码流程；不少托管 MCP（如要求预注册 OAuth App 的服务）无法接入。
    - 修复：实现按路径的 well-known 尝试顺序与回退；授权 URL 与令牌/刷新请求加入 `resource`；统一 http 回环端点策略（要么 `open_browser` 允许回环 http，要么 `valid_endpoint` 拒绝它并提前在 `begin` 报错）；IPv6 origin 用 `Url` 重建；增加手动客户端凭据配置项（存入凭据管理器，与 DCR 互斥），并把设备码作为后续兼容项。
    - 补测试：路径化 metadata mock 服务器；`resource` 参数断言；http 回环端点行为一致；IPv6 URL 发现。

12. **P2 · OAuth 流程生命周期与并发边界：重试覆盖旧客户端元数据、旧 secret 残留、首次回环连接即终止、并发完成竞态** — `apps/desktop/src-tauri/src/mcp_oauth.rs:643-677,729-792,794-837,857-881`
    - 现象：
      - `mcp_oauth_begin` 在 `open_browser` 之前就将 `client_id/client_secret/token_endpoint/revocation_endpoint` 写入长期凭据（`mcp_oauth.rs:755-767`）。对已登录服务器重新发起授权（例如想换账号）但最终未完成时，旧的 access/refresh token 仍在，却已配对新 client 元数据，后续刷新会用旧 refresh + 新 client 被拒；用户失去本来可用的会话。`client_secret` 仅在 Some 时写入，新注册返回 None 时旧 client_secret 保留并会在刷新时被用于 basic auth。
      - 同一 `(host, server)` 可同时存在多个 pending flow（不同 state），谁先完成都会写令牌与元数据，后完成者可能用旧 client 覆盖；`mcp_oauth_complete_paste` 无 in-flight 锁，同一 state 并发提交可同时换码（一个失败/双写）。
      - `accept_loopback` 接受**任意第一个**到达的连接（浏览器 favicon、误访问、本机其他进程探测均可），随后立即返回并关闭监听，把非回调请求判为失败，整次登录只能重来；且 `complete_loopback` 取走 listener 后若用户先粘贴成功，阻塞线程仍持有端口最长 120 秒，浏览器后续的回调页面还会显示“授权完成”但实际被拒绝。
      - UI 侧 `startOAuth` 未置 busy，可双击并发启动；`completeLoopback` 失败/超时后 `finally` 清掉 `oauthPending`，粘贴回退入口随之消失（`McpRegistrySettings.tsx:318-349`）。
    - 修复：begin 先保存在内存 pending（含旧元数据备份），只在换码成功时原子替换存储，并清理“新注册无 secret”的旧值；同一服务器只允许一个活动 flow（新 flow 取消旧 flow 或拒绝）；`finish_flow` 对 state 做单次消费（先取出/标记再换码，失败回滚标记以便重试）；loopback 只接受带合法 `?code&state` 或 `?error` 的回调请求，其他连接回复后继续等待；粘贴成功后主动关闭 listener；UI 增加 pending 状态、取消按钮与超时后的显式重试/粘贴入口。
    - 补测试：失败重试后旧 token 刷新仍可用；并发 paste 只换码一次；非回调首连接不终止等待；新注册无 secret 清除旧值。

13. **P2 · 远端 host 与工作区级授权在 UI 不可达** — `ui/src/components/settings/McpRegistrySettings.tsx:38,58-76,267-303,505-510`、`apps/desktop/src-tauri/src/mcp_import.rs:337-359`、`apps/desktop/src-tauri/src/mcp_secrets.rs:48-71`、`ui/src/backendAdmin.ts:215-231`
    - 现象：注册表规格要求每 host（本机或远端 profile）一份，但 UI `hosts` 只由 `local` 加已有条目的 `hostId` 组成，新条目 `hostId` 只能取当前下拉值，因此远端 host 条目永远无法从界面创建（只可能随团队资产包进入）；`credentialDelivery` 前端封装虽有字段但从未传入（仅 legacy 迁移传 null），而桥层对非 `local` host 的任一 `${secret:...}` / OAuth 注入都要求对应 grant 含 `credentialDelivery` 且 scope 覆盖字段（`mcp_secrets.rs:48-71`），所以远端条目只要带凭据在会话建立时必被拒绝且无确认入口。工作区级 grant（`grant_set(workspace_id=Some(..))`）后端支持，但 UI 的 `hasGrant` 只看无 workspace 的 grant，`setMcpGrant/clearMcpGrant` 从不带 `workspaceId`；`workspace override` 输入为自由文本（placeholder `C:\work`），不按实际工作区规范化（`store.ts` 的 workspaceId 与用户大小写/斜杠写法不一致时永远不命中）；仅配置 `enabled=true` 的 override 不会产生授权，按钮“在此工作区启用”具有误导性。
    - 修复：host 下拉改为来自后端 profile 列表（含远端），明确区分“远程 host 的注册表”概念；授权确认页增加“允许向该远端 host 投递哪些凭据字段”的二次确认并传入 `credentialDelivery`；补齐工作区级 grant 管理与当前工作区选择器，override 路径做规范化/选择而不是自由文本；只有存在该服务器（或其工作区 grant）时才提供“启用”overlay。
    - 补测试：远端条目带秘密的确认/拒绝路径；工作区 grant 切换；override 与实际 workspaceId 一致性。

14. **P2 · Rust 侧 MCP 错误全部为中文硬编码，英文界面直接暴露中文与 serde 原文** — `apps/desktop/src-tauri/src/mcp_registry.rs:214-266,395-397,902,970,1119`、`mcp_secrets.rs:73-75,195-212,231-234,269-275,346,386`、`mcp_import.rs:445-515,560-587,647`、`mcp_oauth.rs:235-262,736-738,801`、`mcp_oauth_proxy.rs:80,114`、`siduo_mcp.rs:305-310,1024,1140,1210-1380`、`ui/src/errors.ts:40-62`
    - 现象：违反 CLAUDE.md「不要在 Rust 里拼用户可见文案」；`errorMessage` 对非特判错误原样返回 `error.message`，英文模式下用户看到“MCP 服务器 id 不合法”“未授权的 MCP 条目：x”“工作区未受信任，不能导入”等中文；serde 反序列化失败（`mcp_registry_save` 参数缺字段/类型错）也以英文原文露出。`McpRegistrySettings` 直接把 `errorMessage` 渲染到 `role=alert`（`McpRegistrySettings.tsx:574-578`）。
    - 修复：MCP 域命令返回结构化错误码 + 参数（如 `{ code: "mcp_unauthorized_entry", params: { name } }`），复用/扩展既有错误归类机制并在 UI 用 `t()` 映射中英文；至少在 `errors.ts` 为高频 MCP 错误做模式归类兜底；补 i18n 测试与未知错误回退。
    - 补测试：英文语言下各主要失败分支展示英文文案。

15. **P2 · 待清理重试（FR-034）没有 UI 或启动自动重试入口，失败记录只能静默滞留** — `apps/desktop/src-tauri/src/mcp_registry.rs:1176-1183,796-805,862-864`、`ui/src/backendAdmin.ts:180-294`
    - 现象：删除/撤销授权失败时错误提示“可重试”，待清理记录落盘到 `mcp_pending_cleanups.json`，但 `backendAdmin.ts` 没有 `mcp_pending_cleanup_retry` 封装，页面无入口，启动时也不自动重试；用户找不到任何“重试”操作，凭据残留只能等下次删除同条目（或永远不会）触发。
    - 修复：应用启动/进入 MCP 设置时自动调用一次重试（幂等、低优先后台）；设置页读取待清理状态并显示“存在 N 项凭据待清理，重试”按钮与失败原因（不含秘密）；把 `mcp_pending_cleanup_retry` 加进 `backendAdmin.ts` 并补组件测试。
    - 补测试：一次失败后重启自动清理；部分失败保留并展示。

16. **P2 · 司舵 MCP 工具面输入边界：保留 messageId 前缀可压制完成唤醒、决策门文本无上限、permissionMode 枚举未校验** — `apps/desktop/src-tauri/src/siduo_mcp.rs:1050-1057,1234-1242,1553-1587,1590-1650`、`apps/desktop/src-tauri/src/orchestration.rs:1054-1066,1078-1085,1404-1424`
    - 现象：
      - `task_ask`/`thread_send` 的 `messageId` 只做 `valid_id` 检查，而系统生成的唤醒 id 为 `wake-{taskId}-{dispatchId}`、`answer-{messageId}`、`gate-answer-{gateId}`、`interrupt-{...}`。worker 可用同名 `messageId` 先写入一条普通消息，`complete_dispatch_with_wake` 发现同 id 已存在时直接把该普通消息当唤醒返回（`orchestration.rs:1042-1057`），不生成完成唤醒，父线程收不到结果通知（同理可抢占 answer/gate 唤醒）。
      - `create_gate` 的 `question` 与 `options[]`、`resolve_gate` 的 `answer` 均无长度/数量上限（schema 未限制），`record_message.body` 只有 2000 字符上限但 ask body 已截断；单个超大 gate 可把 `orchestration.json` 推向 1 MiB 上限，之后所有编排写入失败。
      - `permission_rank` 将未知模式一律视为 rank 3；`permissionMode` 虽在 schema 枚举中列出，但 handler 不校验枚举。父线程若本身 rank 3（如 `full-access`），子线程可写入任意未知模式字符串（`thread_store::validate_thread` 也不校验 permission_mode）。
    - 修复：保留前缀（`wake-`/`answer-`/`gate-answer-`/`interrupt-`）在用户提交的 messageId 中拒绝，或系统消息使用不可碰撞命名空间（如带随机后缀/内部 `origin` 字段）；为 gate `question/answer/options` 设长度、项数与总字节上限（与 tool schema 同步）；`permissionMode` 改为显式枚举匹配并拒绝未知值。
    - 补测试：预占 wake id 后 worker_done 仍生成真实唤醒；超长 gate 文本被拒；未知 permissionMode 被拒。

### P3（7 条）

17. **P3 · 调用者令牌过期条目从不主动清理；司舵 MCP server 连接线程无上限** — `apps/desktop/src-tauri/src/siduo_mcp.rs:100-137,152-189,846-861`
    - 现象：`CallerTokens` 只在同一令牌被再次提交校验时移除过期项；每次 `session/new|load|resume` 注入都签发新令牌，长生命周期进程（大量重连/扇出/恢复）map 持续增长且无容量上限。server accept 循环为每个连接 `thread::spawn`，仅 5 秒读超时，无最大并发/总连接限制，本机任意进程可打开大量连接造成线程耗尽。
    - 修复：`issue_bound`/`validate` 时顺带 `retain(|_, e| e.expires_at > now)` 并设最大令牌数；accept 端加并发计数上限与短超时拒绝（参考 `mcp_oauth_proxy` 的 `MAX_CONNECTIONS`/`ConnectionSlot`），或改为固定线程池。
    - 补测试：过期令牌被回收；超过连接上限被拒绝且不泄漏计数。

18. **P3 · `ServiceContext.parent_busy/requires_human` 在生产恒为 false，`task_ask` 的 UI 卡片分支是死路径；请求内重复读策略文件；同步等待 20ms 轮询磁盘** — `apps/desktop/src-tauri/src/siduo_mcp.rs:994-1013,1177,1381-1439,1582-1586,814-818`
    - 现象：只有测试会设置这两个字段（`:3729`），生产 `ServiceContext::new` 永远写 false，`task_ask` 的返回 `delivery` 永远是 `parent_thread`（即使父线程已删除/忙碌），与 FR-014“父线程不活跃或策略要求人工时 UI 待答卡片”的响应语义不一致（UI 实际靠轮询 orchestration 列表渲染卡片，故功能未断但字段失真、分支死代码）。`serve_connection` 每请求先 `load_delegate_targets` 读一次策略，`ServiceContext::new` 又读一次；`delegate_task` sync 模式每 20ms 重新读 `orchestration.json` 最长 30 秒（约 1500 次解析+磁盘读取），并占用 HTTP 处理线程。
    - 修复：`task_ask` 按父线程是否存在/活跃（已在 `delivery_mode` 中查线程存在性）返回真实 delivery 或移除该字段统一由 UI 决策；`ServiceContext::new` 单次加载 policy 同时得到 targets 与 limits；sync 等待改为 `orchestration://changed` 事件/条件变量或 200–500ms 退避，并考虑异步化。
    - 补测试：父线程不存在时 task_ask 返回 ui_card 语义；单次请求只读一次策略文件（可注入计数）。

19. **P3 · UI 注册表加载性能与操作安全细节** — `ui/src/components/settings/McpRegistrySettings.tsx:188-247,253-265,318-380,848-859,1006-1051,1070-1099`
    - 现象：
      - `refreshPresence` 对每个条目每个 env/header 逐个 `invoke("mcp_secret_present")`（每次读 Windows 凭据库），`load` 又对每个 OAuth 条目逐个 `mcp_oauth_status`（多次读凭据库）；每次保存/授权/删除/清密钥都会 `load()` 全量重查，条目多时明显卡顿，且无取消/竞态保护。
      - 删除条目按钮单击即执行（无确认对话框，不同于旧 `McpSettings` 的 `confirmDialog`），会同时不可逆清空该条目所有秘密与 OAuth 令牌。
      - OAuth 登录按钮无 busy 防抖与“取消登录”，`startOAuth` 的 `finally` 在回环超时后清空 pending，粘贴回调输入框随之消失；等待最多 120 秒期间页面无进度/取消。
      - 表单编辑无未保存改动提示，切换编辑对象直接丢弃草稿。
    - 修复：新增批量命令 `mcp_secrets_presence(host_id, server_id)` / 一次性 `mcp_registry_overview` 在 Rust 侧批量查询并缓存；删除加确认（说明将清除凭据与撤销所有授权）；OAuth 启动置 busy、提供取消（作废 pending state/关闭 listener），超时后保留粘贴入口；dirty 检测。
    - 补测试：删除需确认；OAuth 超时后仍可粘贴；批量 presence 调用次数断言。

20. **P3 · `delegate_task` 默认子线程 ID 可能超过 64 字符上限** — `apps/desktop/src-tauri/src/siduo_mcp.rs:47-62,337-344,1260-1261`、`apps/desktop/src-tauri/src/thread_store.rs:101-110`
    - 现象：schema 中 `taskId` 允许 1–128 字符，默认 `childThreadId = "{task_id}-child"`；`thread_store::validate_thread` 要求 thread id ≤64。taskId 超过 58 字符时未显式传 `childThreadId` 的委派必然报“线程 id … 长度 1–64”，错误信息也不指向是默认生成冲突。
    - 修复：默认 ID 截断/哈希到 ≤64（保持确定性且可读），或在 schema 里把 taskId 上界收紧；报错包含默认 childThreadId 值。
    - 补测试：128 字符 taskId 默认委派成功。

21. **P3 · 旧版 `McpSettings` 在共享库开启后仍展示旧列表且不可编辑；导出/导入文案与行为细节** — `ui/src/components/settings/McpSettings.tsx:53-63,252-305,496-505`
    - 现象：共享库开启时 `update()` 拦截并提示“请在上方共享库中管理”，但下方旧列表/按钮仍显示、删除确认后实际不生效；`headers:` / `env:` 为写死英文字面量未走 `t()`；旧列表的删除/编辑按钮点击只弹提示不改变列表，界面状态与提示容易误解。`testConnection` 实际调用当前会话的全量 `listTools` 并按 extension 前缀匹配，与具体待测服务器的配置无关（只对已在当前会话生效的旧条目有意义、且必须有活动会话）。
    - 修复：共享库开启时折叠/隐藏旧本地列表（改为只读的迁移来源提示），仅保留迁移按钮；文案全部走 `t()`；“测试连接”改到注册表条目维度或改名说明其基于当前会话工具列表。
    - 补测试：共享库开启时旧表单不可操作且 UI 不产生误导性成功提示。

22. **P3 · 导入兼容性细节：legacy SSE 被静默当作 Streamable HTTP；`disabled`/`enabled` 与变量插值未识别** — `apps/desktop/src-tauri/src/mcp_import.rs:116-166,216-269`、`ui/src/mcp.ts:160-227`
    - 现象：Claude/Cursor 配置中 `type: "sse"` 或仅以 url 区分的旧式 SSE 服务被映射成 `http`，而当前 ACP/registry 只支持 `stdio|http`（没有 SSE 传输实现），导入后无法工作且无警告；原生配置中的 `disabled` 字段（Claude Desktop 风格）未转为停用状态；`${env:VAR}` 等占位符按字面导入，可能把占位符当作命令参数/URL 保存并展示。
    - 修复：扫描阶段识别 `sse`/未知传输并标记“不支持/跳过”或在 UI 提示；读取 `disabled: true` 生成 `status`/禁用标记；对 `${env:…}` 等变量做检测与提示（不执行展开）。
    - 补测试：`type: "sse"` 候选带不可用标记；`disabled: true` 不随批量启用导入。

23. **P3 · 诊断只做 TCP 连通性探测，不验证 MCP 握手/鉴权** — `apps/desktop/src-tauri/src/mcp_registry.rs:980-1048`
    - 现象：`mcp_http_reachable` 只是 `TcpStream::connect_timeout`（800ms/地址）；端口占用或任意 HTTP 服务都判 “ok”，而进程/网络可用但路径错误、TLS/证书失败、需要登录的服务器会被标成正常；`stdio` 状态只检查命令存在与 secret 存在，不检查可执行文件能否启动/参数是否有效（与状态枚举 `startup-error` 语义不符）。
    - 修复：HTTP 增加可选的最小 `initialize` 探测（带短超时、不携带凭据或带当前令牌，按 `oauth_needs_sign_in` 区分 401/403 为 `needs-sign-in`）；stdio 做受控的版本探测（沿用 `backend::probe_dependency` 超时与不执行任意参数的约束），诊断失败原因写入结构化字段而非仅 status 枚举。
    - 补测试：401 判 needs-sign-in、握手失败判 unreachable/startup-error（使用本地 mock）。

---

## 进一步优化改进建议

1. **把 MCP 域收拢成清晰的两层边界**：`mcp_registry`（条目/授权/待清理的纯状态机）与 `mcp_runtime`（凭据解析、OAuth、代理、诊断的运行时服务）。当前 `siduo_mcp.rs` 单文件 4396 行，混了 HTTP server、协议分发、参数服务与测试，建议拆出协议层（`siduo_mcp/http.rs`、`rpc.rs`）、服务层（`tools/*.rs`）与内置条目供给；同时给 builtin 条目一个独立类型/来源枚举，避免“用普通条目承载内置服务”。
2. **统一目标指纹与凭据绑定模型**：所有秘密/令牌（env/header/OAuth）都绑定到条目 `trusted_hash`（或 `(host, server_id, target_hash, field)`），任何读取/注入/代理请求都校验目标未变；条目编辑的统一收口函数负责「撤销 grant → 记录需重新确认字段 → 清理被移除字段凭据 → 作废 OAuth/代理目标 → 持久待清理」。这是本次 P1-3 与 P2-5 的根治方案，也能顺手消除 OAuth 令牌与 secret 账户的点分隔歧义（改用规范化/转义账户名）。
3. **导入/迁移做成一等公民的“计划-执行-回执”**：扫描返回每来源 warnings；应用前生成完整计划（冲突、ID 重分配、将被删除的原生条目、将丢失的 secret）并逐项状态返回；Move 使用保留注释的编辑器；迁移补齐 secret 并按条目幂等，成功后清除 localStorage 中的明文值（保留无秘密的回滚结构或把备份移到受控目录）。
4. **OAuth 兼容面补齐**：RFC 9728 路径化 metadata、RFC 8707 `resource`、无 DCR 时的手工 client 凭据（`client_id`/`client_secret`/`authorization_endpoint`/`token_endpoint` 可在 UI 提供并写入凭据管理器）、移动端/无浏览器场景的设备码回退；提供可替换的 `reqwest::Client`/传输注入以便在 Rust 测试中 mock discovery/换码/刷新全流程。
5. **系统化配置健康检查**：启动时跑一次轻量巡检：悬空 grant（条目已删）、缺失条目的待清理记录、凭据孤儿（条目字段已移除）、builtin 条目缺失/被占用、待清理记录非空，结果展示在 MCP 设置页顶部并提供一键修复/重试。把 `mcp_pending_cleanup_retry` 接入启动流程与 UI。
6. **一次性查询与缓存**：Rust 侧提供 `mcp_registry_overview`（条目+授权的 `hasSecret` 布尔+OAuth 状态合并，一次返回，内部可并行/缓存 keyring 查询）；前端不再逐字段 invoke。代理路径缓存 access token（按 `expires_at - skew` 内存缓存，刷新/登出失效），避免每个 MCP HTTP 请求 3 次 Windows Credential Manager 读取；`load_delegate_targets` 与 `ServiceContext` 合并为一次 policy 读取。
7. **会话与线程身份的权威来源只在 Rust**：桥层从 `thread_store` 按 `sessionId` 绑定查线程，而不是只信任客户端 `_meta.siduo.threadId`；`session/load|resume` 也必须解析并写入；同时把 `CallerScope` 改为带 `CallerKind::Master | Bound { thread_id: String }` 的枚举，类型层面消灭 `Option` 通配语义。这能同时解决 P1-1、P3-17 的权限与泄漏问题。
8. **前端信息架构整理**：共享库开启后旧 localStorage 区块收成只读迁移来源；内置司舵 MCP 作为固定卡片置顶（一键授予、显示指南版本与工具列表、注入目标说明）；工作区 override 使用当前工作区/目录选择并说明“缺省继承 grant、仅覆盖启用/停用”；授权确认框统一展示 transport/command/args/url/env/header/cwd/oauth 与密钥投递范围（远端 host 的场景必须显示“将向该 host 发送哪些凭据”）。
9. **协议与可观测性**：为 `initialize` 返回简短 `instructions`（指向 `siduo_guide`）；诊断/日志记录结构化原因（不记秘密）；考虑为长时间 `delegate_task sync` 增加 `task_status` 轮询建议与实时进度（避免 30 秒阻塞模型回合）或把 sync 上限降到更短；为 keyring 失败、代理 401 刷新失败、清理失败加一致的 UI 通知与诊断包条目。
10. **测试矩阵补强**：
    - Rust：`session/load|resume` 注入令牌线程作用域与 `None` 拒绝；OAuth 改 URL/关闭/删除后代理与令牌失效；内置司舵条目一键授予/注入/撤销、保留 ID 冲突；`SharedLibrary` 关闭的旧配置路径；导入超限/损坏多来源聚合、同名跨来源、TOML 注释保留、并发 ID；迁移失败重放补 secret 与明文清除；`mcp_secret_set` 非法字段/账户碰撞；OAuth 路径化 discovery、`resource`、并发 paste、非回调首连接；保留 messageId 前缀；gate 长度上限；过期调用者令牌回收与连接上限。
    - UI：批量 presence 调用、删除确认、OAuth 超时后粘贴与取消、共享库关闭/开启的旧列表只读、远端 host 凭据投递确认、工作区 grant/override、英文错误文案。
    - e2e：开启 `SiduoMcp` → 资产页授予内置服务 → 会话打出 `siduo_guide` 工具 → 重启/重开会话后工具仍带正确线程作用域；自定义 MCP 导入（复制/移动）完整链路。
11. **安全细节**：`get_mcp_secret` 读取后尽快 `zeroize` 中间字符串（凭据管理器 API 仍会分配）；限制 `mcp_secret_set` 仅能写条目已声明字段（按 registry 校验 host/server/field 存在且字段属于该条目）；审查 `grant_set` 对 `credential_delivery.scopes` 的取值（仅允许条目字段或 `*` 且 UI 二次确认）；对 `mcp_import_apply` 的候选数量/总字节加限，避免一次 IPC 触发大量文件备份与写入。

---

## 审计范围外的确认与备注

- 本轮未运行 `cargo test` / `npm test` / 构建；行号来自当前工作区文件静态阅读，若其他并行改动移动代码请以符号名为准。
- 与 2026-12-28 完整审计台账对账：B1（凭据按目标绑定）、B3（resume 纳入桥白名单）、A1/A2/A5（答复回传、完成原子性、MCP 协议面）、D4（清理失败持久化、OAuth 单飞与 401 代理）等已修复项未重复列出；本报告聚焦当前仍存在的缺口，其中 P1-1 是 B3/A5 修复后遗留的 `threadId` 作用域接通问题。

---

## 修复进展（2026-12-30）

已修复全部 4 条 P1 并补测试：

1. **P1-1 会话恢复作用域**：`ui/src/acp/connection.ts` 的 `loadSession`/`resumeSession` 新增 `siduoThreadId` 并写入 `_meta.siduo.threadId`；`store.ts`（`loadSessionItems`、`openSession`）与 `reconnect.ts`（`ReconnectHost.threadIdFor`）传入线程 ID。Rust 侧 `siduo_mcp::injection_entry` 在缺少/非法线程作用域时拒绝注入，`validate_request` 拒绝无作用域的绑定令牌，`authorize_coordinator` 与 `tool_task_status` 的 `None` 分支收紧为仅 `master` 主票据作用域可用。测试：`siduo_injection_requires_thread_scope_and_unscoped_caller_is_denied`、`connection.test.ts` 的 load/resume meta 用例、`reconnect.test.ts` 断言第 4 参数。
2. **P1-2 内置司舵 MCP 供给与保留 ID**：新增 `siduo_mcp::builtin_siduo_entry` / `is_builtin_siduo_entry` 与 `mcp_registry::ensure_builtin_siduo_entry`；`mcp_registry_list` / `mcp_grants_list` / `mcp_registry_diagnose` / `mcp_grant_set` 自动补建 `local/siduo` 内置条目（幂等）。`validate_entry` 将 `siduo` 与 `source=builtin` 设为保留（仅规范内置条目可用），内置条目不可改写、不可删除；诊断固定为 `ok`。UI `McpRegistrySettings` 对内置条目展示「内置服务：由司舵注入（回环地址 + 短期令牌）」并隐藏编辑/删除/检查状态，保留授权开关；`ui/src/mcp.ts` 类型补充 `builtin` 来源。测试：`builtin_siduo_entry_is_provisioned_once_and_reserved`、`McpRegistrySettings.test.tsx` 内置条目用例；既有测试改用 `builtin_siduo_entry()`。
3. **P1-3 OAuth 令牌/代理目标绑定**：`mcp_registry::target_fingerprint` 绑定 `(hostId, serverId, transport, url)`；`mcp_oauth` 新增 `target_hash` 凭据种类（`TOKEN_KINDS` 8 项），授权码换码成功时通过 `store_tokens_with_target` 最后写入（失败回滚 token/refresh/expires_at），`token_for_bridge_for_target` / `refresh_for_target` 校验哈希；桥层 `credential_pipeline` 的 OAuth 解析改为带目标指纹查询。`upsert_entry` 检测到 `url/transport/oauth` 变化时撤销 grant 并按 FR-034 清理 OAuth 令牌（失败持久化待清理记录，可 `mcp_pending_cleanup_retry`），同时作废代理目标；`delete_registry_entry_with_cleanup` 与最后一条 grant 清除（`clear_grant_and_maybe_tokens`）也作废代理目标。`mcp_oauth_proxy::url_for` 增加 `target_hash` 参数且每个 `(host, server)` 只保留一个目标（URL/哈希变化或 `invalidate` 后旧代理 URL 立即失效），代理取令牌/刷新均传目标哈希。测试：`bridge_token_for_target_requires_matching_oauth_target_hash`、`store_tokens_with_target_binds_target_and_rolls_back_on_failure`、`editing_oauth_target_clears_tokens_and_persists_failed_cleanup`、`target_changes_replace_the_proxy_url_and_invalidate_drops_it`、`oauth_token_source_receives_the_target_hash`、`oauth_token_only_resolves_for_the_fingerprinted_target`。
4. **P1-4 关闭共享库时的旧本地 MCP 路径**：`apply_bridge_credentials` 在 `SHARED_LIBRARY` 关闭时不再执行注册表目标校验/凭据改写（旧 localStorage 列表原样透传，仅当独立的 `SiduoMcp` 开启且注册表可读时继续尝试司舵注入），避免旧配置导致 `session/new|load|resume` 被整体拒绝。测试：`legacy_local_mcp_servers_pass_through_when_shared_library_is_off`。

验证：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（1203 passed / 10 ignored）、`npm --prefix ui test -- --run`（2523 passed / 3 skipped）、`npm --prefix ui run build` 均通过。

---

## P2 修复进展（2026-12-30）

- **P2-5 凭据清理与校验**：`upsert_entry` 计算被移除的 env/header 字段并清理对应凭据（失败写入待清理记录可重试）；`secrets.rs` 改用带长度前缀的 v2 账户名（secret 与 OAuth 命名空间分离，旧账户读取兼容并在写入时迁移清理），`mcp_secret_*` 强制 `^[A-Za-z0-9._-]{1,64}$` 目标与 `env.`/`header.` 字段格式；`mcp_oauth_status/refresh/sign_out` 校验目标标识，status/refresh 还要求注册表条目存在。测试：`mcp_secret_targets_validate_ids_and_field_prefix`、`removing_secret_fields_clears_orphan_credentials_and_can_retry`。
- **P2-6 旧配置迁移**：`migrateLegacyMcpServers` 匹配既有条目时按名称并补齐缺失 secret（`mcp_secret_present` + set，可从中断恢复）；同 `serverId` 冲突生成 `-2` 后缀避免覆盖；全部成功后把 localStorage 回滚副本中的秘密值清空为 `""`。测试：`mcp.grants.test.ts` 新增续迁清理与同 ID 冲突用例。
- **P2-7 导入扫描**：配置读取上限提升到 16 MiB；新增 `ImportScanReport { candidates, warnings }`，按来源容错聚合（`~/.claude.json`、Codex、`.mcp.json`、`.cursor/mcp.json` 单个损坏/超限只产生 warning，不影响其它来源）；`mcp_import_scan` 返回该结构，UI 展示 warnings。测试：`import_scan_report_keeps_other_sources_and_accepts_large_claude_config`。
- **P2-8 导入应用**：`toml_edit` 替换 TOML 整文件重写（保留顶部注释/键顺序/其它表），新增 `mcp_registry::insert_entry` insert-only 防并发覆盖；导入写入前预校验同 host 名称冲突（含跨来源重复），Move 删除原配置失败时补偿删除刚插入条目。测试：`move_preserves_toml_comments_and_duplicate_names_fail_before_writes`。**残余**：JSON 原生配置仍经 `serde_json` 重排键顺序（语义不变）。
- **P2-9 条目校验**：HTTP 地址用 `url::Url` 解析，拒绝控制字符/空白、userinfo、非回环 `http://`，限制长度；名称拒绝控制字符；`cwd` ≤4096 且无控制字符；`command`/`args` 数量与长度上限；`status`/`source` 枚举校验。测试：`validate_entry_enforces_url_policy_names_and_field_bounds`。
- **P2-10 cwd 死字段**：设置页移除可编辑的 `cwd` 输入，改为提示“当前版本的后端不支持为 stdio MCP 指定工作目录，已保存的值会被忽略”（保留既有数据以免破坏历史哈希）。
- **P2-11 OAuth 兼容**：`open_browser` 放行 HTTPS 与本机回环 HTTP（`valid_endpoint` 同步支持 `[::1]`）；`discover_metadata` 按 `/.well-known/oauth-protected-resource/{path}` 到根路径回退并用 `Url` 构造 origin（修复 IPv6）；授权 URL、换码与刷新请求加入 RFC 8707 `resource`（凭据种类新增 `resource`）；`mcp_oauth_begin` 支持手动 `client_id/client_secret`（无 DCR 服务器可用），UI 增加可选客户端 ID/密钥输入。测试：`authorize_url_has_pkce_state_and_rejects_insecure_endpoints`、`browser_and_callback_rules_allow_safe_targets_only`、`discovery_uses_path_aware_protected_resource_metadata`。
- **P2-12 OAuth 生命周期**：begin 不再提前覆盖已存 client 元数据，仅在换码成功后与令牌一起写入（失败回滚并清除旧 client_secret）；同一服务器只保留一个 active flow；`finish_flow` 以 `in_exchange` 单次消费标记防止并发提交，回调解析/换码失败可重试；`accept_loopback` 仅接受 `/callback` 上带 `code`/`error` 的回调，忽略 favicon 等探测连接；UI 保持 pending 以便回环失败后继续粘贴回调，新增取消登录与登录防抖。测试：`accept_loopback_ignores_unrelated_probe_connections`。
- **P2-13 远端 host / 工作区授权**：桥层 `apply_bridge_credentials` 在 context 未指定 workspace 时取 `session/new|load|resume` 的 `params.cwd` 作为 workspace，使工作区 override 与工作区级 grant 真正生效（测试 `workspace_scoped_grants_and_overrides_follow_the_session_cwd`）；UI host 下拉加入 ssh/webSocket 远端 profile，远端条目授权需勾选凭据投递确认并传入 `credentialDelivery.scopes`，新增“使用当前工作区”、工作区授权后端选择/授予/撤销。
- **P2-14 错误本地化**：`ui/src/errors.ts` 新增 MCP 错误本地化映射（常见校验/授权/导入/OAuth 错误模板与精确匹配），中英文按当前语言展示；`errorMessage`/`errorText` 均经过映射。测试：`errors.test.ts` 新增英文 MCP 错误用例。**残余**：Rust 侧仍返回中文错误文本，尚未改为结构化错误码；未覆盖的长尾错误仍显示中文。
- **P2-15 待清理重试入口**：`backendAdmin.ts` 新增 `mcpPendingCleanupRetry`；设置页挂载时自动重试一次并显示剩余失败数量与“重试清理”按钮，成功后显示已清理提示。测试：`McpRegistrySettings.test.tsx` 新增清理重试用例。
- **P2-16 司舵 MCP 工具边界**：拒绝系统保留 `messageId` 前缀（`wake-`/`answer-`/`gate-answer-`/`interrupt-`）；决策门问题/选项数量与长度、决议长度设上限并同步到 inputSchema；`permissionMode` 服务端枚举校验并补 schema enum；默认子线程 ID 截断到 64 字符内。测试：`siduo_tool_input_boundaries_reject_reserved_ids_oversized_text_and_unknown_modes`。

验证：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（1214 passed / 10 ignored）、`npm --prefix ui test -- --run`（2529 passed / 3 skipped）、`npm --prefix ui run build` 均通过。新增依赖：`toml_edit = "0.25"`。

---

## P3 修复进展（2026-12-30）

- **P3-17 令牌与连接上限**：`CallerTokens::issue/issue_bound` 先清理过期令牌并设 512 上限；`SiduoMcpServer` accept 循环限制 64 个并发连接（`ConnectionSlot` 计数）。测试：`caller_tokens_prune_expired_entries_and_cap_map_growth`。
- **P3-18 服务上下文与等待**：新增 `ServiceContext::for_root` 每请求只读一次策略文件并派生 targets/limits；`orchestration` 增加变更代数与 `Condvar` 通知，`delegate_task` sync 等待改为 `wait_for_change`（最长 500ms 兜底）不再 20ms 轮询磁盘；`task_ask` 按父线程实际存在性返回 `parent_thread` 或 `ui_card`。
- **P3-19 设置页性能与安全**：`refreshPresence` 与 OAuth 状态查询改为 `Promise.all` 并行；删除条目改为确认对话框（提示撤销授权并清除凭据）；编辑/取消表单增加未保存改动确认；OAuth 登录与取消入口合并（前序 P2-12 已完成）。测试：既有 `McpRegistrySettings.test.tsx` 全部通过。
- **P3-20 默认子线程 ID**：已在 P2-16 中截断到 64 字符并验证（`siduo_tool_input_boundaries_...`）。
- **P3-21 旧 McpSettings**：共享库在桌面端开启时不再渲染旧 localStorage 列表/表单（只保留共享库与迁移说明）；旧列表 headers/env 标签改走 `t()` 中英文。测试：更新 `McpSettings.test.tsx`、`SettingsDialog.test.tsx` 并全部通过。
- **P3-22 导入兼容识别**：`ImportCandidate` 增加 `unsupported` 原因，识别旧式 `sse`/`websocket` 声明、`disabled`/`enabled=false` 条目、`${env:...}` 占位符与未知传输；导入应用拒绝不支持候选，UI 禁用其复选框并展示原因。测试：`scan_marks_unsupported_entries_and_import_rejects_them`。
- **P3-23 诊断握手**：`mcp_http_probe` 以 3 秒超时发送最小 MCP `initialize` 请求（OAuth 条目附带目标绑定令牌、header 字段附带已存凭据），区分 `ok` / `needs-sign-in`(401/403) / `startup-error` / `unreachable`。测试：`mcp_http_probe_performs_initialize_handshake_and_classifies_auth`；`diagnose_status` 单测同步更新。

验证：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（1217 passed / 10 ignored）、`npm --prefix ui test -- --run`（全量通过）、`npm --prefix ui run build` 均通过。

---

## 进一步优化改进建议修复进展（2026-12-30）

11 条优化建议已逐条落地；需要说明的边界列在每条末尾：

1. **MCP 域分层**：从 `siduo_mcp.rs` 拆出 `siduo_mcp/http.rs`（回环 HTTP 传输、连接上限、请求解析与 `SiduoMcpServer`）和 `siduo_mcp/schema.rs`（工具描述与 inputSchema 辅助）；内置司舵条目改为 `source = "builtin"` 的独立来源并保留 `local/siduo`。**边界**：JSON-RPC 分发与工具服务函数仍在 `siduo_mcp.rs`，未继续拆成 `rpc.rs` / `tools/*.rs`。
2. **统一目标指纹与凭据绑定**：新增 `EntryUpdatePlan`（`plan_entry_update`）统一计算「撤销 grant、清理 OAuth、清理 env/header 字段」；OAuth 令牌绑定 `target_hash` 并在 URL/transport/oauth 变化时失效代理与令牌；`env/header` 字段在 URL 或 transport 变化时全部按旧目标清理（不只是被移除字段），条目编辑/删除、授权撤销与待清理重试都走同一清理路径。**边界**：env/header 凭据本身未在凭据管理器中额外保存 `target_hash`，而是通过「目标变更即清理 + grant 撤销 + 字段声明校验」保证旧目标秘密不会被复用。
3. **导入/迁移计划-执行-回执**：`mcp_import_scan` 返回 `warnings` 与 `conflicts`（既有同名、候选内重名），候选数量设上限（200）；TOML 使用 `toml_edit` 保留注释与键顺序；JSON 启用 `serde_json/preserve_order` 保留键顺序；应用前预校验、insert-only 防并发覆盖、Move 删除失败回滚补偿；迁移按条目幂等补齐 secret 并清除 localStorage 回滚副本中的明文。**边界**：尚未拆成独立的后端 plan/apply RPC 与逐项状态回执，冲突预览随扫描结果返回。
4. **OAuth 兼容面**：完成 RFC 9728 路径化 discovery 与回退、RFC 8707 `resource`、手工 `client_id/client_secret`、HTTPS/回环 HTTP 校验（含 IPv6）、设备码流程（`mcp_oauth_device_begin` / `mcp_oauth_device_poll`，UI 展示设备码与验证地址并轮询、可取消），并用本地 mock 覆盖 token 轮换与刷新路径。
5. **配置健康检查**：新增 `mcp_registry_health`、`mcp_registry_repair`、`mcp_registry_overview` 与结构化 `RegistryHealth`（内置条目缺失、悬空 grant、同名重复、待清理记录），启动时在共享库启用下自动巡检修复，设置页展示健康面板并可一键修复；挂载时自动重试待清理。**边界**：keyring 无法枚举账户，故仅能报告登记在注册表/待清理记录中的凭据，无法主动发现凭据管理器中的完全孤儿项。
6. **一次性查询与缓存**：设置页改为一次 `mcp_registry_overview` 返回条目、授权、`hasSecret`、OAuth 状态与健康信息；桥接 OAuth access token 增加 30 秒内存缓存（按 host/server/target_hash 键，令牌写入/清除或代理 invalidate 即失效）；`ServiceContext::for_root` 每请求只读一次 policy。**边界**：overview 内 keyring 查询仍为顺序读取（单次 IPC 已消除逐字段 IPC 往返）。
7. **线程身份权威化**：`session/load|resume` 的司舵注入改为按 `sessionId + backend_id + host_id` 从 `thread_store` 查线程，不再信任客户端 `_meta`；`CallerScope` 改为类型枚举 `Master | Bound { thread_id } | Unscoped`，从类型层面区分主票据、绑定线程与非法无作用域，权限检查不再依赖 `Option` 通配语义。
8. **前端信息架构**：共享库开启后旧 localStorage 列表只作只读迁移来源；内置司舵 MCP 作为固定卡片说明注入方式并展示指南版本与工具列表；授权确认框展示 transport、cwd 忽略提示、OAuth 提示、env/header 字段与远端投递范围；工作区授权/override 说明与当前工作区操作保留；导入冲突候选禁用并展示原因；设备码登录入口纳入 OAuth 面板。
9. **协议与可观测性**：`initialize` 返回 `instructions` 指向 `siduo_guide`；健康检查、待清理与同步等待均有结构化结果或事件化唤醒（`Condvar` + 变更代数，替代磁盘轮询）。**边界**：`delegate_task sync` 尚未输出细粒度实时进度事件，模型仍按工具返回结果等待完成。
10. **测试矩阵**：补充 Rust 单测覆盖 CallerScope 枚举语义、目标变更清理全部 env/header 凭据、授权 scope/字段声明校验、健康巡检修复、导入冲突与候选上限、设备码流程、令牌缓存、`load|resume` 线程来源、TOML 注释与 JSON 键顺序、Secure/Secret 相关边界；UI 测试补充健康面板修复、导入冲突、设备码与内置指南展示。**边界**：未新增 e2e 场景（仓库 e2e 需本机 Chrome，另行按 `npm run test:e2e` 执行）。
11. **安全细节**：注入/代理临时秘密值使用 `zeroize::Zeroizing`；`mcp_secret_set/clear/present` 仅允许条目已声明字段；`grant_set` 校验 `credential_delivery.scopes` 仅可为 `*`、`oauth.token`（条目启用 OAuth 时）或条目声明字段；导入候选数量设上限；凭据名继续使用带长度前缀的 v2 账户格式。

新增 Tauri 命令：`mcp_registry_overview`、`mcp_registry_health`、`mcp_registry_repair`、`mcp_oauth_device_begin`、`mcp_oauth_device_poll`；新增依赖：`serde_json` 启用 `preserve_order`（`toml_edit` 已在 P2 引入）。

验证：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（1226 passed / 10 ignored）、`npm --prefix ui test -- --run`（2530 passed / 3 skipped）、`npm --prefix ui run build` 均通过。
