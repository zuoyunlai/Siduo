# 服务器模式与网页面板 — Tech

- 关联 `PRODUCT.md`：`docs/specs/server-web-mode/PRODUCT.md`

## 现状代码

- 桌面 crate 是单一 binary crate：`apps/desktop/src-tauri/src/main.rs`，第 3–4 行有 `#[cfg(not(windows))] compile_error!("Siduo desktop currently supports Windows only")`；Tauri 2（含 wry/webkit2gtk）在 Linux 上的依赖由 Cargo.lock 可见。
- 现有“网页形态”的零件都在桌面进程里、依赖 Tauri：
  - `apps/desktop/src-tauri/src/pairing.rs`：HTTP 服务（静态资产用 `app.asset_resolver()`、`/pair` 换票、`/config.json`、`/acp` WebSocket 代理到回环 ACP、`/draft/*`）；依赖 `AppHandle` 与 Tauri 状态。
  - `apps/desktop/src-tauri/src/local_control.rs`：std-only 的 HTTP 解析、`token_matches` 常量时间比较、`/rpc` JSON-RPC 分发（`METHODS` 仅 8 条）；同样由 Tauri 托管。
  - `apps/desktop/src-tauri/src/local_http.rs`：std-only HTTP 头解析、header/query 读取、`constant_time_eq`、WebSocket upgrade 判定。
- 前端浏览器模式（不依赖 Tauri）：
  - `ui/src/bootstrap.ts`（约 138–172 行）：`#acp=ws://…&token=…&cwd=…` → `POST /pair` 换客户端 token → `GET /config.json` → 保存 bootstrap，并用 `history.replaceState` 清掉 hash。
  - `ui/src/acp/connection.ts`（约 432–434 行）：非 ticket 模式连接 `${acpUrl}?token=<clientToken>`；每帧是一条 JSON 字符串（`ui/src/acp/stream.ts`）。
  - `ui/src/runtimeConfig.ts`：`version`、`readOnly`、`branding{name}`、`features`（已知 feature 白名单内布尔值）、可选 `workspace`（绝对字符串）；M1 起另解析可选 `capabilities`（服务端能力清单）与 `server{backend,provider,model}`；非法回退 `null`。
  - `ui/src/platform/policy.ts`：默认矩阵由 `capabilitiesFor(isTauri())` 给出（M1 起含 `settings`：桌面端 true、浏览器默认 false）；服务端下发的 `capabilities` 通过 `configurePlatformCapabilities` 覆盖默认值。
  - `ui/dist` 为构建产物（约 5.1 MB）。
- 2026-12-29 已完成的 Linux 编译前置修复与 spike（证据见 `docs/evaluation/linux-probe-2026-12-29.md`）：
  - 摘掉闸门后 `cargo check --all-targets` 通过；19 个错误集中在 `terminal.rs`/`save_dialog.rs`/`remote_fs.rs`/`mcp_oauth.rs`/`library.rs`，已加非 Windows 实现（`terminal_unix.rs`、`save_dialog_unix.rs`、`mcp_oauth::open_browser` 非 Windows 分支、`library::create_dir_link` unix 分支、`process_util::pipe_available` 非 Windows 返回 `Unsupported`）。
  - `goose-acp 1.64.0`（上游 `aaif-goose/goose` v1.64.0 的 `goose-acp-x86_64-unknown-linux-gnu.tar.gz`）在 WSL 跑通 `initialize`、`session/list`；`session/new` 因未配 provider 返回 `GOOSE_PROVIDER` 错误。
  - 临时 Node 壳（`~/goose-spike/shell.mjs`，不提交）实测：浏览器加载 `ui/dist` 后 `/pair` → `/config.json` → `/acp` WS → `initialize`/`session/list`/`_goose/unstable/config/extensions/list` 全部通，点「新建会话」显示后端的 `GOOSE_PROVIDER` 错误。
- **多后端是桌面端既有能力，网页端尚未覆盖（M2 的对等缺口）**：桌面端 `apps/desktop/src-tauri/src/bootstrap.rs` 提供 `backend_list`/`backend_save`/`backend_delete`/`backend_select`/`backend_set_default`/`backend_status`/`backend_test`/`backend_env_*`/`backend_token_*`/`backend_runtime_ensure`/`backend_runtime_stop` 等命令，`backend_discovery.rs` 提供只读发现，`backend.rs`/`backend_profile.rs` 管理 `backends.json` 与内置/外部 ACP（stdio/WebSocket/SSH）后端；前端 `ui/src/backendAdmin.ts` 全部走 Tauri `invoke`，`ui/src/app/useBackendList.ts` 在 `!isTauri()` 时直接 return，因此浏览器模式下后端列表为空、输入框「后端」选择器与设置「后端」分区不显示。`siduo-serve` 目前只接受一个 `--backend`，每个 `/acp` 连接只 spawn 一个 `goose-acp`。`MultiBackend`/`ExternalBackend`/`SharedLibrary` 在 `ui/src/features.ts` 中默认 `true`。

## 收敛核实（2027-01-01）

按代码事实逐条核对 `PRODUCT.md` 的 39 条 AC，结论：**全部已实现并附证据**。两轮真机验证（WSL2 Ubuntu 26.04.1 + 真实 `goose-acp` 1.64.0 + DeepSeek provider）已把所有「未验证 / 部分」状态转为「已实现」。剩余唯一未覆盖项是宝塔面板（BT Panel）本身的 GUI 流程——只验证了它生成的等价 nginx + systemd 配置，宝塔 GUI 未装未测。

核对基线：服务端 crate `apps/server/`（`src/http.rs` 路由、`src/bridge.rs`、`src/auth.rs`、`src/config.rs`、`src/files.rs`、`src/git.rs`、`src/workspaces.rs`、`src/runtime_config.rs`、`src/prompts.rs`、`src/claude_agents.rs`、`src/engine_settings.rs`、`src/redaction.rs`、`src/hooks.rs`、`src/logs.rs`、`src/static_files.rs`、`src/ws.rs`），集成测试 `apps/server/tests/server.rs`。

| AC | 结论 | 代码 / 测试证据 |
| --- | --- | --- |
| AC-001 | 已实现 | 桌面 crate 的 `compile_error!` 闸门与 `apps/server/` 不依赖 tauri/wry/webkit 在代码上成立（`apps/server/Cargo.toml`）；**2027-01-01 已在 WSL Ubuntu 实测**：无 DISPLAY/WAYLAND 环境下 `cargo build --release --locked` 成功并启动成功（进程 environ 无 DISPLAY），`ldd target/release/siduo-serve` 只列出 `linux-vdso`/`libgcc_s`/`libc`/`ld-linux`，**不含 webkit2gtk/gtk**；Windows 桌面端 `cargo check --all-targets` exit 0、`cargo test` 1358 passed / 0 failed |
| AC-002 | 已实现 | 默认 `127.0.0.1`、非回环需 `--allow-non-loopback`（`src/config.rs:285-290`）；`--port 0` 取实际端口并打印 open URL（含 token、cwd：`src/main.rs:85-156`） |
| AC-003 | 已实现 | `/pair`、`/config.json`、`/acp` 三处鉴权：`src/auth.rs`、`src/http.rs:336`；集成用例 `serves_index_and_completes_pair_and_config_flow`、`rejects_untrusted_host_and_origin` |
| AC-004 | 已实现 | WS 帧 ↔ 子进程 NDJSON 双向泵：`src/bridge.rs`；集成用例 `acp_websocket_bridges_text_frames_to_fake_backend`（`tests/server.rs:1023`）、`routes_each_websocket_to_the_requested_backend_concurrently`（`:1115`） |
| AC-005 | 已实现 | `--workspace`/`--backend`/`--dist`/`--data-dir`/`--port`/`--host`：`src/config.rs:16-48`、`:177-270`；集成用例 `startup_failures_exit_non_zero_with_actionable_errors` |
| AC-006 | 已实现 | **2027-01-01 在 WSL Ubuntu 实测**（真实 `goose-acp` 1.64.0 + DeepSeek 走 OpenAI 兼容端点）：协议层 `session/prompt` 返回 `stopReason: end_turn`、回复 `司舵`、usage 7597 tok；Chrome 浏览器层新建会话发同一条消息，回复精确文本 `司舵`、流式统计 7.6k tok、无错误横幅。未配 provider 的实例：`session/new` 即以 `-32603` 抛出 `Failed to resolve provider and model: Configuration value not found: GOOSE_PROVIDER`，浏览器上以主内容区顶部**红色内联横幅**原文呈现，外壳完整渲染、不白屏、仍可交互 |
| AC-007 | 已实现 | `Host`/`Origin` 栅栏有实现与单测（`src/config.rs` 的 `fence_accepts_loopback_aliases_and_ipv6_brackets`、`origin_fence_requires_trusted_authority`）与集成用例 `rejects_untrusted_host_and_origin`；**2027-01-01 在 WSL Ubuntu 实测**：陌生 Host 与陌生 Origin 在 `/pair`、`/acp`、`/config.json` 三个入口全部 403（同源 200）；nginx 1.28.3 TLS 反代下 `/acp` 返回 101 并跑通真实 ACP `initialize` 往返。**新发现的部署约束**：nginx `$host` 会去掉端口，栅栏按 authority 精确匹配，故 `--trusted-host` 必须与代理传入的 Host 对齐（非默认端口时要么写裸主机名，要么改用 `$http_host`）——已写进 `docs/server-mode.md` §4 |
| AC-008 | 已实现 | 非法配置回退默认并告警：`src/runtime_config.rs`（`rejects_wrong_types_and_bad_branding`），集成用例 `loads_custom_runtime_config_and_falls_back_when_invalid` |
| AC-009 | 已实现 | 浏览器能力矩阵禁用本地入口、服务端无 `/rpc` 或 Tauri 命令映射：`ui/src/platform/policy.ts`、`ui/src/runtimeConfig.ts`、`src/http.rs` 路由表（无 `/rpc`） |
| AC-010 | 已实现 | 退出信号处理存在（`src/signals.rs`、`src/main.rs:193`）；**2027-01-01 已在 WSL Ubuntu 实测**：① unix-only 集成用例 `websocket::sigterm_closes_the_listener_and_exits` 通过；② 手工起 release 二进制，**开着一条已鉴权的 `/acp` WebSocket** 时发 SIGTERM，进程 **89 ms 内干净退出**，客户端 socket 随即被关闭（读到 EOF），`pgrep` 确认**无残留 `goose-acp` 子进程**（AC-010 三项断言全部实测通过） |
| AC-011 | 已实现 | 端口占用/后端不存在/工作区不存在/dist 缺 index 均非零退出并打印错误：`startup_failures_exit_non_zero_with_actionable_errors` |
| AC-012 | 已实现 | 日志脱敏：`src/logging.rs` 的 `redacts_registered_secrets`；token 只在启动 URL 打印（`src/main.rs:137-147`）；数据目录无 Windows 凭据管理器路径（Unix 侧无该依赖） |
| AC-013 | 已实现 | 启动 token 64 hex（=32 字节）与常量时间比较：`src/auth.rs::token_is_64_hex_chars_and_tokens_are_accepted`、`constant_time_eq_is_length_sensitive`；错误 token 拒绝由集成用例的 401 断言覆盖；响应头 `nosniff`/`no-store` 在 `src/http.rs` 响应封装 |
| AC-014 | 已实现 | **2027-01-01 已实测**：`apps/server` 目录下 `cargo deny check` → advisories / bans / licenses / sources 全 ok（exit 0）；WSL Ubuntu 上 `ldd` 无 webkit2gtk/gtk；`Cargo.lock` 无新增异步运行时（仅 serde / serde_json / serde_yaml / sha1 / base64 / rand / regex + unix 下 libc）。`THIRD_PARTY_NOTICES.md` 已补「Server-mode agent engine」一节，记录 `goose-acp` 的上游仓库、tag `v1.64.0`、release 资产名与 Apache-2.0 许可（与 `licenses/goose-LICENSE` 同一份许可文本） |
| AC-015 | 已实现 | **2027-01-01 第二轮在 WSL Ubuntu 用 cgroup v2 硬约束模拟 2 核 4 GB 实测**：`/sys/fs/cgroup/siduo-ac015` 设 `cpu.max=200000 100000`（2 核硬上限）、`memory.max=4 GiB`、`memory.swap.max=0`，siduo-serve 落进该 cgroup（`/proc/<pid>/cgroup` 确认、`cpu.stat nr_throttled=0`）。实测空载 RSS=**5 MiB**（阈值 100 MB）、启动到 `GET /` 200=**120 ms**（阈值 3 s）。上一轮「10 核 11.8 GB 不能算达标证据」的判断由 cgroup 硬约束取代 |
| AC-016 | 已实现 | **2027-01-01 在 WSL Ubuntu 按 `docs/server-mode.md` 完整实测**：装到 `/www/wwwroot/siduo`（bin/ui/data/logs），`/etc/siduo.env` 0600，systemd unit 带 `EnvironmentFile=`，`systemctl is-active` 为 active；journal 打印 `open: https://siduo.example.com/#acp=wss://...`；nginx TLS 反代（`proxy_http_version 1.1` + `Upgrade`/`Connection "upgrade"`）下经域名 `/acp` 握手 101、`session/prompt` 返回 `stopReason: end_turn`、回复 `司舵`；Chrome 浏览器层在反代后完成一轮真实对话。**未覆盖**：宝塔面板本身与「进程守护管理器」（只验证了它生成的等价 nginx 配置 + systemd） |
| AC-017 | 已实现 | **2027-01-01 在 WSL Ubuntu 用真实 `goose-acp` 实测**：重启后 `pid changed: YES` / `launch token changed: YES`（启动 token 重新生成），**重启前的客户端 token 仍能握手 101**；`session/list` 仍列出重启前创建的会话；`session/load` 回放出 `user_message_chunk` 与 `agent_message_chunk`（`司舵`）。注意 `session/load` 的 params **必须带 `cwd`**，否则后端以 `-32602 missing field cwd` 拒绝 |
| AC-018 | 已实现 | `/config.json` 返回 `capabilities{settings,desktop,workspaceFiles,voice}`：`src/runtime_config.rs:195-210` 与 `json_declares_server_capabilities`；前端解析与覆盖：`ui/src/runtimeConfig.ts`、`ui/src/platform/policy.ts` |
| AC-019 | 已实现 | 仅带 Bearer 时返回 `server{backend,provider,model}`（`GOOSE_PROVIDER`/`GOOSE_MODEL`）：`src/http.rs:336-352`，集成断言 `tests/server.rs:379-401` |
| AC-020 | 已实现 | `/api/settings` 鉴权 + 落盘 + 重启保持：集成用例 `settings_update_persists_across_restart`、`config_declares_server_capabilities_and_settings_require_auth` |
| AC-021 | 已实现 | 服务器模式下设置只有「服务器」分区、桌面端隐藏该分区：`ui/src/components/SettingsDialog.tsx:403-420`、`ui/src/components/settings/ServerSettings.tsx`，测试 `ServerSettings.test.tsx`（3 例） |
| AC-022 | 已实现 | `/api/backends` 列表/保存/删除/设默认/选择与 stdio 信任、终端/SSH 拒绝、`ws://` 可保存可选中：`src/backends.rs`（5 个单测）+ 集成用例 `backend_registry_routes_are_authenticated_and_keep_secrets_write_only` |
| AC-023 | 已实现 | 浏览器端在 `capabilities.backends` 为真时读取后端列表并显示选择器：`ui/src/app/useBackendList.ts:26-40`；设置侧 `backends` 分区在 `SERVER_SETTINGS_SECTIONS` 内（`SettingsDialog.tsx:292-318`） |
| AC-024 | 已实现 | `/api/workspace`、`/api/workspace/active` 鉴权与根内创建：`src/workspaces.rs`（4 个单测：嵌套创建、越界/相对/父目录拒绝、符号链接逃逸、只激活已存在目录）+ 集成用例 `workspace_routes_are_authenticated_and_confined_to_the_root` |
| AC-025 | 已实现 | `/api/git/status|log|diff` 与 `path` 拒绝：`src/git.rs`（`status_log_and_diff_describe_a_local_repo`、`rejects_untrusted_diff_paths`、`read_capped_bounds_output_and_flags_truncation`） |
| AC-026 | 已实现 | `/api/files/list|read|meta` 与 200 KB/越界拒绝：`src/files.rs` 的 `lists_and_reads_inside_the_workspace`、`rejects_escapes_and_oversized_files` |
| AC-027 | 已实现 | `/api/files/create|write|rename|delete`：`src/files.rs` 的 `creates_renames_writes_and_deletes_inside_the_workspace`；只读模式拒绝：集成 `read_only_mode_rejects_file_workspace_and_checkout_writes` |
| AC-028 | 已实现 | `/api/git/branch|branches|checkout`：`src/git.rs` 的 `lists_branches_and_switches_them` |
| AC-029 | 已实现 | `meta` 的 `kind=image`/`mime` 与 `/api/files/image` 的 data URL：`src/files.rs` 的 `reports_and_reads_image_files_as_data_urls` |
| AC-030 | 已实现 | `/api/backends` 的 `defaultId`、`set-default`、`select` 语义：`src/backends.rs` + 集成 `backend_registry_routes_are_authenticated_and_keep_secrets_write_only`（`:860-880` 段） |
| AC-031 | 已实现 | **2027-01-01 第二轮浏览器实测**：nav 渲染 25 个分区（服务器/通用/主题/快捷键/后端/功能开关/聊天/子代理/协作模板/Agent/工具权限/提示词/技能/扩展/配方/工作流/集合包/MCP 服务器/Hooks/应用/隐私/日志/诊断/本地指标/关于），11 个必含全部出现、「模型」「远程配对」不泄露；主题/通用/聊天/功能开关/工具权限/工作流/本地指标逐个点开 0 page error。代码侧：`SERVER_SETTINGS_SECTIONS` 25 项（`SettingsDialog.tsx:292-318`），服务器宿主分区过滤（`SettingsDialog.tsx:403-420`） |
| AC-032 | 已实现 | 客户端 token 重启后仍有效：`src/auth.rs::client_tokens_survive_a_restart_and_oldest_are_evicted`；伪造 token 401 由鉴权路径覆盖；**2027-01-01 已在 WSL Ubuntu 实测 `clients.json` 权限为 0600**（`stat -c "%a"`），配对后写入落盘；`backend-secrets.json` 同样实测为 0600，`env/present` 只回布尔 `true`，`/api/backends` 列表不回显凭据明文（实测 grep 计数 0） |
| AC-033 | 已实现 | **2027-01-01 第二轮浏览器实测**：技能/配方/扩展/应用/集合包/日志/诊断逐个点开 0 page error；nav 不含「定时计划」；先点「新建会话」建立活跃会话后「生成摘要」按钮启用，产出报告含「模型」「系统」「扩展」三类字段（bodyLen=987）。代码侧：`/api/logs/list|read|clear` 与非法名拒绝（`src/logs.rs`、`src/http.rs:680-688`） |
| AC-034 | 已实现 | `/api/prompts/list|save|reset`：`src/prompts.rs`（`lists_builtins_and_round_trips_overrides`、`rejects_unknown_names_and_oversized_content`） |
| AC-035 | 已实现 | `/api/agents/list|create|update|delete`：`src/claude_agents.rs`（`creates_reads_and_deletes_an_agent`、`project_agents_shadow_global_and_rejects_duplicates_and_escapes`） |
| AC-036 | 已实现 | `/api/engine/read|save` 与 13 个字段、非法键/值拒绝：`src/engine_settings.rs`（`schema`、`reads_saves_and_clears_settings`、`validates_keys_and_values`） |
| AC-037 | 已实现 | **2027-01-01 第二轮浏览器实测**：表单填 `name=demo-mcp / command=npx / args=-y @modelcontextprotocol/server-filesystem` → 「已添加，新建或重新打开会话后生效」→ 卡片出现 → `localStorage["siduo.mcpServers"]` 落盘 `{"version":1,"value":[{...demo-mcp...}]}` → 点 aria-label「移除 demo-mcp」→ confirm dialog 点「移除」→「已移除，新建或重新打开会话后生效」→ 卡片消失、列表清空；网页模式 hint 可见、「MCP 注册与后端授权」共享库块不出现；page error = 0。代码侧：`SERVER_SETTINGS_SECTIONS` 含 `mcp`（`SettingsDialog.tsx:292-318`） |
| AC-038 | 已实现 | `/api/redaction/get|save|preview` 与非法规则拒绝：`src/redaction.rs`（`builtin_and_custom_patterns_mask_text`、`rejects_invalid_rules`） |
| AC-039 | 已实现 | `/api/hooks/list|add|delete` 与事件名/命令校验：`src/hooks.rs`（`collects_hooks_from_project_and_user_settings`、`adds_and_deletes_project_hooks_preserving_other_settings`、`rejects_invalid_fields_and_non_file_settings`） |

缺口分类（保持草稿的原因）：

- **已在本轮补测的 Linux 项（2027-01-01，WSL Ubuntu 实测）**：AC-001（无头构建 + 无头启动 + `ldd`）、AC-006（真实 provider 浏览器对话 + 未配置 provider 的错误路径）、AC-007（栅栏三入口 403 + nginx TLS/WS 实测）、AC-010（Unix SIGTERM 用例通过）、AC-014（`cargo deny check` exit 0、`ldd` 无 webkit2gtk/gtk、`THIRD_PARTY_NOTICES` 已补记录）、AC-015（cgroup v2 硬约束 2C4G 下 RSS=5 MiB、启动到 200=120 ms）、AC-016（按手册 systemd + nginx 部署并通过域名完成一轮对话）、AC-017（重启后 `session/list` 与 `session/load`）、AC-031（浏览器设置 25 分区逐一点开无报错）、AC-033（日志/诊断分区走查 + 生成摘要字段）、AC-037（MCP 页添加/移除 demo-mcp 全流程）。AC-006/007/016/017/015/031/033/037 此前因「CI 从不构建 `apps/server`、也没有任何真实部署」而无法取得证据；现已由新增的 `server` job（`ubuntu-latest`）与 `docs/evaluation/server-mode-real-host-2027-01-01.md` 固定下来。
- **仍未覆盖**：宝塔面板（BT Panel）本身与它的「进程守护管理器」——只验证了它最终生成的等价 nginx 配置 + systemd 托管；宝塔 GUI 流程未测。
- **分区计数口径（2027-01-01 已定）**：**分区数以 `SERVER_SETTINGS_SECTIONS` 为真源，AC 不再固化个数**。原 AC-031/033/034/035/036/037/038/039 中写死的 11/18/20/21/22/23/24/25 已统一改为「分区集合等于 `SERVER_SETTINGS_SECTIONS`（当前 25 个）且含/不含哪些分区」的写法；`FR-030` 至 `FR-036` 里的计数是各里程碑交付时的事实记录，保留不改，也不作为验收依据。改动只换判定依据，未放宽任何一条 AC。
- **未验证**：无。39 条 AC 全部已实现并附证据。

## 方案要点

### 1. 新增独立 crate（不依赖 Tauri）

- 新包 `apps/server/`，包名 `siduo-serve`，自带 `[workspace]` 空表避免被上层误挂；`Cargo.toml` 只依赖 `serde`、`serde_json`、`sha1`、`base64`（与桌面端同 major，均已在 `apps/desktop/src-tauri/Cargo.lock` 出现，不引入新供应链包）；Unix 下用 `libc` 处理信号（`[target.'cfg(unix)'.dependencies]`）。**不依赖 tauri/wry/webkit/gtk**，`ldd` 不含 webkit2gtk/gtk（FR-001、NFR-002、NFR-003）。
- HTTP/WS 全部用 `std::net::TcpListener` + 线程（参考 `local_control.rs`/`local_http.rs`/`pairing.rs` 的 std 写法）；不引入 tokio/axum 等异步运行时（NFR-003）。
- 首版不拆 `siduo-core`、不搬 204 个 Tauri 命令；对话链路只需要「静态资产 + 配对/配置鉴权 + WS↔stdio 桥」（范围见复杂度跟踪）。
- 构建：`cargo build --release --manifest-path apps/server/Cargo.toml` → 二进制 `siduo-serve`（实现选择独立二进制而非桌面点子命令；对外文档与 CLI 一律用 `siduo-serve`，不再提 `siduo serve` 子命令形态）。

### 2. CLI 与启动（FR-002、FR-005、FR-012）

- 参数/环境：`--port`（默认 8790 或类似，`0` 自动分配）、`--host`（默认 `127.0.0.1`）、`--workspace`（默认 `$PWD` 或 `~` 下的司舵工作区）、`--backend`（默认查找 `goose-acp`：环境变量 `SIDUO_ACP_BACKEND` → `PATH` → 报错）、`--dist`（默认同级 `ui/dist` 或 `SIDUO_UI_DIST`）、`--data-dir`（默认 `$XDG_DATA_HOME/Siduo` 或 `~/.local/share/Siduo`）、`--public-url`/`--trusted-host`（反代场景，FR-008）。
- `--host` 只接受具体 IP（`0.0.0.0`/`::` 通配拒绝；非回环需要显式 `--allow-non-loopback` 且不自动开 TLS，文档要求前置反代）。
- 启动即做四件事：解析并校验工作区存在且可读、校验后端可执行文件存在且可执行、校验 `dist/index.html` 存在、绑定端口；任一失败→非零退出 + stderr 明确错误（FR-012）。
- 启动 token：32 字节 CSPRNG（`rand` 或 `/dev/urandom` 直读；`rand 0.9` 已在桌面依赖里，若加入则记录），URL 打印到 stdout；token 不进日志（NFR-001）。

### 3. HTTP 路由与鉴权（FR-003、FR-007、FR-008、FR-009）

- 复用 spike 验证的协议形状：
  - `POST /pair`：JSON `{"token": 启动token}` → 常量时间比较 → 生成随机客户端 token（≥32 字节），存入内存表 → `200 {"token": 客户端token}`；失败 403。限制并发/速率（内存表上限 + 固定窗口失败退避，避免无限增长）。
  - `GET /config.json`：只有 `Authorization: Bearer <客户端 token>` 命中才返回 `workspace`；其余返回默认配置（`version`/`readOnly`/`branding`/`features`），不回显工作区。
  - `GET /acp`：`Upgrade: websocket` + `?token=<客户端 token>`；校验失败 403 并关闭连接。
  - 其它 `GET`：静态文件服务 `--dist`，路径拒绝 `..`/反斜杠/空字节；未知路径回退 `index.html`（SPA）。
- 响应头：`X-Content-Type-Options: nosniff`、`Cache-Control: no-store`；静态文件按扩展名给 MIME。
- Host/Origin 栅栏：接受 `--host:--port` 自身与 `--trusted-host`/`--public-url` 列出的 Host；`Origin` 若存在，其 host 必须在受信任 Host 集合内；不匹配 403（FR-008）。
- 配置加载：可选 `config.json`（`--data-dir` 下）解析 `readOnly`/`branding.name`/`features`；字段非法记录 warn 并回退默认（`readOnly:false`、品牌「司舵」、features 空），不拒启（FR-009）。

### 4. WebSocket ↔ stdio 桥（FR-004、FR-006、FR-011）

- `/acp` 升级成功后：spawn 一个 `goose-acp` 子进程（`--backend`，`cwd = workspace`，继承服务器环境变量即 provider 配置来源，FR-013）；`stdin/stdout/stderr` piped。
- 出方向：子进程 stdout 按行累积（`\n` 分割），每行作为一条 WS 文本帧发送；保留半行缓冲；单行/帧大小上限（与 `acp_bridge::ws_protocol` 同量级，如 8 MiB）超限记录并关闭。
- 入方向：每条 WS 文本帧作为一行写到子进程 stdin（无换行则补 `\n`）；写失败→关闭连接按先后置清理。
- stderr 只进服务器日志（按行、脱敏、上限），不回传浏览器。
- 连接关闭/错误→kill 并 wait 子进程；子进程退出→关闭 WS；每个连接一个子进程（简单隔离），并发上限可配置（默认 3–4），超限拒绝新 WS。
- 信号：Unix 用 `libc::sigaction` 设 SIGINT/SIGTERM 处理（只置原子标志 + 自管道/轮询 accept 超时）；主循环退出时关闭监听、关闭所有 WS、kill/wait 全部子进程，2 秒超时后强制退出（AC-010）。
- 首版不实现 `/draft/*`、`/rpc`、本地控制事件、桌面命令端点；浏览器模式的 `invoke` 路径由 `isTauri()` 禁用，页面不发起这些调用（AC-009）。

### 5. 前端资产（FR-005、FR-010）

- 直接使用现有构建产物 `ui/dist`（由桌面端同一 Vite 构建设出）；不新增页面、不改 `ui/src` 行为；若发现浏览器模式有未实现请求导致页面异常，按实测结果记录并在后续任务处理（不在本规格首版承诺设置页等）。

> M1 起，上文「不新增页面、不改 `ui/src` 行为」被下述里程碑设计取代：界面仍是同一份 `ui/dist`，但 `ui/src` 开始按阶段补齐设置入口与服务器设置页。

### 5.1 M1：设置入口、能力清单与服务器设置页（FR-015–FR-018，2026-12-29）

- **服务端 `runtime_config.rs`**：`to_json()` 始终附带 `capabilities` 对象（`desktop:false`、`settings:true`、`workspaceFiles/fileSearch/notifications/openPath/pairing/localControl/preview:false`、`voice:true`）。新增 `update_from_json(raw, data_dir)`：只接受顶层 `readOnly`/`features`，`features` 只接受 `KNOWN_FEATURES` 内的布尔值；未知字段、未知能力、类型错误、空对象与无变更补丁都返回 `Err` 且不落盘；成功时把 `{readOnly, branding, features}` 以 pretty JSON 写入 `<data-dir>/config.json` 后替换内存配置。`branding` 不由该接口修改（沿用当前值随盘保存）。
- **服务端 `http.rs`**：`ServerState.runtime` 改为 `Mutex<RuntimeConfig>` 并新增 `data_dir`。`handle_config` 在有效客户端 token 时追加 `server`（`backend` 取后端文件名；`provider`/`model` 取进程环境 `GOOSE_PROVIDER`/`GOOSE_MODEL`，空值省略），无 token 不返回 `server`。新增路由 `POST /api/settings` → `handle_settings`：先按 `Content-Length`（≤ 64 KB）读完请求体再判 Bearer，避免 401 时未读请求体导致连接 RST；无效 token → 401 `{"error":"unauthorized"}` 并记 warn；`update_from_json` 失败 → 400 `{"error":...}` 并记 warn；成功 → 200 `runtime.to_json(Some(workspace))` 并记 info。`reason()` 增补 401。
- **服务端 `main.rs`**：以 `Mutex::new(runtime)` 与 `data_dir: config.data_dir.clone()` 构造 `ServerState`。
- **前端 `platform/policy.ts`**：`PlatformCapabilities` 增加 `settings: boolean`，`capabilitiesFor(desktop)` 返回 `settings: desktop`。
- **前端 `runtimeConfig.ts`**：`RuntimeConfig` 增加可选 `capabilities?: Partial<PlatformCapabilities>` 与 `server?: ServerInfo{backend?,provider?,model?}`；仅当字段存在时解析并校验（能力键必须是布尔、server 字段必须是字符串，未知键忽略）；`applyRuntimeConfig` 在存在 `capabilities` 时调用 `configurePlatformCapabilities`。字段缺失时输出形状与 M1 前一致，既有精确断言不破坏。
- **前端 `bootstrap.ts`**：从 `sessionStorage` 恢复连接（刷新页面）时，若服务端配置取回成功则以服务端 `readOnly` 为准覆盖本地缓存（含把 `readOnly` 关回 false）。
- **前端 `components/settings/ServerSettings.tsx`**（新增）：从 `storedBootstrap()` 取 ACP URL 推导 HTTP origin 与客户端 token；`GET /config.json` 读取版本/工作区/后端/provider/model/只读/能力；勾选只读时 `POST /api/settings {readOnly}`（Bearer），成功用返回配置刷新视图并提示「已保存；刷新页面后生效」，失败在页面内回显错误且不翻转开关；未找到连接信息时给出提示。全部文案走 `useT()` 并在 `i18n.ts` 补英文。
- **前端 `App.tsx`**：左下角设置按钮的显示条件由 `isTauri()` 改为 `platform.desktop || platform.settings`；命令面板的设置分区项按宿主过滤（桌面端不含「服务器」，服务器端只含「服务器」）。
- **前端 `SettingsDialog.tsx`**：`Section` 与 `SECTIONS` 增加 `server`（标签「服务器」，沿用已导入的 `Server` 图标）；服务器宿主（`!getPlatformCapabilities().desktop`）时隐藏除 `server` 以外的分区且失效分区回退到 `server`，桌面宿主隐藏 `server` 且回退逻辑不变；打开时默认分区在服务器宿主为 `server`；渲染 `<ServerSettings />`。
- **安全与范围**：M1 只放开「读服务器信息 + 改 `readOnly`/`features` 布尔开关」；设置写接口不接触密钥、不返回密钥；`server` 信息仍需有效客户端 token；其余能力继续 false，现有浏览器门控不变。

### 5.2 M2：多后端（FR-019–FR-020，设计草案，待实施）

- **目标**：把桌面端现有的多后端总控台能力搬到服务器宿主，而不是在网页端另做一套。`siduo-serve` 从「单 `--backend` + 每 WS 一个 goose-acp」升级为「后端注册表 + 每后端独立 ACP 运行时」。
- **共享逻辑**：优先把 `backend.rs`/`backend_profile.rs`（`BackendProfile`、`backends.json` 读写、内置/外部类型、预设解析、`backend_discover` 只读探测）与运行时管理从桌面 crate 抽到共享模块/crate（暂名 `siduo-backends`），桌面 `#[tauri::command]` 薄壳与服务器 HTTP 路由都调它；无法抽取的部分（依赖 Tauri AppHandle/State 的 `backend_select` 事件广播等）在桥层做等价实现。需要确认与 `apps/desktop` 的现有测试不回归（NFR-002）。
- **服务器接口**：新增 `GET/POST /api/backends`（list/save/delete/set-default/select/test/discover/presets；选择与设为默认分开，语义对齐 `backend_select` 与 `backend_set_default`）；凭据接口只接受写入/清除/`present` 查询，响应与日志不回显值；全部写操作要求有效客户端 token，Host/Origin 栅栏继续生效。`/acp` 增加后端选择（如 `?backend=<id>` 或由 `/config.json` 下发活动后端），每个 WS 连接对应所选后端的独立子进程/连接；并发上限沿用 `--max-connections`。`/config.json` 增加 `capabilities.backends` 与 `backends` 视图（`profiles`/`activeId`/`defaultId`，不包含密钥），M2 前 `backends:false`。桌面端的 `backend://changed` 等事件推送归 M6 的事件流，M2 先以客户端轮询/命令返回快照工作。
- **前端**：`ui/src/backendAdmin.ts` 与 `ui/src/app/useBackendList.ts` 改为按宿主选择传输（Tauri `invoke` / 浏览器 HTTP + Bearer）；`ListBackends`、`selectBackend`、`setDefaultBackend`、`saveBackend`、`deleteBackend`、`testBackend`、凭据写接口逐个接入；`capabilities.backends` 控制输入框「后端」选择器、设置 →「后端」分区以及新建会话的后端选择；`SettingsDialog` 的服务器宿主分区过滤放开「后端」。
- **数据与安全**：`backends.json` 落在服务器 `--data-dir`（与桌面数据目录分离，FR-014）；环境变量/token 存服务器数据目录下的受限文件或环境变量，文件权限 0600，日志脱敏复用 `LogSink`；不支持 Linux keyring 依赖（keyutils 重启清空）。SSH/远程工作区与终端托管后端可先保持隐藏（能力 false），stdio 与 WebSocket 外部 ACP 优先。
- **测试**：服务端后端注册表单测/集成测试（保存、删除、设默认、切换、present-only、鉴权 401、两后端并行假 ACP 各自回复）；前端 `backendAdmin` 传输层单测、`BackendSettings`/输入框选择器在浏览器 mock host 下的交互测试；`capabilities.backends=false` 回归。

### 5.3 M3 第一切片：网页端新建与切换工作区（FR-021，2026-12-29 已实现）

- **服务端配置 `config.rs`**：`Config` 新增 `workspaces_root`；参数 `--workspaces-root`（环境变量 `SIDUO_WORKSPACES_ROOT`），缺省取规范化的 `--workspace` 的上级目录。启动校验：根目录必须存在且是目录并规范化；`--workspace` 必须位于根目录内，否则启动失败。
- **路径校验 `apps/server/src/workspaces.rs`（新增）**：`resolve_candidate(root, raw)` 要求非空、绝对路径、不含 `..` 组件、字面前缀位于根目录内；从最深的已存在祖先向上 `canonicalize` 并再次校验位于根内（防符号链接逃逸），再拼回缺失部分。`create_workspace` 做 `create_dir_all` + 规范化 + 复核仍在根内且为目录；`activate_workspace` 只接受已存在且可读的目录。三个单元测试覆盖嵌套创建、越界/相对/`..` 拒绝、Unix 符号链接逃逸、仅激活已存在目录。
- **服务端状态与路由 `http.rs` / `main.rs`**：`ServerState.workspace` 改为 `Mutex<PathBuf>`，新增 `workspace_root: PathBuf`；`current_workspace()` 读取当前值。`GET /config.json`（鉴权）的 `workspace` 取当前值，`server` 增加 `workspacesRoot`。新增 `POST /api/workspace`（创建并激活）与 `POST /api/workspace/active`（切换已有目录）：与 `/api/settings` 相同先按 `Content-Length`（≤ 64 KB）读体再鉴权（避免 401 连接 RST），无效 token → 401 `{"error":"unauthorized"}`；JSON 缺 `path` 字符串或校验失败 → 400 `{"error":...}`；成功设置内存工作区并记 info 日志，返回 `{"path","workspace"}`。`/acp` 新建后端子进程时以当前工作区为 cwd。`runtime_config.rs` 的 `capabilities` 增加 `"workspaceCreate": true`（`workspaceFiles`/`fileSearch` 仍 false）。
- **前端**：`platform/policy.ts` 的 `PlatformCapabilities` 与 `capabilitiesFor(desktop)` 增加 `workspaceCreate`（桌面默认 true）；`runtimeConfig.ts` 的 `CAPABILITY_KEYS` 同步。`workspace.ts` 新增 `createWorkspace(path)`（桌面 `invoke("create_workspace")`，浏览器 `POST /api/workspace` 带 Bearer token）；`setActiveWorkspace` 在浏览器改为 `POST /api/workspace/active`（桌面仍 `invoke("workspace_set_active")`，错误只记日志）。`App.tsx` 的 `submitNewProject` 改用 `createWorkspace`，`canCreateProject={platform.workspaceFiles || platform.workspaceCreate}` 使网页端显示「新建工作区」按钮；`NewProjectDialog` 在非桌面宿主用 Linux 风格占位路径（原生目录选择按钮仍随 `workspaceFiles=false` 禁用）。新增文案「服务器返回了无法识别的工作区路径」进 `i18n.ts` 英文表；`ServerSettings` 能力清单增加「新建工作区」。
- **验证**：`apps/server/tests/server.rs` 新增 `workspace_routes_are_authenticated_and_confined_to_the_root`（401 且不创建、200 创建嵌套目录并更新 `/config.json.workspace`、切换已有目录、缺失目录 400、根外/相对/`..`/非法 JSON 400）；`ui/src/workspace.remote.test.ts` 覆盖浏览器创建/切换/错误回显/无连接信息。测试、lint、格式与构建结果记入 `docs/evaluation/linux-probe-2026-12-29.md`。
- **残留风险/后续**：工作区根目录限制与桌面端「任意路径」不同，已在文档与规格注明；`/config.json.workspace` 只反映服务端最近一次创建/切换，刷新页面后浏览器本地的当前工作区仍来自本地存储（与桌面一致）；文件树/文件读写/搜索与 Git 仍为 M3 后续任务，`workspaceFiles`/`fileSearch` 保持 false。

### 5.4 M2 第一切片：多后端（stdio）已实现（2026-12-29，FR-019–FR-020 第一切片）

- **服务端 `backends.rs`（新增）**：与桌面端同形 `BackendTransport`/`BackendProfile`/`BackendsFile`（`version:1`、`activeId`、`profiles[]`；transport 的 `kind` 支持 bundled/stdio/webSocket/terminal/ssh 解析，但保存/选择只接受 stdio 与 bundled，其余返回明确错误）。`BackendStore::load(data_dir, bundled_path, log)` 读取 `backends.json`（非法回退仅内置）与 `backend-secrets.json`（键 `env`/`token`），把其中所有值注册到 `LogSink` 脱敏表；凭据文件 Unix 下权限 0600。API 方法：`list_view`（合成 `builtin:true` 的 bundled 条目、活动后端排前）、`save`（校验 id/名称/命令/参数/envNames，自动计算 SHA-1 指纹写入 `trustedHash` 并使列表 `trusted:true`；不校验外部命令存在性）、`delete`（内置拒绝；删除活动后端回退 bundled；清凭据）、`select`/`set_default`（两者在服务器均写 `activeId`，无预热运行时）、`test`（仅静态检查，返回 `ok/problems/resolved/hash/confirmed`，`live:null` 并注明「服务器模式当前仅执行静态检查」）、`set_env/clear_env/env_present`（仅 stdio 且变量名必须在 `envNames` 声明中）、`set_token/clear_token/token_present`（为未来 WebSocket 后端预留）、`status_view`、`launch(requested, workspace)`（bundled 继承服务器环境与 `--backend`；stdio 以 `env_clear` + 基础白名单（PATH/HOME/LANG/TMP 等）+ 声明的环境变量值启动，cwd 为空则工作区、相对路径按工作区解析、不存在报错）。
- **桥接 `bridge.rs`**：`run_acp_session_with(stream, &BackendLaunch, log)` 按启动规格构造 `Command`（args/cwd/env_clear/envs），其余 WS↔stdio 转发与清理逻辑不变；日志只记后端 id，不记环境值。
- **HTTP 路由 `http.rs`**：`GET /api/backends`；`POST /api/backends/{save,delete,select,set-default,test,env/set,env/clear,env/present,token/set,token/clear,token/present,discover,presets/probe,presets/resolve}`、`GET /api/backends/status`。全部要求客户端 Bearer token（401），先按 `Content-Length`（≤64KB）读体再鉴权；`discover` 返回 `[]`、`presets/probe` 返回 `[]`、`presets/resolve` 返回 400「暂不支持预设解析」；响应不包含任何凭据值。`GET /config.json` 鉴权后追加 `backends` 视图；`capabilities` 增补 `backends:true`。`/acp` 在鉴权后、升级前解析 `?backend=<id>`（缺省活动后端）为 `BackendLaunch`，未知/不支持类型返回 400 文本；每个 WS 独立子进程，互不共享。
- **前端**：新增 `ui/src/serverClient.ts`（从 `storedBootstrap()` 推导 HTTP origin 与 Bearer，统一 JSON 请求与错误回显）。`backendAdmin.ts` 的后端管理函数改为按 `isTauri()` 分派：桌面走原 `invoke`，浏览器走 `/api/backends*`（取消测试在浏览器为空操作；MCP/审计函数仍仅桌面）。`useBackendList.ts`：浏览器需 `capabilities.backends` 且会话 `status === "ready"`（bootstrap token 已落 sessionStorage）后才拉取；`platform/policy.ts`+`runtimeConfig.ts` 增加 `backends` 能力键，`ServerSettings` 能力清单显示「多后端」。`SettingsDialog` 服务器宿主放行「服务器」「后端」两个分区；`App.tsx` 命令面板同步；输入框「后端」选择器在 `multiBackendEnabled && backendList` 时显示（由既有 Composer 渲染 `<select aria-label="后端">`），选择后浏览器调用 `selectBackend` 成功后 `location.reload()` 重新连接；`BackendSettings.tsx` 改用 `testBackend/saveBackend`，在浏览器对选择/设默认/删除后重载，终端托管激活给出不支持提示；网页端暂隐藏协作模板、并行扇出与跨后端 handoff，避免调用仅桌面可用的池化路径；凭据说明文案改为按宿主中性的「本机凭据存储」。
- **测试**：`backends.rs` 4 个单元测试；`tests/server.rs` 新增 `backend_registry_routes_are_authenticated_and_keep_secrets_write_only`（401、保存/测试/凭据 present-only 与不回显、select/set-default/delete、重启后重载）与 unix WS 测试 `routes_each_websocket_to_the_requested_backend_concurrently`（active 与 `?backend=ext-a` 同时连接、回复分别带 `tag:ws-multi`/`tag:ext-a`、未知 backend 400）；前端新增 `backendAdmin.remote.test.ts`（4 用例）。
- **T023 增量（2026-12-29，实时测试与预设/发现）**：`backends.rs` 新增 `PRESETS`（9 个预设：goose、claude-code、codex、gemini、kimi、qwen-code、qoder、codebuddy、antigravity，与 `ui/src/backendPresets.ts` 的 id/命令/参数一致）与 `find_in_path`（PATH 探测，Windows 兼容 exe/cmd/bat）；`probe_presets()` 返回各依赖 token 的 `{token,available,resolved}`；`discover()` 返回 `DiscoveredBackend` 数组（`presetId/label/command/args/available/group/resolved/dependencies/minVersion/surface/authHint/sourceUrl/verified`，`group` 按已配置/可用/缺依赖/未找到分类）；`resolve_preset(id)` 依赖齐备时返回解析后的 `{command,args}`，缺依赖或未知预设返回 400 文本。`test()` 改为 `test(raw, workspace)`：未确认指纹仅静态检查；已确认指纹且校验通过时对 stdio 后端调用 `launch_for_profile` 启动，经管道发送单条 ACP `initialize`（5 秒预算、stdout 线程 + mpsc recv_timeout、stdin 写入后关闭由进程 EOF 自行处理，结束必 kill+wait），解析 `result` 的 `agentInfo`/`protocolVersion`/`agentCapabilities` 返回 `live`、`reason`、`elapsedMs`；`launch()` 拆为「取活动/指定 profile」+ `launch_for_profile`（凭据读取仍加锁）。HTTP `dispatch_backends` 的 `test/discover/presets/probe/presets/resolve` 改接新方法。单测新增 `live_test_reads_agent_info_from_a_confirmed_stdio_backend`（假 ACP 脚本返回 `agentInfo{name:"fake-agent",version:"1.2"}`），现为 28 单元 + 11 集成。
- **T023 增量 2（2026-12-29，ws:// WebSocket 外部后端）**：`ws.rs` 把 `read_frame` 抽成带 `require_mask` 的内部实现，新增 `read_server_frame`（上游服务端帧可无掩码/带掩码）与 `write_masked_frame`（OsRng 生成 4 字节掩码，客户端帧）；`backends.rs`：`BackendTransport::WebSocket` 保存时校验 `ws://`/`wss://` URL 与 `tokenRef`，`select`/`launch` 只接受 `ws://`（`wss://` 返回「当前无 TLS 客户端」错误），`BackendLaunch` 增加 `websocket: Option<(url, token)>`（token 取自 `backend-secrets.json` 的 `token` 映射）；`bridge::run_acp_websocket(browser, url, token, log)` 手工完成上游握手（16 字节随机 Key、`Sec-WebSocket-Accept` 校验、可选 `Authorization: Bearer <token>`），两条线程分别转发 browser→upstream（掩码文本帧/关闭/ping→pong）与 upstream→browser（文本/分片重组/关闭/心跳），任一端关闭即 shutdown 另一端并 join；`http.rs` 的 `/acp` 在 `launch.websocket` 存在时走该桥。已知：无 TLS（`wss://` 不可用）、未做上游握手的代理环境变量支持、未新增上游 WS 集成测试（已用临时 Node `ws` 假上游做端到端手工验证：`initialize` 应答 `tag:"upstream-ws"`）。
- **已知限制/后续（T023 保持未完成）**：`wss://` 上游（需 TLS 客户端）、SSH/终端托管后端未支持；服务器端 `select` 与 `set-default` 都写 `activeId`，无独立默认后端；网页端多后端并行扇出/协作模板/跨后端 handoff 未放开；切换后端采用整页重载（会回到初始工作区并清空当前会话视图）；外部后端不继承内置 goose 的工作区信任/命令策略/脱敏补丁（`siduo-serve` 已继承服务器环境变量用于 bundled）；发现向导只按 PATH 探测依赖、无版本门槛校验与认证提示。

### 5.5 M3 第二切片：只读 Git 面板（FR-022，2026-12-29 已实现）

- **服务端 `git.rs`（新增）**：`status(workspace)` 以 `git -C <ws> rev-parse --abbrev-ref HEAD` 取分支（失败为空串），`git status --porcelain=v1 -z` 解析为 `{branch, files[{path,indexStatus,worktreeStatus,untracked,conflicted}], truncated}`（最多 500 个文件，输出上限 8 MiB）；`log(workspace, limit)` 用 `git log --no-show-signature --max-count N --pretty=format:%H%x1f%h%x1f%s%x1f%an%x1f%ar --`（N 默认 30、clamp 1–100）解析为提交数组；`diff(workspace, path, staged)` 校验相对路径（拒绝空、`/` 开头、`-`、`..`/根/前缀组件），执行 `git diff --no-ext-diff --no-textconv --unified=3 [--cached] -- <path>`，超过 1 MiB 截断并附 `… diff truncated at 1048576 bytes`。所有 git 命令带 `GIT_TERMINAL_PROMPT=0`，cwd 由 `-C` 指定；当前实现未加桌面端的 30 秒读超时（切片限制）。
- **HTTP `http.rs`**：`POST /api/git/status`、`/api/git/log`、`/api/git/diff`（Bearer 鉴权；未鉴权 401；仅作用于 `current_workspace(state)`，不接受客户端传 workspace）；`capabilities` 增补 `git: true`（`workspaceFiles`/`fileSearch` 仍 false）。
- **前端**：新增 `ui/src/gitAdmin.ts`（`gitStatus/gitLog/gitDiff` 按 `isTauri()` 分派 `invoke` 或 `/api/git/*`，导出 `GitStatus/GitFileStatus/GitCommit` 类型）；`GitPanel.tsx` 改用这三个函数，能力门从 `desktop` 改为 `getPlatformCapabilities().git`（无能力时仍显示原「Git 面板仅在桌面端可用」提示），其余分组/diff 渲染不变；`platform/policy.ts`/`runtimeConfig.ts` 增 `git` 能力键；`ServerSettings` 能力清单显示「Git 面板」；i18n 新增「Git 面板」英文。网页端分支探测（App 的 `workspace_git_branch` 徽标）仍只在桌面执行，GitPanel 自身显示分支。
- **测试**：`git.rs` 2 个单元测试（临时 git 仓库验证 status/log/diff 与非法路径拒绝；无 git 时跳过）；前端 `gitAdmin.remote.test.ts`（2 用例）。现有 GitPanel/RightDock 测试保持通过。
- **限制/后续**：只读（无 stage/commit/checkout/分支切换）；仅当前工作区；无桌面端 30 秒超时与 64 KiB stderr 上限细节；文件树/读写/搜索仍待 M3 后续切片。

### 5.6 M3 第三切片：文件树只读浏览、文本预览与文件名搜索（FR-023，2026-12-29 已实现）

- **服务端 `files.rs`（新增）**：`workspace_root` 规范化工作区；`resolve_within(root, relative)` 拒绝绝对路径/根/前缀/`..` 组件与空字节，`canonicalize` 后再次校验 `starts_with(root)`（防符号链接逃逸）。`list`：读目录、跳过符号链接与 `IGNORED_DIRS`（`.git`/`node_modules`/`target`/`dist`/`build`/`.venv`/`__pycache__` 等）/`IGNORED_FILES`，最多 500 项，路径用 `/` 分隔，目录优先再按名称小写排序；`read_text`：必须普通文件、≤ 200 KB、UTF-8；`meta`：`kind` 仅 `markdown`（.md/.markdown）或 `text`（其余，mime `text/plain`），带 `size`/`mtimeMs`（Web 不支持图片/媒体/HTML 预览，统一当文本读取，非 UTF-8 会在读取时报错）；`search`：栈式遍历（跳过忽略目录与符号链接，访问 ≤ 5000 项/结果 ≤ 100 条），文件名大小写不敏感匹配，排序返回相对路径。2 个单测。
- **HTTP `http.rs`**：`POST /api/files/{list,read,meta,search}`（Bearer 鉴权；未鉴权 401；仅当前工作区；请求体 `relative`/`query`）；`capabilities.workspaceFiles=true`、`fileSearch=true`（`main.rs` 注册 `mod files`；`runtime_config` 单测同步）。
- **前端**：新增 `ui/src/fileAdmin.ts`（`listWorkspaceDir/readWorkspaceFile/readWorkspaceFileMeta/searchWorkspaceFiles`，按 `isTauri()` 走 `invoke` 或 `/api/files/*`）；`remoteAdmin.scopedListDir` 改用 `listWorkspaceDir`（远程分支保留）；`filePreview/registry.ts` 在检测到已配对浏览器引导（`storedBootstrap() !== null`）时，`loadText` 走 `readWorkspaceFile`、`readFileMeta` 走 `readWorkspaceFileMeta`（桌面与未配对 jsdom 测试保持 Tauri 路径）；`useFilePreview.ts` 对非 Tauri 但 `capabilities.workspaceFiles` 的宿主放行；`App.tsx` 的 `searchFiles` 改用 `searchWorkspaceFiles`；`serverClient.ts` 新增 `browserHost()`（`storedBootstrap() !== null`）。`WorkspaceTree.tsx`：浏览器不启动 Tauri watcher（退化为 5 秒轮询刷新）；新建文件/文件夹、重命名、删除按钮与右键菜单项在网页端禁用并显示提示「网页端当前为只读浏览，新建、重命名与删除不可用」（i18n 已补英文）；`FilePreview.tsx` 的「编辑」按钮在网页端禁用；`NewProjectDialog` 的「选择目录…」仅在桌面启用（原依 `workspaceFiles`）。
- **测试**：`files.rs` 单测（列出/读取/元信息/搜索/忽略目录/越界与 200 KB 拒绝）→ 32 单元 + 11 集成；前端 `filePreview/registry.test.ts` 等受影响的 7 个测试文件全部通过（98 用例）；UI 全量 295 文件 / 2465 用例通过（3 skipped）+ 构建成功。
- **限制/后续**：只读（新建/重命名/删除/保存未开放）；仅文本/Markdown 预览（图片、音视频、HTML 预览未支持）；`attachMention`（把文件作为上下文附加）与 `searchMentions` 仍仅桌面执行；文件树刷新为 5 秒轮询而非推送；搜索仅文件名、无内容搜索与符号索引。
- **T030 增量（2026-12-29，文件写操作）**：`files.rs` 新增 `create_entry`（父目录 `ensure_parent_within` 规范化并校验在根内；`create_dir`/`create_new(true)`；已存在报错）、`rename_entry`（源 `resolve_within`、目标父目录在根内、不得覆盖已存在、不得重命名根）、`delete_entry`（不得删除根，目录 `remove_dir_all`）、`write_text`（≤8 MiB、目标不得是目录、已有文件 canonical 校验仍在根内）；`http.rs` 新增 `/api/files/create|write|rename|delete`（Bearer 鉴权、仅当前工作区、`content` 必须为字符串）；`capabilities.workspaceWrite=true`。前端 `fileAdmin.ts` 新增 `writeWorkspaceFile/createWorkspaceEntry/renameWorkspaceEntry/deleteWorkspaceEntry`；`WorkspaceTree` 的新建/重命名/删除改用这些函数，写锁定条件变为 `isRemote || (browserHost() && !capabilities.workspaceWrite)`；`FilePreview` 的「编辑」按钮同一条件；`App.saveFile` 改用 `writeWorkspaceFile`；`policy/runtimeConfig/ServerSettings` 增加 `workspaceWrite` 能力键与「编辑与写入」文案。单测新增 `creates_renames_writes_and_deletes_inside_the_workspace`（33 单元 + 11 集成）。

### 5.7 Git 分支查看与切换（FR-025，2026-12-29 已实现）

- **服务端 `git.rs`**：`branch()`（`rev-parse --abbrev-ref HEAD`，失败返回 `null`）、`branches()`（`{current, branches}`，`for-each-ref --format=%(refname:short) refs/heads`；非 git 仓库返回 400「当前工作区不是 git 仓库」）、`checkout(branch)`（`valid_branch_name`：非空、≤255、无首尾空白、不以 `-`/`/` 开头、不以 `/` 或 `.lock` 结尾、不含 `..`/`@{`、仅 `[A-Za-z0-9._/-]`；执行 `git checkout <branch>`，失败返回 stderr）；单测 `lists_branches_and_switches_them`（建 `feature` 分支、列出、切换、拒 `--force` 与不存在分支）→ 34 单元 + 11 集成。`http.rs` 的 `dispatch_git` 增加 `/api/git/branch|branches|checkout`（`checkout` 缺 `branch` 字段返回 400；未鉴权 401）。
- **前端**：`gitAdmin.ts` 新增 `gitBranch/gitBranches/gitCheckout`（桌面 `workspace_git_branch/workspace_git_branches/workspace_git_checkout`，浏览器 `/api/git/*`）；`BranchChip.tsx` 改用 `gitBranches/gitCheckout`；`App.tsx` 的分支探测 effect 条件由 `isTauri()` 改为 `getPlatformCapabilities().git` 并调用 `gitBranch`，使网页端打开会话后出现分支控件；`BranchChip.test.tsx` 的 tauri mock 补 `isTauri: () => true`。
- **验证**：HTTP（启动 token `7eb3…`）`branch` 200 `master` → `branches` 返回 `{branches:["master","web-branch"], current:"master"}` → `checkout web-branch` 后 `branch`=`web-branch` → 切回 `master`；`checkout --force` 400「分支名不合法」；未鉴权 401。浏览器打开一个会话后分支控件显示 `master`，点击列出 `master`/`web-branch`，选 `web-branch` 后控件变为 `web-branch`，再切回 `master`。

### 5.8 网页端图片预览（FR-026，2026-12-29 已实现）

- **服务端 `files.rs`**：`meta` 扩展为按扩展名识别 `png/jpg/jpeg/gif/webp/bmp/svg/ico/avif` → `kind:"image"` + 对应 MIME；新增 `read_image(workspace, relative)`（`resolve_within` 防越界；普通文件 ≤ 20 MB；仅上述图片扩展名；读取字节后 `base64` 编码返回 `data:<mime>;base64,...`）；单测 `reports_and_reads_image_files_as_data_urls` → 35 单元 + 11 集成。`http.rs` 的 `handle_files` 增加 `/api/files/image`（Bearer 鉴权、仅当前工作区；非图片/越界返回 400）。
- **前端**：`fileAdmin.ts` 增加 `readWorkspaceImage`（桌面 `read_workspace_image`，浏览器 `/api/files/image`）；`filePreview/registry.ts` 的 `loadImage` 在 `browserHost()`（存在配对 bootstrap）时改走服务端 data URL（不再只有远程才跳过），其余 provider 路径不变。
- **验证**：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` 35 单元 + 11 集成全过；UI `filePreview/registry.test.ts`、`FilePreview.test.tsx`、`i18n.test.ts` 68 用例通过；`npm --prefix ui run build` 成功。演示 workspace 放入 1×1 红 PNG `demo.png`（70 字节）后，浏览器（启动 token `8caa…`）在右栏「文件」点击 `demo.png`，页面出现 `alt="demo.png"`、`src` 以 `data:image/png;base64,iVBOR...` 开头的 `<img>`，无错误提示。
- **限制/后续**：图片以完整原图 data URL 返回（不做桌面端的 `maxDimension` 缩放/缩略图，>20 MB 拒绝）；HTML/音视频预览、mention 附件、内容搜索、符号索引仍待后续切片。

### 5.9 M2 收尾：独立默认后端与切换后保留视图（FR-027，2026-12-29 已实现）

- **服务端 `backends.rs`**：`BackendsFile` 增加 `defaultId`（`Option<String>`，serde default/skip none，兼容无该字段的旧 `backends.json`）。`load` 时若 `defaultId` 指向内置或已存 profile，则 `active_id = defaultId`（启动回到默认后端）；若缺省/非法，则 `default_id = Some(active_id)`。`list_from` 返回 `defaultId`（缺省 `activeId`）。`set_default(id)` 单独实现：校验存在与传输类型（bundled/stdio/`ws://`）后只写 `default_id` 并持久化，不动 `active_id`；`select(id)` 仍只写 `active_id`；`delete(id)` 若删的是默认后端，默认回退到删除后的 `active_id`（常常是 bundled）。集成测试 `backend_registry_routes_...` 更新为断言 `set-default bundled` 后 `activeId=ext-a, defaultId=bundled`。
- **前端**：`BackendListView` 增 `defaultId?`；`BackendSettings` 计算 `defaultId = list?.defaultId ?? activeId`，内置与外部卡片在「活动中」之外显示「默认」徽标（仅当列表带 `defaultId`，桌面端没有该字段、界面保持原样），`设为默认后端` 按钮在已是默认时禁用；`makeDefault` 在网页端不再重载（只 `refresh()`）；`activate`/`remove` 在网页端调用 `reloadPreservingWorkspace(workspace)`（`serverClient.ts` 新增：把当前工作区写回 `sessionStorage["siduo.bootstrap"].cwd` 后再 `location.reload()`），`App.tsx` 输入框下拉切换后端同样改用它，从而重载后回到切换前的工作区并由最近会话记录尽量恢复当前会话。
- **验证**：WSL `cargo fmt`/`clippy -D warnings` exit 0；`cargo test` 35 单元 + 11 集成全过；UI 相关（`BackendSettings`/`backendAdmin.remote`/`i18n`/`useBackendList`）78 用例通过；`npm --prefix ui run build` 成功；演示服务（启动 token `c033…`）`GET /api/backends` 初始 `activeId=defaultId=bundled`；`set-default goose-ext` → `activeId=bundled, defaultId=goose-ext`；`set-default bundled` → 两者均 `bundled`。
- **限制**：切换后端仍是整页重载（只是保留工作区与会话记录）；「新线程默认后端」在服务器上等同于启动/重载后新 `activeId`，不改变已建立连接的旧会话后端；发现向导版本门槛、`wss://`、SSH/终端后端、网页端并行扇出/协作模板/跨后端 handoff 仍未做。

### 5.10 设置对等第一切片：网页端共享客户端设置（FR-028，2026-12-29 已实现）

- **分区白名单**：`SettingsDialog.tsx` 新增导出常量 `SERVER_SETTINGS_SECTIONS: ReadonlySet<Section>`，第一切片为 `server/backends/general/theme/keyboard/chat/features/autonomy/workflows/metrics/collaboration`；第二切片（§5.12）追加 `recipes/skills/extensions/apps/bundles/diagnostics/logs`，当前共 18 项（含 collaboration）。服务器宿主（`!getPlatformCapabilities().desktop`）只过滤掉不在白名单内的分区；`collaboration` 在两种宿主都由 `useFeature("MultiBackend")` 统一门控（原桌面分支的该判断提到 if/else 之外）。桌面端其余逻辑不变（仍隐藏 `server`，按既有特性隐藏 `backends`/`remote-workspace`）。
- **为何这些分区能在网页端工作**：`GeneralSettings` 的窗口尺寸逻辑有 `desktop` 守卫（浏览器直接 return）；`ThemeSettings`/`KeyboardSettings` 只用浏览器存储与主题状态；`ChatSettings` 的语音相关命令有 `desktop` 守卫并在网页端显示「语音输入设置仅在桌面端可用」，其余偏好为本地存储；`FeatureSettings` 的 `syncFeatureFlagsToBackend()` 在非 Tauri 时空操作，开关本地生效；`AutonomySettings` 通过 ACP 会话的 `listTools`/`setToolPermissions`/模式接口工作；`WorkflowSettings` 的定义与运行记录以 localStorage 为准（`workflowStore` 的 `read_app_store/write_app_store` 失败被 catch 并回退 localStorage）；`MetricsPanel` 读本地 `localStorage` 指标；`CollaborationSettings` 走 store 的协作动作与本地模板/运行记录。
- **命令面板**：`App.tsx` 的 `SETTINGS_SECTIONS.filter(...)` 在非桌面宿主改为 `SERVER_SETTINGS_SECTIONS.has(section.id)`，与对话框一致。
- **测试与验证**：`SettingsDialog.server.test.tsx` 改为断言第一切片的明确分区可见（含协作模板默认开启）、`模型/远程配对` 不可见；实测服务器模式设置导航为 11 项：服务器、通用、主题、快捷键、后端、功能开关、聊天、协作模板、工具权限、工作流、本地指标；逐个点击后端/主题/通用/聊天/功能开关/工具权限/工作流/本地指标/服务器均显示内容且无「操作失败/unauthorized/TypeError」。第二切片后的 18 项与实测见 §5.12。
- **限制**：第二切片后仍隐藏的分区为 模型、工作区信任、定时计划（goose-acp 1.64.0 不支持 schedules/list）、子代理、Agent、提示词、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对、关于；网页端功能开关只影响当前浏览器本地，不写服务器 `config.json.features`。

### 5.11 配对会话跨重启保持与失效提示（FR-029，2026-12-29 已实现）

- **服务端 `auth.rs`**：`client_tokens` 从 `HashSet<String>` 改为 `VecDeque<String>`（保序，便于淘汰最旧）；`Auth` 增加 `store_path: Option<PathBuf>`；新增 `Auth::with_store(launch_token, max_clients, store_path)`，启动时读取 `clients.json`（只接受 64 位十六进制 token、去重、超出 `max_clients` 取最后 N 个；文件缺失/损坏则从空表开始，不阻塞启动）。`issue_client_token` 在容量已满时 `pop_front` 淘汰最旧 token 再追加，成功后把 `{version:1, tokens:[...]}` 写入文件（Unix 上 `chmod 0600`；失败只记 warning 不阻断配对）。启动 token 仍每次启动由 `generate_token()` 新生成，不持久化也不被旧 token 替代。`Auth::new` 仅测试使用，标 `#[cfg(test)]`。`main.rs` 改用 `Auth::with_store(launch_token, 128, config.data_dir.join("clients.json"))`。
- **前端 401 提示**：`serverClient.ts` 的 `serverRequest` 在 `response.status === 401` 时抛出 `translate("访问令牌已失效，请重新打开服务器启动时打印的访问链接")`（i18n 英文同步），其他状态仍保留服务端 `error` 文案。`ui/src/serverClient.test.ts` 新增两条用例（401 可操作提示、400 保留原错误）。
- **验证**：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` → **36 单元 + 11 集成全过**（新增 `client_tokens_survive_a_restart_and_oldest_are_evicted`：重启后旧配对 token 仍有效、超容量淘汰最旧、损坏文件回退空表）；`cargo build --release` 成功。HTTP 实测：配对 L1 得到 C1 → 重启（启动 token 变为 L2）→ C1 调 `GET /api/backends` 仍 200（`activeId=defaultId=bundled`，profiles `bundled/claude-code/codex/goose-ext`），伪造 token 401；`clients.json` 权限 `-rw-------`（180 字节，3 个 token）。浏览器实测：第二次重启后在同一标签页打开**不带 token 的地址** `http://172.27.253.236:8792/?again=1`，页面自动连上，设置仍有 11 个分区，后端页无 `unauthorized`。
- **安全说明**：客户端 token 现与后端凭据同放在服务器数据目录（0600），有效期跨越服务重启，直到被淘汰或文件删除；启动 token 仍每次启动新生成、只印在启动 URL 中、不落盘（启动时同样通过 `log.add_secret` 登记脱敏）。

### 5.12 设置对等第二切片：日志接口与 ACP 扩展型设置分区（FR-030，2026-12-29 已实现）

- **服务端 `logs.rs`**（新增 `mod logs;`）：`LogFile { name, size, day }`（camelCase）；`list(data_dir)` 读 `<data-dir>/logs` 下以 `.log` 结尾的普通文件（目录缺失返回空数组），按修改日（mtime/86400）倒序、名称升序；`read(data_dir, name, max_bytes)` 只接受纯文件名（非空、≤200、无 `/` `\`、无 `..`、以 `.log` 结尾），读取尾部 `max_bytes`（≤1,000,000，超过从第一个完整行开始），非法名报「无效的日志文件名」；`clear(data_dir)` 对每个文件以写+截断方式清空（保留 LogSink 已打开的追加句柄，下一次写入仍落在同一路径）。单测 `lists_reads_and_clears_logs`（列表/尾部读/非法名/截断后继续写）与 `missing_logs_directory_is_empty`。
- **HTTP 路由**：`http.rs` 在鉴权路由匹配新增 `("POST", p) if p.starts_with("/api/logs/")` → `handle_logs`（与 files 相同：先按 Content-Length 读完 body、Host/Origin 栅栏、Bearer 校验、64KB 上限、401 `{"error":"unauthorized"}`）；`/api/logs/list`、`/api/logs/read`（`name`、`maxBytes` 可选）、`/api/logs/clear`。
- **前端日志传输**：`ui/src/logs.ts` 改为 `isTauri()` 时走桌面 `list_logs/read_log/clear_logs`，否则 `serverRequest("/api/logs/…", { body: … })`；`LogSettings.tsx` 移除「诊断日志仅在桌面端可用」门控与 `getPlatformCapabilities` 依赖，两宿主都自动刷新加载。
- **ACP 扩展型分区开放**：goose-acp 1.64.0 的 `initialize` 声明 `agentCapabilities._meta.goose`（`recipeParameterScopes` 标记），因此 `useCapability` 对 recipes/skills/extensions/apps/diagnostics 等 goose 扩展返回 `on`，store 的 `listRecipes/saveRecipe/listSkills/listExtensions/listApps/exportApp/getDiagnostics` 在非 Tauri 宿主走 `conn.*`（ACP `_goose/unstable/*` 方法）而不是桌面宿主库。`SERVER_SETTINGS_SECTIONS` 追加 `recipes/skills/extensions/apps/bundles/diagnostics/logs`。
- **网页端 UI 守卫**：
  - `SkillSettings.tsx`：`LibrarySettings`（技能投影矩阵，直接 `invoke("library_list"/"library_plan")`，桌面文件系统语义）与「测试触发」块（`start_skill_probe`/`stop_skill_probe` 是桌面命令）仅在 `getPlatformCapabilities().desktop` 时渲染；`fetchCollection` 原已有桌面守卫。
  - `BundleSettings.tsx`：「从 catalog 导入」块（`fetch_remote_text` 是桌面命令）仅在桌面渲染；本地导出/导入走 store（ACP skills/recipes 导出导入），桌面/网页一致。
  - `DiagnosticsSettings.tsx`：导出诊断包在网页端用 `Blob` + `<a download>` 下载 `siduo-diagnostics-<stamp>.json`，桌面仍走 `save_file_as`；`AuditUsagePanel` 在非 Tauri 时早退（原来就有）。
- **定时计划暂不开放**：实测网页端定时计划页报「当前后端不支持定时计划」——goose-acp 1.64.0 未实现 `_goose/unstable/schedules/list`（`safeRequest` 报 unsupported，`gooseAction` 抛本地化错误），故 `schedules` 保留隐藏，待服务端自带调度或 goose-acp 支持后再开放（补引擎侧计划任务）。
- **测试与验证**：WSL `cargo fmt` / `clippy --all-targets -- -D warnings` exit 0；`cargo test` **38 单元 + 11 集成全过**；`cargo build --release` 成功。UI 相关（SettingsDialog.server、LogSettings、SkillSettings、BundleSettings、DiagnosticsSettings、i18n）各轮通过，全量 297 文件 2479 用例通过、`npm --prefix ui run build` 成功；Windows 服务端 36 单元 + 8 集成通过。HTTP（启动 token `7cf5…`）：`/api/logs/list` 200 返回 `[{day:20816,name:"siduo-serve.log",size:57469}]`、`/api/logs/read` 200（310 字符尾部）、未鉴权 401、`../etc/passwd.log` 400「无效的日志文件名」。浏览器（ego）：设置导航 18 项（服务器、通用、主题、快捷键、后端、功能开关、聊天、协作模板、工具权限、技能、扩展、配方、工作流、集合包、应用、日志、诊断、本地指标）；逐个打开 技能/配方/扩展/应用/集合包/日志/诊断 无报错（技能页报错在隐藏 LibrarySettings 后消失）；集合包显示导出/导入（无 catalog 块）；诊断显示「后端契约版本：1.0.0」，点「生成摘要」成功显示 `模型：openai / deepseek-flash linux · x86_64 · 扩展：tom, summon, Extension Manager, developer · CLI 0 · LLM 0 错误 没有错误`。
- **仍未开放（14）**：模型、工作区信任、定时计划、子代理、Agent、提示词、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对、关于。原因：依赖桌面宿主命令（模型/凭据、工作区信任、提示词覆盖、团队资产与 MCP 注册表、Hooks 原生注册、隐私规则后端重载、文件快照、SSH 远程工作区、配对/本地控制、updater 与桌面诊断）或服务端尚未实现对应路由；属于 M4–M6 后续。

### 5.13 设置对等第三切片：提示词与关于（FR-031，2026-12-29 已实现）

- **服务端 `prompts.rs`**：`PROMPTS: [(&str, &str, &str); 10]` 的 name/description 与桌面 `engine_settings.rs` 一致，内置内容用 `include_str!("../../desktop/src-tauri/prompts/<name>")` 直接复用桌面 crate 的同一组文件（单一真源）。`config_dir()`：优先 `XDG_CONFIG_HOME/goose`，否则 `$HOME/.config/goose`（goose 自身的 `Paths::config_dir()/prompts` 约定；Linux 服务端）。`list(config_dir)` 返回 10 个 `PromptFile { name, description, content, customized }`（覆盖文件存在且 ≤1 MiB 时 `customized=true`）；`save` 校验 name 在白名单、content ≤1 MiB（否则「提示词超过 1 MiB」），写 `<config>/prompts/<name>`；`reset` 删除覆盖文件，缺失视为成功；未知模板名报「不支持的提示词」。单测 `lists_builtins_and_round_trips_overrides`、`rejects_unknown_names_and_oversized_content`。
- **HTTP**：`http.rs` 新增 `("POST", p) if p.starts_with("/api/prompts/")` → `handle_prompts`（鉴权、body 上限与 JSON 校验同 files）：`/api/prompts/list`（body 可为空）、`/api/prompts/save`（`name`+`content`）、`/api/prompts/reset`（`name`）。未鉴权 401。
- **前端**：新增 `ui/src/promptAdmin.ts` 的 `listPrompts/savePrompt/resetPrompt`（`isTauri()` 时走桌面 `list_prompts/save_prompt/reset_prompt`，否则 `serverRequest("/api/prompts/…")`）；`PromptSettings.tsx` 改用它，移除「浏览器模式无法编辑提示词」早期返回与 `getPlatformCapabilities` 门控；`PromptSettings.test.tsx` 的「仅桌面」用例改为浏览器宿主走 `/api/prompts/list` 的断言。
- **关于（about）**：`SettingsDialog.tsx` 的 `AboutSettings` 版本号 effect 在非桌面宿主改为 `fetch("/config.json")` 读 `version`（失败静默）；「数据目录/后端目录/后端日志/SSH 可执行文件/打开目录/复制诊断信息/Provider Key」等桌面专属行仅在 `getPlatformCapabilities().desktop` 时渲染，保留「运行环境」「后端契约版本」与仓库/发布/反馈链接；「检查更新」保留（`installNativeUpdate` 原本仅在桌面且 `installable` 时渲染）。
- **白名单**：`SERVER_SETTINGS_SECTIONS` 追加 `prompts`、`about`，网页端共 20 个分区。
- **验证**：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` **40 单元 + 11 集成全过**；`cargo build --release` 成功。UI 相关（SettingsDialog.server、SettingsDialog、PromptSettings、i18n）通过；`npm --prefix ui run build` 成功。HTTP（启动 token `3b44…`）：`/api/prompts/list` 未鉴权 401；带 token 200 返回 10 个模板（`system.md`、`compaction.md`、`compaction_summary.md`、`compaction_request.md`…，customized 为空）；保存 `evil.md` 400「不支持的提示词」；保存 `session_name.md`=`__siduo_test_override__` 后 customized=true 且内容为覆盖值；reset 后 customized=false 且内容恢复为内置开头 `Generate a short title for thi…`，随后 `~/.config/goose/prompts/` 为空目录。浏览器（ego）：设置导航 20 项；提示词页「10 个模板」、列出 `system.md` 等，点「编辑」后 textarea 出现且值以 `You are a general-purpose AI agent calle…` 开头，无报错；关于页显示 `司舵 0.6.1`、运行环境 `0.6.1`、后端契约版本 `1.0.0` 与 GitHub/发布/反馈链接，无「数据目录」行、无报错。
- **仍未开放（11）**：模型、工作区信任、定时计划、Agent、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对（子代理已于 §5.14 开放）。

### 5.14 设置对等第四切片：子代理定义（FR-032，2026-12-29 已实现）

- **服务端 `claude_agents.rs`**（`apps/server/Cargo.toml` 新增 `serde_yaml = "0.9"`，WSL 缓存已有 0.9.34 可离线构建）：与桌面同名模块同构的解析与校验——`frontmatter/body_text`、`split_list/string_list`（支持逗号/空格分隔及 `Bash(git status:*)` 括号内空格）、`read_agent`、`collect_from_dir`、`list_in(workspace, home)`（项目覆盖同名全局、按名排序、≤500）、`validate_agent_input`（名称/描述/模型/工具长度与字符校验）、`slug_name`、`render_agent_text`（保留表单未持有的 frontmatter 字段）、`agent_file_in_dir`（canonicalize 后必须位于目标 `.claude/agents` 目录内且是 `.md` 普通文件）、`create_in/update_in/delete_in`（全局根 `$HOME/.claude/agents`，项目根 `<workspace>/.claude/agents`；更新/删除要求目录已存在）。单测 `creates_reads_and_deletes_an_agent`、`project_agents_shadow_global_and_rejects_duplicates_and_escapes`。
- **HTTP**：`http.rs` 新增 `("POST", p) if p.starts_with("/api/agents/")` → `handle_agents`（鉴权、body 上限与 JSON 校验同 files；workspace 取 `current_workspace(state)`，home 取 `$HOME`）：`/api/agents/list`、`/create`（`input`）、`/update`（`path`、`global`、`input`）、`/delete`（`path`、`global`）。错误 400 中文原因。
- **前端**：新增 `ui/src/claudeAgents.ts`（`listClaudeAgents/createClaudeAgent/updateClaudeAgent/deleteClaudeAgent`：`isTauri()` 走桌面 `list_claude_agents/native_agent_create/native_agent_update/native_agent_delete`，否则 `serverRequest("/api/agents/…")`）；`ClaudeAgentSettings.tsx` 改用上述函数并去掉 `getPlatformCapabilities().desktop` 门控（含「仅桌面版可读取代理定义」提示与新建按钮条件）；白名单追加 `subagents`。
- **验证**：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` **42 单元 + 11 集成全过**；`cargo build --release` 成功。UI 相关（SettingsDialog.server、ClaudeAgentSettings、i18n）15 用例通过；`npm --prefix ui run build` 成功。HTTP（启动 token `c533…`）：`/api/agents/list` 未鉴权 401；带 token 初始 `[]`；创建 `Demo Reviewer`（tools `["Read","Grep"]`）200，文件为 `<workspace>/.claude/agents/demo-reviewer.md`；重复创建 400「同名代理定义已存在：Demo Reviewer」；update 200；list 可见；delete 200 后 list 为 `[]`、文件已删除。浏览器（ego）：设置 21 个分区；子代理页显示「新建代理」，新建表单（代理名称/描述/工具/指令内容）填写并保存后卡片 `Browser Test Agent` 出现，删除确认后卡片消失并显示「已删除代理“Browser Test Agent”」、空态恢复，全程无报错。
- **仍未开放（11）**：模型、工作区信任、定时计划、Agent、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对。
### 5.15 设置对等第五切片：Agent 引擎设置（FR-033，2026-12-29 已实现）

- **服务端 `engine_settings.rs`**：`include_str!("../../../ui/src/settings/engine.json")` 复用桌面同一份设置清单（`SettingDef { key, field, #[serde(rename="type")] kind, min, minExclusive, max, values }`）；`config_path()` 为 `crate::prompts::config_dir()/config.yaml`（goose 配置目录，`$XDG_CONFIG_HOME/goose` 或 `~/.config/goose`）；`read_config_text` 对缺失文件返回空配置、>1 MiB 报错；`read_value` 只认顶层键、去引号；`validate_setting_value` 与桌面同规则（int 最小值、number 开区间/上界、bool、url、enum、控制字符拒绝）；`update_setting_content` 删除顶层同名行后追加 `key: value`（空值即删除，保留换行风格）。单测 `reads_saves_and_clears_settings`、`validates_keys_and_values`。
- **HTTP**：`http.rs` 新增 `("POST", p) if p.starts_with("/api/engine/")` → `handle_engine`（鉴权、body 上限与 JSON 校验同 files）：`/api/engine/read`（body 可空）、`/api/engine/save`（`key`、`value`）。
- **前端**：新增 `ui/src/engineSettings.ts`（`readEngineSettings`/`saveEngineSetting`：`isTauri()` 走桌面 `read_engine_settings/save_engine_setting`，否则 `serverRequest("/api/engine/…")`）；`AgentSettings.tsx` 改用上述函数、移除「浏览器模式无法编辑引擎设置」早期返回；`has_typesafe_key` 在非桌面宿主返回 false 且不调用；TypeSafe API 密钥的输入框与「保存密钥/清除密钥」按钮用 `getPlatformCapabilities().desktop` 包裹（系统凭据库为桌面专属），其余字段（含 TypeSafe 端点 URL 等 `config.yaml` 键）网页端可编辑。白名单追加 `agent`。
- **验证**：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` **44 单元 + 11 集成全过**；`cargo build --release` 成功。UI 相关（SettingsDialog.server、AgentSettings、i18n）20 用例通过；`npm --prefix ui run build` 成功。HTTP（启动 token `b1e5…`，演示 `~/.config/goose/config.yaml` 原有内容为 `extensions: {}`）：`/api/engine/read` 未鉴权 401；带 token 返回 13 个字段且 `maxTurns` 为空；`NOT_A_SETTING` 400「不支持的设置项」；`GOOSE_AUTO_COMPACT_THRESHOLD=2` 400「设置值无效：GOOSE_AUTO_COMPACT_THRESHOLD=2」；保存 `GOOSE_MAX_TURNS=25` 与阈值 `0.35` 后读回一致；清空后读回空值、`config.yaml` 恢复为 `extensions: {}`。浏览器（ego）：设置 22 个分区；Agent 页显示「Agent 循环」与最大轮次/上下文窗口/压缩阈值/压缩词元上限/工具对压缩/截断值/重试超时/失败超时/停止钩子阻止上限、恢复默认设置、保存，无报错（「失败超时」为正常标签）。
- **仍未开放（10）**：模型、工作区信任、定时计划、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对。
### 5.16 设置对等第六切片：MCP 本地配置（FR-034，2026-12-29 已实现）

- **网页端行为**：`resolveMcpServers`（`store.ts`）在非 Tauri 宿主已走 `toAcpMcpServersForBackend(backendId)`：仅 `bundled` 后端继承浏览器 `localStorage` 的本地 MCP 配置（`siduo.mcpServers`，`mcp.ts` 的 `createVersionedStorage`），外部后端返回空列表（FR-017/AC-018 的防泄漏规则不变）；`session/new`/`session/load` 的 `mcpServers` 由 ACP 传给 goose-acp。测试连接沿用 `useAppStore.listTools`（ACP `tools` 扩展），网页端可用。
- **前端改动**：`McpSettings.tsx` 增加 `desktopHost = getPlatformCapabilities().desktop`；`{sharedLibrary && desktopHost ? <McpRegistrySettings /> : null}`（共享库依赖桌面 `mcp_registry_*`/`mcp_grant_*`/`mcp_secret_*`/`mcp_oauth_*` 命令）；提示文案条件由 `sharedLibrary` 改为 `desktopHost && sharedLibrary`；网页端追加 `role="note"` 说明「网页模式：这里的 MCP 配置保存在当前浏览器中，仅对内置 goose 后端生效。」（`i18n.ts` 补英文）。`SERVER_SETTINGS_SECTIONS` 追加 `mcp`。
- **测试**：`McpSettings.test.tsx` 顶部补 `vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true, invoke: vi.fn(async () => undefined) }))`（保留其桌面共享库断言）；新增 `McpSettings.web.test.tsx`（网页宿主：不渲染「MCP 注册与后端授权」、显示网页模式说明与「共享库未启用」文案）。
- **验证**：UI 相关（SettingsDialog.server、McpSettings、McpSettings.web、i18n）24 用例通过；`npm --prefix ui run build` 成功；`node scripts/check-specs.mjs` 0 findings；Windows 服务端与 UI 全量结果见本轮回复。浏览器（ego）：设置 23 个分区（新增 MCP 服务器）；MCP 页显示本地列表、无共享库块、有网页模式说明、无报错；页面内添加 `demo-mcp` 成功并写入 `localStorage["siduo.mcpServers"]`，移除确认后列表为空。
- **仍未开放（9）**：模型、工作区信任、定时计划、团队资产、Hooks、隐私、快照、远程工作区、远程配对。
### 5.17 设置对等第七切片：隐私脱敏规则（FR-035，2026-12-29 已实现）

- **服务端 `redaction.rs`**（`apps/server/Cargo.toml` 新增 `regex = "1.13.2"`，WSL 缓存已有）：`BUILTIN_PATTERNS` 与桌面 `redaction.rs` 的 10 条令牌正则一致；`rules_path()` 为 goose 配置目录（`crate::prompts::config_dir()`）下的 `redaction.yaml`；`normalize_patterns`（去空白、去重、≤50 条、每条 ≤500 字节、正则编译校验，错误文案与桌面一致）；`get`/`save`（YAML `{patterns:[...]}`，与桌面 `RedactionRules` 结构一致）/`preview`（文本 ≤100,000 字符，内置+规则逐个 `replace_all` 为等长 `*`）；`active_patterns()` 按文件大小/mtime 缓存内置+自定义规则，文件缺失或损坏回退内置；`redact_text` 供日志使用。单测 `builtin_and_custom_patterns_mask_text`、`rejects_invalid_rules`。
- **日志接入**：`logging.rs` 的 `LogSink::redact` 在替换完已登记密钥后调用 `crate::redaction::redact_text(&output)`，服务器日志同时应用内置令牌规则与 `redaction.yaml` 自定义规则。
- **HTTP**：`http.rs` 新增 `("POST", p) if p.starts_with("/api/redaction/")` → `handle_redaction`（鉴权、body 上限与 JSON 校验同 files）：`/api/redaction/get`、`/api/redaction/save`（`patterns`）、`/api/redaction/preview`（`text`、`patterns`）。
- **信号竞态修复**：`main.rs` 的 `signals::install()` 从打印启动信息之后移到之前。集成测试 `websocket::sigterm_closes_the_listener_and_exits` 在看到 `open:` 行后立即 `kill -TERM`；原先信号处理器尚未安装，进程被直接杀死（ExitStatus signal 15）或错过（deadline 失败）。提前安装后 3 次连续运行均通过。
- **前端**：新增 `ui/src/redactionAdmin.ts`（`getRedactionRules/saveRedactionRules/previewRedaction`：`isTauri()` 走桌面 `get_redaction_rules/save_redaction_rules/preview_redaction`，否则 `serverRequest("/api/redaction/…")`）；`PrivacySettings.tsx` 改用上述函数并移除「浏览器模式无法编辑脱敏规则」早期返回；「重启后端以生效」按钮仅桌面渲染；保存提示与「一行一条正则；…」提示在网页端改为对应文案（立即生效）；网页端新增说明「网页端：自定义规则保存后立即用于服务器日志脱敏；工具输出的脱敏仍以桌面端保护层为准。」（i18n 补 EN）。`SERVER_SETTINGS_SECTIONS` 追加 `privacy`；`PrivacySettings.test.tsx` 的「仅桌面」用例改为浏览器宿主用例并补 `serverRequest` mock。
- **验证**：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` **46 单元 + 11 集成连续 3 次全过**；`cargo build --release` 成功。UI 相关（SettingsDialog.server、PrivacySettings、i18n）15 用例通过 + `npm --prefix ui run build` 成功。HTTP（启动 token `ae8b…`）：`/api/redaction/get` 未鉴权 401；带 token 返回 `patterns:[]`、`builtin` 10 条、`path=/home/zuoyunlai/.config/goose/redaction.yaml`；`["("]` 400「第 1 条规则无效：regex parse error…」；保存两条规则后 preview 输出掩码且不含原文；恢复空规则后 `redaction.yaml` 为 `patterns: []`。浏览器（ego）：设置 24 个分区（新增隐私）；隐私页显示规则文件路径、「内置规则（10）」、网页端说明与「一行一条正则；网页端保存后立即生效。」，无「重启后端以生效」按钮，无报错。
- **说明**：工具输出经外部 goose-acp 的实时脱敏仍需保护层对等（M5/M6）；网页端日志脱敏已生效，页面文案已如实区分。
- **仍未开放（8）**：模型、工作区信任、定时计划、团队资产、Hooks、快照、远程工作区、远程配对。
### 5.18 设置对等第八切片：Hooks（FR-036，2026-12-29 已实现）

- **服务端 `hooks.rs`**：`HookInfo { source, event, matcher, kind, detail, command }`（camelCase）；`hook_paths(workspace, home)` 读 `workspace/.claude/settings.json`（来源「项目」）、`workspace/.claude/settings.local.json`（「项目（本地）」）与 `$HOME/.claude/settings.json`（「用户」）；`collect_from_file` 展开 `hooks.<event>[].hooks[]` 的 action（command/http/mcp_tool/prompt/agent），`detail` 截断 160 字符加 `…`，`command` 保留全文；结果按来源/事件/detail 排序。`validate_hook_fields` 同桌面规则（事件 1–64 位 ASCII 字母数字/下划线；matcher ≤512 字符无控制符；command 非空 ≤4096 字符无控制符）；`add_hook_to_value`/`delete_hook_from_value` 与桌面同构（同 event+matcher 复用规则追加 action；删除空 action 后移除空规则）；`ensure_claude_dir` 拒绝 `.claude` 为符号链接或逃出工作区；`read_settings` 要求 `settings.json` 为工作区内普通文件且 ≤1 MB；单测 `collects_hooks_from_project_and_user_settings`、`adds_and_deletes_project_hooks_preserving_other_settings`、`rejects_invalid_fields_and_non_file_settings`。
- **HTTP**：`http.rs` 新增 `("POST", p) if p.starts_with("/api/hooks/")` → `handle_hooks`（鉴权、body 上限与 JSON 校验同 files；workspace 取 `current_workspace(state)`，home 取 `$HOME`）：`/api/hooks/list`、`/add`（`event`、`matcher`、`command`）、`/delete`（同字段，返回 bool）。
- **前端**：新增 `ui/src/hooksAdmin.ts`（`listHooks/addHook/deleteHook`：`isTauri()` 走桌面 `list_hooks/native_hook_add/native_hook_delete`，否则 `serverRequest("/api/hooks/…")`）；`HooksSettings.tsx` 改用上述函数、去除桌面门控与「Hooks 列表仅桌面端可用」提示；组件内的 `addHook` 与导入函数重名，导入用 `addHook as addHookRequest` 别名。白名单追加 `hooks`。
- **验证**：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` **49 单元 + 11 集成全过**；`cargo build --release` 成功。UI 相关（SettingsDialog.server、HooksSettings、i18n）15 用例通过；`npm --prefix ui run build` 成功。HTTP（启动 token `e1a9…`）：未鉴权 401；初始 `[]`；`bad event` 400「Hook 事件名无效」；空命令 400「Hook 命令无效」；添加 `PreToolUse/Bash/echo siduo-demo` 200，list 含该项目 Hook；delete 返回 `true` 后 list 为空。浏览器（ego）：设置 25 个分区（新增 Hooks），Hooks 页显示「添加项目 Hook」与「Claude Code 定义了 36 个事件，司舵当前触发 32 个」，无桌面提示、无报错。测试留下的 `.claude/settings.json` 已删除（演示工作区 `.claude` 恢复仅含 agents 目录）。
- **限制**：插件 `hooks/hooks.json` 未在网页端扫描（页面说明仍提到插件来源）；Hooks 仅对会触发 Claude hooks 的后端（Claude Code）有意义，内置 goose 后端不执行 .claude hooks。
- **仍未开放（7）**：模型、工作区信任、定时计划、团队资产、快照、远程工作区、远程配对。
### 5.19 剩余 7 个设置分区的评估结论（2026-12-29，暂不开放）

网页端设置现开放 25 个分区；以下 7 个按规格与宿主能力评估后暂不开放，未做假实现：

- **模型（models）**：`PRODUCT.md` FR-013 规定 provider/model 与 API Key 等后端配置只能来自服务器本机环境或后端配置文件，不得由网页端传入或写入。桌面 `ModelSettings` 依赖宿主凭据库（`list_model_providers`/`save_model_provider`/`set_model_provider_key` 等 Tauri 命令与 keyring），与 FR-013 冲突，保持隐藏。
- **工作区信任（workspace）**：桌面 `workspace_trust.rs`（691 行）是桌面宿主对「项目可控指令/技能/hooks/插件/MCP」加载前的本地信任门；服务端没有信任门概念（工作区由服务器运维者通过 `--workspace`/`--workspaces-root` 指定），`list_workspace_trust`/`workspace_trust_status`/`set_workspace_trust` 无对应服务端语义，保持隐藏。
- **定时计划（schedules）**：实测 goose-acp 1.64.0 的 `initialize` 未提供 `_goose/unstable/schedules/list` 等调度方法，网页端打开该页会得到「当前后端不支持定时计划」；服务端没有自带调度器，保持隐藏（待服务端调度或 goose-acp 支持后开放）。
- **团队资产（team-assets）**：桌面 `team_assets.rs`（899 行）导出/导入 `.siduo/` 下 `command_rules.yaml`、`library/skills`、`recipes`、`context` 与本地宿主 MCP 注册表条目的非秘密结构；服务端没有桌面宿主 MCP 注册表（网页端只有浏览器本地 MCP 列表），完整语义无法对等移植，保持隐藏。
- **快照（snapshots）**：桌面 `snapshots.rs`（1732 行）+ `snapshot_maintenance.rs` 实现每轮对话前后的文件快照、回滚与清理；`ui/src/snapshots.ts` 的所有入口在 `!isTauri()` 时直接返回空/no-op，服务端不产生或保存快照，`snapshot_usage`/`snapshot_prune` 无数据可展示，保持隐藏。
- **远程工作区（remote-workspace）**：桌面 `remote_ssh.rs`（2203 行）通过 SSH 连接远端工作区并在远端起后端；服务端只支持本机工作区（`--workspace`/`--workspaces-root`），无 SSH 远程工作区实现，保持隐藏。
- **远程配对（pairing）**：桌面 `pairing.rs`（1915 行）管理桌面端的远程配对客户端与本地控制；服务端采用独立的启动 token + `POST /pair` 客户端 token 模型（`clients.json` 持久化），页面语义不适用，保持隐藏。

结论：以上 7 项要么与既有规格（FR-013）冲突，要么依赖服务端尚不存在的子系统（调度器、宿主 MCP 注册表、文件快照、SSH 远程工作区、桌面信任门/配对），需要单独立项实现，不属于本轮可安全开放的范围。
### 6. 部署形态（NFR-005、AC-016）

- 目标：Ubuntu 22.04/24.04 x86_64 + 宝塔面板。步骤：
  1. 构建机/服务器 `cargo build --release --manifest-path apps/server/Cargo.toml`；
  2. 部署 `siduo-serve`、`ui/dist/`、`goose-acp`（从上游 release 取，校验 sha256，记录进第三方声明）；
  3. 服务器本机配置 provider 环境变量（如 `GOOSE_PROVIDER`/`GOOSE_MODEL`/API Key）并只对运行用户可读；
  4. 宝塔「进程守护管理器」或 systemd 存活力守护 `siduo-serve --workspace <repo> --dist <ui/dist>`（只绑 127.0.0.1）；
  5. 宝塔站点反向代理到 `127.0.0.1:<port>`，开启 HTTPS 与 WebSocket 升级头，配置 `--trusted-host <域名>` / `--public-url https://<域名>/`；
  6. 浏览器打开 `https://<域名>/#acp=wss://<域名>/acp&token=<启动token>&cwd=<workspace>`（示例；token 从启动日志/stdout 取）。
- 文档：`docs/runbook.md` 或新 `docs/server-mode.md`（实施时补），含宝塔反代 WebSocket 配置样例。

### 7. 未选方案

- 在 Tauri 桌面壳里加 web 模式：需要 GTK/WebKit + 显示栈，服务器无头不可行，且 `pairing.rs`/`local_control.rs` 深度耦合 `AppHandle`/State。
- 复用 `pairing.rs` 原样：依赖 Tauri `asset_resolver()`、`DraftsState`；拆出来的成本高于新写一个只做对话的最小壳。
- 新增 Node/Deno 壳（spike 用过 Node + `ws`）：引入新运行时，服务器依赖变多；spike 仅作协议验证，产品态改为 Rust 单二进制。
- 直接上 `goose serve`（HTTP/WS）：当前 spike 用的是 `goose-acp` stdio（与 ACP NDJSON 一致），已验证；`goose serve` 作为后续可选传输。

## 宪法检查

- [x] I. 规格先行：用户可见行为（UTF-8 服务器模式）已写入 `PRODUCT.md`；未改实现前本文档为行为基线。
- [x] II. 验证门禁：单元/集成/手工验证与 Windows 回归在「测试」一节列出，实施时接 presubmit（server crate 独立 job）。
- [x] III. 安全边界：默认回环、token 鉴权（常量时间）、Host/Origin 栅栏、密钥不进日志/配置响应、不放大既有权限面。
- [x] IV. 补丁与依赖：不改 `patches/goose/`；不新增补丁；依赖仅用已在 lock 内的 crate；新增独立 crate 与只做对话范围的原因记入复杂度跟踪。
- [x] V. 许可证与来源：不复制 AGPL/GPL/商业代码；`goose-acp` 来源（aaif-goose/goose v1.64.0）与许可证在第三方声明记录。
- [x] VI. 界面与文案：网页端沿用现有 `t()`；服务端 CLI/HTTP 错误文案不经前端 i18n（见复杂度跟踪）。
- [x] VII. 简单优先与可回滚：独立 crate、独立进程、不接桌面安装包；回滚=不部署/删除新包；无数据迁移。

## 风险

- **安全**：启动 URL 带 token，浏览器历史/截图可能泄露；`history.replaceState` 清 hash（bootstrap.ts 已验证）减小暴露；日志必须脱敏；反代必须 HTTPS 且不要暴露源端口；`/pair`、`/acp` 需限速与内存表上限，防止 token 暴力与内存增长。
- **供应链**：`goose-acp` 是上游预编译二进制（v1.64.0），需校验 sha256 并在第三方声明记录来源/许可；版本回退/升级需回归 ACP 协议兼容。
- **保护缺口**：外部 `goose-acp` 不继承工作区信任/命令策略/工具脱敏（`docs/product-strategy.md` 已标注）；网页端首版没有 `BackendProtectionNotice` 等价提示，需在页面/文档告知单管理员自担风险（执行权限等同运行用户）。
- **前端缺口**：M1 只补齐「服务器」设置分区；其它设置分区在服务器宿主仍隐藏。浏览器模式下其它 UI 仍可能调用不存在的宿主能力，按 policy/capabilities 保持禁用；每个里程碑都要验证对应入口与「新建会话/发消息/权限请求」最小路径不回归。`usePlatformCapabilities()` 是非响应式 getter，能力在 bootstrap 应用配置后、后续渲染时读取；新增能力门控需注意首帧渲染时序。
- **进程管理**：每 WS 连接一个 goose-acp，异常断开/服务器崩溃可能遗留子进程；需连接上限、kill/wait 与启动时孤儿清理（记录 PID 文件或按父进程死亡检测）。
- **并发**：首版单管理员单会话为主，不做会话订阅/共享；多连接共享同一会话的行为未定义。
- **测试环境**：真实 provider 的端到端验收需要 API Key（不入库）；Linux 上 SFTP/终端等仍为 stub，不影响本规格。
- **兼容**：不改桌面端代码；但后续若共享模块被修改，必须保持 Windows `cargo test` 全绿。

## 测试

- 单元测试（`apps/server` 内）：
  - token 生成长度与字符集、常量时间比较；错误 token 拒绝（FR-007、NFR-001）。
  - Origin/Host 校验：匹配/跨源/受信任列表；`--host` 通配拒绝（FR-002、FR-008、NFR-001）。
  - 静态路径穿越拒绝、MIME、SPA 回退、`dist/index.html` 缺失报错（FR-003、FR-012）。
  - `/config.json` 默认/合法/非法回退与 `workspace` 可见性（FR-007、FR-009）。
  - WS 帧编解码（RFC6455 握手 accept key、文本帧、掩码、ping/pong、close）与 NDJSON 行切分/超限（FR-004）。
  - 信号处理与子进程清理（unix；fake backend 脚本）。（FR-011）
- 集成测试：测试内起 `siduo-serve`（`--port 0`）+ 假 ACP 后端（回显 JSON 的 shell/脚本，或 Rust 测试二进制）：
  - 走 `/pair` → `/config.json` → `/acp` → 发 `initialize` 收回应答 → 关连接后子进程退出（FR-003、FR-004、AC-004）。
  - `/pair`、`/config.json`、`/acp` 的未鉴权错误码（AC-003、AC-013）。
  - 端口占用/坏 backend/坏 workspace/坏 dist 的启动失败（AC-011）。
  - M1：`/config.json` 的 `capabilities` 与鉴权后才出现的 `server`；`POST /api/settings` 无 token/坏 token → 401、非法补丁 → 400、合法补丁 → 200 且内存/落盘更新；重启进程后配置仍在，并能把 `readOnly` 关回 false（`tests/server.rs` 新增 2 个集成测试）。
- 前端单测：`runtimeConfig.test.ts`（能力清单与 server 字段解析、类型非法拒绝、`applyRuntimeConfig` 写入平台覆盖）、`platform/policy.test.ts`（`settings` 默认值）、`ServerSettings.test.tsx`（读取、保存成功、保存失败、无连接信息）、`SettingsDialog.server.test.tsx`（服务器宿主只显示服务器分区）；`i18n.test.ts` 校验新增英文条目。
- 回归：Windows `cargo check --all-targets`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（基线 1145 passed / 0 failed / 10 ignored，实施后不得下降）；`cargo deny check`。
- **CI 门禁（2027-01-01 补齐）**：`apps/server` 是独立 workspace（自己的 `Cargo.lock` 与 `target/`），桌面 crate 的构建与测试**不覆盖**它；此前该 crate 的 21 个模块与集成测试在 CI 中一行都不跑。现在补三处门禁：
  - `.github/workflows/ci.yml` 新增 `server` job（`ubuntu-latest`，**硬门禁**）：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test --locked --manifest-path apps/server/Cargo.toml`；同一 job 的 `presubmit` 步骤下另加一次 `cargo deny check`（`working-directory: apps/server`），因为服务器 crate 的依赖图不被桌面 crate 那次覆盖。
  - `scripts/presubmit.ps1` 增加 server rustfmt / server clippy / server rust tests 三步，本地与 CI 用同一套门禁。
  - `.github/workflows/linux-probe.yml` 增加第四枪（服务器 crate 测试），只作可见性补充，该 workflow 仍是 `continue-on-error` 的非阻塞探针。
  - 覆盖差异：Linux 上 50 单元 + 12 集成全过；Windows 上 48 单元 + 9 集成（3 个 unix-only 用例跳过），因此 unix-only 路径（SIGTERM 清理、WS 桥接）只能靠 `server` job 覆盖。
- 手工/环境验证（需真实环境，不能进 CI）：
  - 真实 provider 下的对话与流式回复（AC-006、SC-001）——API Key 仅本地环境变量。
  - Ubuntu 22.04/24.04 + 宝塔面板反代 + HTTPS + WebSocket（AC-016）。
  - 重启后 `session/list`/`session/load`（AC-017）。
  - 内存 RSS、启动耗时测量（AC-015）。
- 已验证的 spike 证据：`docs/evaluation/linux-probe-2026-12-29.md`（Linux `cargo check`、goose-acp 协议、Node 壳端到端）。

## 回滚

- 服务端部分：`apps/server` 是独立 crate，不进桌面安装包；回滚 = 不部署新二进制或删除 `apps/server/`、`docs/specs/server-web-mode/`。
- M1 前端部分（`platform/policy.ts`、`runtimeConfig.ts`、`bootstrap.ts`、`App.tsx`、`SettingsDialog.tsx`、`ServerSettings.tsx`、`i18n.ts`）：新增字段/分区均向后兼容，回退时还原上述 `ui/src` 改动并重新 `npm --prefix ui run build` 即可恢复 M1 前界面；`<data-dir>/config.json` 仍可被旧版读取（旧版忽略未知字段）。
- 不摘 `compile_error!`、不修改桌面端 `Cargo.toml` 依赖面（`keyring`/`libc` 的前置改动已单独提交并经双端验证，不属于本规格的回滚面）。
- 失败时的用户可见行为：`siduo-serve` 启动失败即非零退出并打印原因，不影响桌面端；网站侧只是不可用。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增独立二进制 crate `apps/server`，并在其中实现第二份 HTTP/WS 服务端代码 | 服务器不能依赖 Tauri/WebKit/GTK 显示栈；桌面 crate 是 GUI 宿主且存在 `compile_error!` 闸门 | 在 Tauri 壳里加 web 模式需要显示栈与 WebKit/GTK；把 `pairing.rs`/`local_control.rs` 从 `AppHandle`/State 解耦的改造量更大且风险更高 |
| 首版只做对话 MVP，不拆完整 `siduo-core`、不接 204 个 Tauri 命令 | 先用最小纵切验证无头网页对话链路 | 一次拆 80+ 模块/204 命令需要数周，且会延迟可验证的 MVP |
| M1 在 `ui/src` 增加 `ServerSettings.tsx` 与 `capabilities` 覆盖路径，而不是新建独立网页版 UI | 网页端与桌面端必须共用同一份界面与组件，避免两套 UI 漂移 | 另写一套网页专用设置页会产生第二份界面与 i18n；共享 UI 下按能力声明与分区过滤更小 |
| M2 需要抽取/共享桌面端后端注册表与运行时管理逻辑，并改造 `/acp` 为按后端路由 | 桌面端已是多后端总控台，网页端要对等就必须有后端列表/切换/并发；复制一份注册表必然与桌面端漂移 | 只暴露一个 `--backend` 无法达到功能对等；把整个桌面 crate 变成库依赖 Tauri 又会让服务器重新引入 GUI 依赖 |
| M2 第一切片在 `siduo-serve` 内重写最小后端注册表（而非先抽共享 crate），并以 `backend-secrets.json`（0600）代替系统凭据库 | 先把认证、持久化、stdio 路由与网页端入口跑通；桌面/服务器凭据存储机制不同 | 直接抽桌面 `backend.rs` 会连带 Tauri 状态、keyring、SSH/terminal 等大量依赖；共享 crate 留待后续切片在接口稳定后抽取 |
| 服务端 provider/API Key 只从环境变量/后端配置文件读，不做网页端密钥管理 | Linux keyring 仅 keyutils（重启清空），网页端配密钥涉及持久凭据存储安全决策 | 做网页端 key 管理需引入服务器侧持久凭据方案与相应安全规格，超出首版范围 |
| 服务端 CLI/HTTP 错误文案不走前端 `t()` | 服务端没有前端 i18n 上下文 | 为少量服务端错误建 i18n 层不划算；网页端文案仍走既有 `t()` |

## 修订记录（2027-01-01）

- 分区计数不再作为验收依据：`SERVER_SETTINGS_SECTIONS`（`ui/src/components/SettingsDialog.tsx:292-318`，当前 25 项）是网页端可用设置分区的唯一真源；上一轮核实把 AC-031/033/037 判为「口径冲突」的原因是 AC 里写死的 11/18/23 与实现不一致，属计数失真而非行为缺失。现按产品口径改 AC 措辞（写明集合真源 + 当前个数 + 必须含/不得含的分区），并把 AC-034/035/036/038/039 里同样过期的 20/21/22/24/25 一并纠正为同一写法。没有删除或放宽任何 AC，判定强度与不变量不变。
