# 服务器模式与网页面板 — Tasks

- 关联规格：`docs/specs/server-web-mode/PRODUCT.md`、`TECH.md`

## Phase 1: Setup

- [x] T001 [FR-001] [NFR-003] 新建 `apps/server/Cargo.toml`（独立 workspace、仅 serde/serde_json/sha1/base64 与 unix 下 libc 依赖）与 `apps/server/src/main.rs` 最小入口，`--version`/`--help` 可运行
- [x] T002 [FR-002] [FR-012] 在 `apps/server/src/config.rs` 与 `apps/server/src/main.rs` 实现参数与环境变量解析、启动前校验（工作区/后端/`dist/index.html`/端口/主机），失败非零退出并打印错误

## Phase 2: 按需求实现

- [x] T003 [FR-003] [FR-007] 在 `apps/server/src/http.rs` 与 `apps/server/src/static_files.rs` 实现静态文件（含 SPA 回退、路径穿越拒绝）、`POST /pair` 与 `GET /config.json`（`workspace` 仅有效 token 返回）
- [x] T004 [FR-008] [NFR-001] 在 `apps/server/src/auth.rs` 与 `apps/server/src/http.rs` 实现启动/客户端 token 生成、常量时间比较、Host/Origin 栅栏与安全响应头
- [x] T005 [FR-004] 在 `apps/server/src/ws.rs` 与 `apps/server/src/http.rs` 实现 RFC6455 握手、帧编解码与 `/acp` 升级
- [x] T006 [FR-004] [FR-013] 在 `apps/server/src/bridge.rs` 实现 `goose-acp` 子进程生命周期：stdin/stdout NDJSON 与 WS 文本帧互转、stderr 进日志、关闭/退出清理
- [x] T007 [FR-011] 在 `apps/server/src/signals.rs` 与 `apps/server/src/main.rs` 实现 SIGINT/SIGTERM 处理与优雅关闭（关闭监听/连接/子进程，超时强退）
- [x] T008 [FR-009] 在 `apps/server/src/runtime_config.rs` 实现 `readOnly`/`branding`/`features` 配置加载、非法回退默认与告警
- [x] T009 [FR-010] [FR-014] 在 `apps/server/src/logging.rs` 实现数据目录/日志落盘与 token/密钥脱敏；核对浏览器能力矩阵下页面不发起桌面命令
- [x] T010 [FR-002] 在 `apps/server/src/http.rs` 实现 `--host` 通配拒绝与非回环显式确认、`--port 0` 实际端口打印
- [x] T011 [FR-012] 为启动失败路径（端口占用/坏 backend/坏 workspace/缺 dist）补错误信息与退出码

## Phase 3: 测试与部署

- [x] T012 [NFR-002] [NFR-003] 在 `apps/server/tests/` 编写单元与集成测试（假 ACP 后端、pair/config/ws 全链路、鉴权失败、信号清理），并跑通 `cargo deny check` 与 Windows 桌面端回归
- [x] T013 [NFR-005] 在 `docs/server-mode.md`（或 `docs/runbook.md`）补充 Ubuntu 22.04/24.04 + 宝塔反代（HTTPS + WebSocket）部署文档与示例配置
- [x] T014 [FR-006] [NFR-006] 在 Ubuntu + `goose-acp` + 真实 provider 环境完成手工 e2e：新建会话、发送消息、流式回复、重启后 `session/list`/`session/load`，结果记入 `docs/evaluation/`
  - 2026-12-29 实测（WSL + 真实 provider）：`initialize` / `session/new` / `session/prompt` 收到 `好的`（`stopReason=end_turn`）；重启服务后 `session/list` 返回 2 个会话、`session/load` 成功。注意 goose-acp 1.64 没有 `deepseek` provider 名，DeepSeek 需用 `GOOSE_PROVIDER=openai` + `OPENAI_BASE_URL=https://api.deepseek.com`。
- [x] T015 [NFR-004] 在 2 核 4 GB Ubuntu 上测量空载 RSS 与启动至 `GET /` 200 的耗时，记入 `docs/evaluation/`
  - 2026-12-29 在 WSL Ubuntu 26.04（10 核 / 11.8 GB，非 2 核 4 GB）实测：启动到 `GET /` 200 约 109–111 ms；空载 RSS 约 2.9 MB；SIGTERM 退出码 0。目标 2 核 4 GB 机器复测建议在部署时补一次。
- [ ] T016 [NFR-001] [FR-008] 在宝塔反代 + HTTPS 环境验证受信任 Host、`Origin` 栅栏与 WebSocket 升级（含拒绝跨源用例）
  - 本地 nginx 1.28 + 自签 TLS 反代已近似验证（index 200、未鉴权 config 无 workspace、伪造 Host 403、`/pair` 200、WSS 升级成功、`initialize` 得 `protocolVersion:1`、恶意 Origin 被拒）；**宝塔面板真实环境实测未做**。

## Phase 4: 功能对等里程碑（M1–M5）

### M1 设置入口 + 服务端能力清单（已完成 2026-12-29）

- [x] T017 [FR-015] 服务端 `/config.json` 下发 `capabilities`（`desktop:false`、`settings:true`、其余桌面能力 `false`、`voice:true`）；UI `platform/policy.ts` 增加 `settings`，`runtimeConfig.ts` 解析可选 `capabilities` 并在 `applyRuntimeConfig` 时写入平台能力覆盖；补 `runtimeConfig.test.ts` / `policy.test.ts`
- [x] T018 [FR-016] [FR-017] 服务端 `/config.json` 在有效客户端 token 下追加 `server{backend,provider,model}`；新增 `POST /api/settings`（Bearer 鉴权、只接受 `readOnly`/`features`、非法/无变更 400、成功落盘 `<data-dir>/config.json` 并更新内存）；补 `runtime_config.rs` 单元测试与 `tests/server.rs` 两个集成测试
- [x] T019 [FR-018] 网页端设置入口可见（`platform.desktop || platform.settings`）；`SettingsDialog` 增加并仅在服务器宿主显示「服务器」分区；新增 `ServerSettings.tsx`（版本/工作区/后端/provider/model/只读开关/服务端能力列表，保存提示「已保存；刷新页面后生效」，失败回显）；刷新页面时 `bootstrap.ts` 以服务端 `readOnly` 为准；补 `ServerSettings.test.tsx` / `SettingsDialog.server.test.tsx` 与 i18n 英文条目
- [x] T020 [NFR-002] 验证：UI 全量测试 288 文件 / 2427 通过（3 skipped）+ `npm --prefix ui run build` 成功；WSL `cargo fmt -- --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（19 单元 + 8 集成）通过；Windows 服务端 `cargo test --offline` 复跑

### 后续里程碑（待开始）

- [x] T021 [FR-019] **M2 第一切片** 多后端注册表与持久化（2026-12-29）：`apps/server/src/backends.rs` 以兼容桌面端的 `backends.json`/`backend-secrets.json`（0600，只写不读，present-only 查询）实现内置 goose 与外部 stdio 后端；新增 `/api/backends*` 全套路由（list/save/delete/select/set-default/test/env/token/status），全部要求客户端 token；WebSocket/SSH/终端类型与预设解析/发现探测明确拒绝或留空；补 4 个单测与集成测试。共享 crate 抽取与预设/发现/实时测试留待 T023 之后
- [x] T022 [FR-019] **M2 第一切片** `/acp` 多后端路由（2026-12-29）：`bridge::run_acp_session_with` 按 `BackendLaunch` 启动（bundled 继承服务器环境；stdio env_clear + 白名单 + 声明的凭据值）；`/acp?backend=<id>` 缺省活动后端，未知/不支持在升级前 400；`/config.json` 鉴权下发 `backends` 与 `capabilities.backends=true`；unix 集成测试验证 active 与 ext-a 两 WS 同时连接、回复分别带不同 tag
- [ ] T023 [FR-020] **M2 后续** 网页端多后端 UI 收尾：已完成 `backendAdmin.ts`/`useBackendList.ts` 浏览器 HTTP 传输、输入框「后端」选择器、设置「后端」分区、能力声明与浏览器实测（stdio 外部后端对话、切回 bundled 后重连、后端页展示）；**已补（2026-12-29）**：服务端预设表（9 个）/依赖探测/发现/解析、已确认 stdio 后端的实时 ACP initialize 测试（网页端「测试连接」实测显示 `连接正常 · 耗时 258 毫秒 / 智能体：goose 1.64.0 / 协议版本 1`）、`ws://` WebSocket 外部后端（保存/选择/经 `/acp` 转发 `initialize` 到假上游实测通过；`wss://` 因无 TLS 客户端不可选择）；**未完成**：`wss://` 上游、SSH/终端托管后端、独立默认后端语义、网页端多后端并行扇出/协作模板/跨后端 handoff、切换后保留工作区与当前会话（当前整页重载）
- [x] T024 [FR-021] **M3 第一切片** 网页端新建/切换工作区：服务端新增 `--workspaces-root` 与 `/api/workspace`、`/api/workspace/active`（鉴权、根目录内、防符号链接逃逸、更新当前工作区与 `/acp` cwd），`capabilities.workspaceCreate=true`；前端 `createWorkspace`/`setActiveWorkspace` 按宿主走 HTTP 或 invoke，放开「新建工作区」入口与能力声明；补服务端集成测试、`workspace.remote.test.ts` 并完成浏览器实测（2026-12-29）
- [ ] T025 [FR-010] **M3** 其余部分：文件树、文件读写、搜索、git status/diff/log/分支的服务器路由与 UI 能力声明（`workspaceFiles`/`fileSearch` 放开前提）
- [ ] T026 [FR-010] **M4** 快照回滚、预览、符号索引/LSP：宿主命令抽取到共享 crate 或服务器等价实现，并在 `capabilities` 中声明
- [ ] T027 [FR-010] **M5** 终端（Unix PTY）、技能/配方/MCP 管理、计划任务：补齐非 Windows 实现并开放对应设置分区与入口
- [ ] T028 [FR-010] [NFR-001] **M6** 事件推送（任务进度/审批/终端输出 WS 事件流）、保护层对等（Linux patched sidecar 或桥层策略）与「桌面能力 ↔ 网页路由/测试」对等门禁

### M3 Git 只读面板（已完成 2026-12-29）

- [x] T029 [FR-022] 服务端 `apps/server/src/git.rs` 与 `/api/git/{status,log,diff}`（Bearer 鉴权、仅当前工作区、相对路径校验、500 文件/1 MiB 上限）；`capabilities.git=true`；前端新增 `gitAdmin.ts` 并把 `GitPanel.tsx` 分成桌面 invoke / 浏览器 HTTP，能力键 `git` 同步到 policy/runtimeConfig/ServerSettings；补 Rust 单测与 `gitAdmin.remote.test.ts`

### M3 文件树只读浏览与文本预览（已完成 2026-12-29）

- [x] T030 [FR-023] 服务端 `apps/server/src/files.rs` 与 `/api/files/{list,read,meta,search}`（Bearer 鉴权、仅当前工作区、`resolve_within` 防越界/符号链接逃逸、200 KB/500 项/100 结果上限）；`capabilities.workspaceFiles=true`、`fileSearch=true`；前端新增 `fileAdmin.ts`，`remoteAdmin.scopedListDir`、`filePreview/registry.ts`、`useFilePreview`、`App.searchFiles` 接入浏览器运输；`WorkspaceTree` 浏览器禁用写操作并提示只读、`FilePreview` 编辑按钮禁用、`NewProjectDialog` 目录选择仅桌面；补 Rust 单测并完成浏览器实测
- [x] T031 [FR-024] 文件写操作：服务端 `/api/files/{create,write,rename,delete}` 与 `files.rs` 对应函数（鉴权、仅当前工作区、越界/符号链接/覆盖保护、8 MiB 上限）；`capabilities.workspaceWrite=true`；`fileAdmin.ts` 增加四个写函数，`WorkspaceTree` 新建/重命名/删除与 `FilePreview` 编辑/保存按 `workspaceWrite` 门控并在网页端启用；`App.saveFile` 走 `writeWorkspaceFile`；补单测与 HTTP/浏览器实测（2026-12-29）
- [x] T032 [FR-025] Git 分支查看与切换：服务端 `/api/git/branch|branches|checkout`（鉴权、当前工作区、分支名校验、git checkout 失败透传 stderr）；前端 `gitAdmin` 增加 `gitBranch/gitBranches/gitCheckout`，`BranchChip` 与 `App` 分支探测改用之并以 `git` 能力在网页端启用；补单测与浏览器实测（2026-12-29）
- [x] T033 [FR-026] 图片预览：`files.rs` 的 `meta` 识别常见图片（kind=image + MIME），新增 `read_image`（≤20 MB、越界拒绝、data URL）与 `/api/files/image`；前端 `fileAdmin.readWorkspaceImage` 与 `filePreview/registry.ts` 的 `loadImage` 在浏览器宿主走 HTTP；补单测与浏览器实测（2026-12-29）
- [x] T034 [FR-027] 独立默认后端与切换保留视图：`BackendsFile.defaultId`（load 时活动取默认；列表/配置下发 `defaultId`）；`set_default` 只写 `defaultId`，`select` 只写 `activeId`，删除默认回退 bundled；前端显示「默认」徽标、设默认不重载、切换/删除后 `reloadPreservingWorkspace` 保留当前工作区；更新集成测试（`set-default` 不再改 `activeId`）与浏览器实测（2026-12-29）
- [x] T035 [FR-028] 网页端共享客户端设置分区：SettingsDialog 新增 `SERVER_SETTINGS_SECTIONS`（server/backends/general/theme/keyboard/chat/features/autonomy/workflows/metrics/collaboration）并按 `multiBackend` 门控协作模板；`App.tsx` 命令面板同步使用同一集合；更新 `SettingsDialog.server.test.tsx` 与浏览器实测（2026-12-29）
- [x] T036 [FR-029] 配对会话跨重启保持：`auth.rs` 客户端 token 持久化到数据目录 `clients.json`（0600、`max_clients` 淘汰最旧、启动 token 不持久化）；`main.rs` 改用 `Auth::with_store`；`serverRequest` 对 401 给出可操作提示并补 i18n；单测 + 重启/浏览器实测（2026-12-29）
- [x] T037 [FR-030] 设置对等第二切片：新增 `logs.rs` 与 `/api/logs/{list,read,clear}`（鉴权、文件名校验、尾部读取、截断清空）；`logs.ts` 按宿主分流；`LogSettings` 取消桌面门控；网页端设置再开放 skills/extensions/recipes/bundles/apps/diagnostics；技能投影矩阵与「测试触发」仅桌面；集合包远程拉取仅桌面；诊断导出网页端走 Blob 下载；`schedules` 因 goose-acp 不支持暂不开放；单测 + 浏览器实测（2026-12-29）
- [x] T038 [FR-031] 设置对等第三切片：新增 `prompts.rs` 与 `/api/prompts/{list,save,reset}`（复用桌面 10 个内置提示词文件、名称白名单、≤1 MiB、覆盖写 goose 配置目录、幂等 reset）；新增 `promptAdmin.ts` 并让 `PromptSettings` 按宿主分流；关于页网页端从 `/config.json` 读服务端版本、隐藏路径诊断块；网页端设置共 20 分区；单测 + 浏览器实测（2026-12-29）
- [x] T039 [FR-032] 设置对等第四切片（子代理）：新增 `claude_agents.rs` 与 `/api/agents/{list,create,update,delete}`（frontmatter 解析/保留、slug 文件名、重名拒绝、目录/普通文件/越界校验、单测）；新增 `claudeAgents.ts` 按宿主分流，`ClaudeAgentSettings` 去掉桌面门控；白名单追加 `subagents`（网页端 21 分区）；HTTP 与浏览器实测（2026-12-29）
- [x] T040 [FR-033] 设置对等第五切片（Agent 引擎设置）：新增 `engine_settings.rs`（复用 `ui/src/settings/engine.json` schema、读写 goose `config.yaml`、类型/枚举校验、顶层键替换、单测）与 `/api/engine/{read,save}`；新增 `engineSettings.ts` 按宿主分流，`AgentSettings` 去掉桌面门控且 TypeSafe 密钥区块仅桌面；白名单追加 `agent`（网页端 22 分区）；HTTP 与浏览器实测（2026-12-29）
- [x] T041 [FR-034] 设置对等第六切片（MCP 本地配置）：白名单追加 `mcp`（网页端 23 分区）；`McpSettings` 在网页端隐藏桌面专属 `McpRegistrySettings`、共享库提示按桌面门控并新增网页模式说明（补 i18n EN）；旧桌面测试补 `isTauri` mock，新增 `McpSettings.web.test.tsx`；浏览器实测页面内添加/移除（2026-12-29）
- [x] T042 [FR-035] 设置对等第七切片（隐私脱敏规则）：新增 `redaction.rs`（10 条内置规则、`redaction.yaml` 读写、规则校验、预览、缓存的内置+自定义规则）与 `/api/redaction/{get,save,preview}`；`LogSink::redact` 接入 `redact_text`；修复 `signals::install` 提前到打印 open URL 之前（消除 SIGTERM 竞态）；新增 `redactionAdmin.ts`，`PrivacySettings` 按宿主分流、隐藏桌面重启按钮并补网页端说明；白名单追加 `privacy`（网页端 24 分区）；单测/集成/浏览器实测（2026-12-29）
- [x] T043 [FR-036] 设置对等第八切片（Hooks）：新增 `hooks.rs`（三处 settings.json 的 hooks 解析、字段校验、项目 settings.json 合并式增删、`.claude` 符号链接/越界/普通文件/1 MB 校验、单测）与 `/api/hooks/{list,add,delete}`；新增 `hooksAdmin.ts` 按宿主分流，`HooksSettings` 去掉桌面门控；白名单追加 `hooks`（网页端 25 分区）；HTTP 与浏览器实测（2026-12-29）
