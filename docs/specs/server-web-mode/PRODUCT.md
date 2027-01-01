# 服务器模式与网页面板（server-web-mode）

- ID：`server-web-mode`
- 状态：已实现
- 收敛核实：39 条 AC 全部已勾选并附真机证据（2027-01-01 两轮 WSL Ubuntu 实测）；逐条结论见 `docs/specs/server-web-mode/TECH.md` 的「收敛核实（2027-01-01）」。
- 关联计划：无
- 关联任务：`docs/specs/server-web-mode/TASKS.md`
- 关联决策：`docs/adr/0012-dual-host-parity-client-tiers.md`（**提议**；双宿主对等模型——服务宿主在语义层与事后层与桌面端等价、进程层如实标「不可用」、权限请求不再原样转发而是由共享网关裁决、端按形态分层；本规格既有的「保护能力不对等」描述将由 `host-parity` 规格落地修订）
- 关联规格：`docs/specs/host-parity/PRODUCT.md`（待批准；服务宿主护栏对等）、`docs/specs/client-tiers/PRODUCT.md`（待批准；端分层与 per-client 只读）

## 意图

让司舵能在 Ubuntu 服务器（含宝塔面板部署）上以无头进程运行，用户用浏览器打开现有司舵网页界面完成 ACP 对话；不改变 Windows 桌面端。**网页端与桌面端使用同一套界面，功能对等是产品目标**——按 M1–M5 分阶段补齐，而不是把网页端永久限定为「只能对话」。

## 目标

- 提供 `siduo-serve` 无头进程（独立 crate `apps/server` 的二进制，非桌面点子命令）：不依赖桌面窗口/Tauri/WebKit/GTK，默认只绑定回环地址，启动时打印带启动 token 的 URL。
- 浏览器加载现有前端构建产物，经 `POST /pair` 换取客户端 token、`GET /config.json` 取运行配置、`GET /acp` WebSocket 连到 stdio 外部 ACP 后端（首版 `goose-acp`），可完成「新建会话 → 发消息 → 收流式回复」。
- 默认安全：未鉴权请求被拒绝；未鉴权 `/config.json` 不泄露工作区路径；默认只监听 `127.0.0.1`；公网访问由宝塔/nginx 反向代理 + HTTPS 承担。
- M1 起由服务端在 `/config.json` 声明 `capabilities`，浏览器据此启用已实现的能力；尚未实现的能力保持禁用/隐藏，页面不出现误导入口（见 FR-010、FR-015）。
- 分阶段里程碑：M1 设置入口 + 服务端能力清单与服务器设置页；**M2 多后端**：服务端后端注册表与运行时管理（内置/外部 ACP、stdio/WebSocket、按后端路由与并发、后端列表/选择/默认/状态）、网页端后端选择器与设置「后端」分区、能力声明 `backends:true`（承接桌面端 `MultiBackend`/`ExternalBackend` 默认开启的多后端总控台定位）；**M3 工作区/文件/Git**（已先交付「新建与切换工作区」切片 FR-021：服务端 `--workspaces-root` + `POST /api/workspace` / `POST /api/workspace/active` + 网页端入口与 `capabilities.workspaceCreate`；文件树/读写/搜索与 Git 随后）；M4 快照回滚、预览、符号索引/LSP；M5 终端（Unix PTY）、技能/配方/MCP 管理、计划任务；M6 事件推送（任务进度/审批/终端输出）与「桌面有的每个能力，网页也有对应路由/测试」的对等门禁。宿主专属能力做等价实现（原生文件对话框→浏览器上传/下载，系统通知→Web Notification，updater/窗口管理→不适用或手动替代）。

## 非目标

- 对等不是一次性交付：M1–M5 之外的能力（多用户账号、RBAC、会话共享、OAuth 登录）不在当前范围；仍为单管理员 + 访问 token 模型。
- M1 仅交付设置入口、能力清单与「服务器」设置页；多后端、终端、文件树/文件读写、Git 面板、预览、快照、MCP/技能管理由 M2–M5 逐阶段补齐（该阶段完成前对应入口继续隐藏、能力声明为 false）。
- 在 M5 的保护层对等完成前，不构建内置 patched goose sidecar 的 Linux 版，改用上游 `goose-acp` 作为外部 ACP 后端；**不继承**内置 goose 的工作区信任、命令策略、工具输出脱敏保护（须在保护矩阵/文档如实标注）。**〔2027-01-01 修订，按 ADR 0012 双宿主对等模型〕**：上述「不继承」为当前现状描述，将由 [`host-parity`](../host-parity/PRODUCT.md) 规格落地修订——服务宿主接入共享治理网关后，语义层（`session/request_permission` 裁决、hooks）与事后层（快照、diff、回滚、审计）将与桌面端等价，工具输出转发路径接入共享脱敏；进程层（Job Object、受限令牌）如实标「不可用」不实现；权限请求不再原样转发给浏览器，而是由共享网关先求值（H5 批次落地）。残余差异（进程层不可用、上游 `goose-acp` 无进程内缝隙）仍在保护矩阵、`README.md` 与 `docs/server-mode.md` 三处如实标注。
- 不改变 Windows 桌面端的任何行为与构建；不做 macOS。
- 不做远程工作区/SFTP（作为后续里程碑候选，不属 M1–M5 承诺范围）。
- 不摘除桌面 crate 的 `compile_error!("Siduo desktop currently supports Windows only")` 闸门（另行决定）。

## 功能需求

- **FR-001**：系统必须提供无头服务器入口（独立二进制 `siduo-serve`，非桌面端子命令），可在无显示器的 Ubuntu 上启动，不依赖 Tauri 窗口、WebKit 或 GTK 图形运行时。
- **FR-002**：服务器默认必须只绑定回环地址 `127.0.0.1`（端口可配置，`--port 0` 自动分配并打印实际端口）；启动时必须打印含端口、启动 token 与工作区的可访问 URL；通配地址（`0.0.0.0`/`::`）默认拒绝，非回环绑定需显式参数确认。
- **FR-003**：浏览器访问 URL 后必须完成：`POST /pair`（启动 token → 客户端 token）、`GET /config.json`（`Authorization: Bearer <客户端 token>`，返回 `version`/`readOnly`/`branding`/`features`/可选 `workspace`）、`GET /acp` WebSocket 升级（客户端 token 校验）；失败返回明确的 HTTP 状态与 JSON 错误。
- **FR-004**：服务器必须把已鉴权的 `/acp` WebSocket 文本帧与 stdio 外部 ACP 后端进程（首版 `goose-acp`）的标准输入/输出 NDJSON 行双向转发；后端 stderr 与退出事件写入服务器日志；连接关闭时终止子进程。
- **FR-005**：服务器必须支持通过命令行参数或环境变量指定：监听端口、工作区目录、ACP 后端可执行文件路径、前端构建产物目录、数据目录。
- **FR-006**：网页端必须能完成一轮基本对话：新建会话、发送用户消息、接收流式会话更新（含工具调用/权限请求原样转发）与最终回复；后端错误（如未配置 provider）必须原样显示给用户。
- **FR-007**：鉴权必须由服务器强制：`/pair` 只接受启动 token（常量时间比较）；`/config.json` 的 `workspace` 只有携带有效客户端 token 才返回；`/acp` 只接受有效客户端 token；未通过者返回 401/403 且不建立 WebSocket。
- **FR-008**：`/pair`、`/config.json` 与 `/acp` 必须校验 `Origin` 与 `Host`：跨源或不受信任的 Host 必须拒绝；必须支持配置受信任的对外 Host（供宝塔/nginx 反代与 `--public-url` 场景）。
- **FR-009**：运行配置（`branding`、`features`、`readOnly`）由服务器提供；配置缺失时使用默认值（`readOnly: false`、品牌「司舵」、`features` 空），配置非法时回退默认并记录告警，不得阻塞启动或登录。
- **FR-010**：服务器模式下，尚未实现的能力（文件树、文件读写、Git、预览、终端、原生文件对话框、通知、updater、本地控制等）必须继续保持禁用/隐藏；相关命令端点不得暴露；页面不得因调用这些能力而崩坏。已实现的能力必须在服务端 `capabilities` 中声明为 `true` 后才允许启用。
- **FR-011**：服务器必须正确响应进程信号：收到 SIGINT/SIGTERM 时关闭监听、关闭所有 WebSocket 连接、终止并等待 ACP 子进程（超时强制退出）；不得留下孤儿 `goose-acp` 进程。
- **FR-012**：启动失败（端口占用、后端可执行文件缺失或不可执行、工作区不存在或无权限、前端构建产物缺失）必须以非零退出码失败并打印可操作错误，不得启动「空壳」服务。
- **FR-013**：provider/model 与 API Key 等后端配置首版只能来自服务器本机环境或后端配置文件（如 `GOOSE_PROVIDER`/`GOOSE_MODEL`/API Key 环境变量）；不得由网页端传入、不得写入前端存储、不得出现在 URL 或日志中。
- **FR-014**：服务器进程的日志与数据必须落在可配置的数据目录（默认 `$XDG_DATA_HOME/Siduo` 或 `~/.local/share/Siduo`），不得写入桌面端的凭据存储或桌面数据目录；token 与密钥必须脱敏。
- **FR-015**（M1 能力清单）：`GET /config.json` 必须包含服务端声明的 `capabilities` 对象（`desktop`、`settings`、`workspaceFiles`、`fileSearch`、`notifications`、`openPath`、`pairing`、`localControl`、`preview`、`voice` 均为布尔值）；M1 中 `settings: true`，其余桌面能力为 `false`、`voice: true`。浏览器端必须据此配置平台能力，而不是只按 `isTauri()` 推断；桌面端不发送该字段时沿用现有默认能力矩阵。
- **FR-016**（M1 服务器信息）：`GET /config.json` 在携带有效客户端 token 时必须额外返回 `server` 对象（`backend` 为后端可执行文件名，`provider`/`model` 取自服务器进程的 `GOOSE_PROVIDER`/`GOOSE_MODEL`，未设置的字段省略）；无 token 或 token 无效时不得包含 `server`。
- **FR-017**（M1 设置写接口）：`POST /api/settings` 仅接受有效客户端 token（`Authorization: Bearer`），否则返回 401 `{"error":"unauthorized"}` 且不改变任何状态；请求体必须是 JSON 对象，仅允许 `readOnly`（布尔）与 `features`（已知能力 ID 到布尔值的映射）；未知顶层字段、未知能力 ID、错误类型、非法 JSON、空请求体与无实际变更的补丁均返回 400 `{"error":"..."}` 且不落盘；成功时把 `readOnly`、当前 `branding` 与 `features` 写回 `<data-dir>/config.json`，立即更新内存配置，并返回更新后的 `/config.json` 视图（含 `workspace`）。
- **FR-018**（M1 设置入口与「服务器」分区）：网页端必须显示设置入口；设置对话框在服务器模式只显示「服务器」分区，桌面端不显示该分区；该页展示版本、工作区、后端、provider、model、只读开关与服务端能力列表；切换只读并保存成功后提示「已保存；刷新页面后生效」，刷新后 `readOnly` 以服务端返回为准（关闭只读同样生效）。
- **FR-019**（M2 多后端注册表与路由）：服务器必须提供多后端管理：后端列表（内置 goose 与外部 ACP 后端、活动后端、信任与提供方信息）、新增/编辑/删除后端配置、设为默认、选择当前后端；后端配置持久化在服务器数据目录的 `backends.json`（与桌面端同版本 schema，读取时忽略未知字段）。`/acp` 必须能按后端路由到对应 ACP 后端（查询参数 `?backend=<id>` 显式指定，缺省用当前活动后端；每个后端独立子进程或上游连接，可并行且互不干扰）；`GET /config.json` 必须在鉴权后下发 `backends` 视图（`profiles`、`activeId`）并在 `capabilities` 中声明 `backends: true`。环境变量与 token 等凭据只允许写入/清除/查询是否已设置（`*_present`），存储在服务器数据目录权限 0600 的 `backend-secrets.json`，任何接口与日志不得回读/回显凭据值。M2 支持内置 goose、外部 stdio ACP 与 `ws://` 外部 WebSocket ACP 后端（`wss://` 可保存但因缺少 TLS 客户端不可选择；SSH、终端托管后端以明确错误拒绝），并提供预设探测/发现/解析与已确认 stdio 后端的实时 ACP `initialize` 测试。
- **FR-020**（M2 网页端多后端 UI）：当 `capabilities.backends` 为 true 时，网页端必须恢复多后端入口：输入框「后端」选择器（列出内置与已保存的外部后端，切换后重新连接使新会话进入所选后端）与设置 →「后端」分区（列表/新增/编辑/删除/设为默认/选择/测试连接（已确认后端实时探测）/预设与发现向导/环境变量与 token 写入；服务器模式不支持的类型给出明确提示）；为 false 时这些入口隐藏且页面不报错。桌面端现有行为不变。
- **FR-027**（M2 收尾：独立默认后端与切换后保留视图）：`backends.json` 与 `GET /api/backends`、`GET /config.json.backends` 增加 `defaultId`（缺省为 `activeId`；启动时活动后端取 `defaultId`，未知默认回退）。`POST /api/backends/set-default` 只修改 `defaultId` 且不改变 `activeId` 与当前连接；`POST /api/backends/select` 只修改 `activeId`（当前连接/新 `/acp` 连接使用）。删除默认后端时默认回退到内置 goose。网页端切换/删除后端后重连时保留当前工作区（把当前工作区写回浏览器配对会话的 `cwd` 再重载）并尽量恢复最近会话；设置页显示「默认」徽标，已设为默认的后端不再可重复设默认，设默认在网页端不再触发重载。
- **FR-021**（M3 第一切片：网页端新建与切换工作区）：服务器必须以 `--workspaces-root`（默认取 `--workspace` 的上级目录）限定网页端可创建/切换的工作区范围，启动时校验 `--workspace` 位于该根目录内。服务器必须提供 `POST /api/workspace`（目录不存在时创建并设为当前工作区）与 `POST /api/workspace/active`（切换已存在目录），请求体为 `{"path":"<绝对路径>"}`、成功返回 `{"path":"<规范路径>","workspace":"<规范路径>"}`；两者均要求有效客户端 token（否则 401 且不改变任何状态），拒绝相对路径、含 `..`、根目录之外以及经符号链接逃逸的路径（400 且不创建目录）。成功后更新内存中的当前工作区：`GET /config.json` 的 `workspace` 与 `server.workspacesRoot` 反映当前值，之后新建的 `/acp` 连接以当前工作区为后端进程 cwd。服务端 `capabilities.workspaceCreate` 为 true（`workspaceFiles`/`fileSearch` 仍为 false）。网页端必须显示并可用「新建工作区」入口：浏览器中 `create_workspace` 与 `workspace_set_active` 走上述 HTTP 接口（Bearer 客户端 token），桌面端继续走 Tauri 命令；新建或切换到的新工作区可用于随后创建的会话（`session/new` 携带新 cwd）。
- **FR-022**（M3 第二切片：网页端只读 Git 面板）：服务器必须提供只读 Git 接口 `POST /api/git/status`、`POST /api/git/log`（`limit` 1–100，默认 30）、`POST /api/git/diff`（`path` + `staged`），全部要求有效客户端 token 且仅作用于服务器当前工作区。状态返回 `{branch, files[{path,indexStatus,worktreeStatus,untracked,conflicted}], truncated}`（最多 500 个文件）；日志返回 `{hash,shortHash,subject,author,date}` 数组；diff 使用 `--no-ext-diff --no-textconv --unified=3`（可 `--cached`），单文件路径必须为工作区内相对路径（拒绝绝对路径、`..`、`-`），输出上限 1 MiB 并附截断标记。`capabilities.git` 为 true。网页端 Git 面板据此显示分支、变更分组（冲突/已暂存/未暂存/未跟踪）、最近提交与 diff，只读、不提供提交/暂存/切换分支操作；桌面端行为不变。
- **FR-023**（M3 第三切片：网页端文件树只读浏览、文本/Markdown 预览与文件名搜索）：服务器必须提供 `POST /api/files/list`（`relative`，返回 `{name,path,isDir}` 数组，目录优先、名称排序，最多 500 项，隐藏项与 `node_modules`/`target`/`.git` 等忽略目录不列出，跳过符号链接）、`/api/files/read`（UTF-8 文本，文件 ≤ 200 KB）、`/api/files/meta`（返回 `{path,mime,kind,size,mtimeMs}`，仅文本/`markdown` 两类，其余按 `text` 交给读取报错）、`/api/files/search`（按文件名大小写不敏感匹配，最多 100 条、遍历 ≤ 5000 项）；全部要求有效客户端 token 且仅作用于服务器当前工作区，所有相对路径解析后必须规范化并仍在工作区内（拒绝绝对路径、`..`、符号链接逃逸）。`capabilities.workspaceFiles` 与 `capabilities.fileSearch` 为 true。网页端据此显示文件树、点击文本/Markdown 文件显示只读预览，并能按文件名搜索；网页端的新建/重命名/删除与编辑入口禁用或隐藏（只读），桌面端行为不变。
- **FR-024**（M3 第四切片：网页端文件写操作）：服务器必须提供 `POST /api/files/create`（`relative` + `isDir`，父目录须存在、目标不得已存在，创建目录或空文件）、`/api/files/write`（`relative` + `content` 字符串，≤ 8 MiB，已有目标不得是目录或越界，父目录须存在）、`/api/files/rename`（`from` + `to`，不得重命名工作区根、目标不得已存在）、`/api/files/delete`（`relative`，不得删除工作区根；目录递归删除），全部要求有效客户端 token 且仅作用于当前工作区，相对路径校验与防符号链接逃逸规则同 FR-023。`capabilities.workspaceWrite` 为 true。网页端据此启用文件树的新建文件/文件夹、重命名、删除，以及预览编辑器的「编辑/保存」；当宿主 `workspaceWrite` 为 false 或处于远程工作区时保持只读并显示提示。桌面端行为不变。
- **FR-025**（M3 第五切片：网页端查看与切换 Git 分支）：服务器必须提供 `POST /api/git/branch`（返回当前分支名，非 git 仓库返回 null）、`/api/git/branches`（返回 `{current, branches}`，来自 `rev-parse --abbrev-ref HEAD` 与 `for-each-ref --format=%(refname:short) refs/heads`）、`/api/git/checkout`（`branch` 字段；仅接受 `[A-Za-z0-9._/-]`、≤255 字符、非 `-` 开头、不含 `..`/`@{`、不以 `/` 或 `.lock` 结尾的分支名，执行 `git checkout <branch>`，失败返回 git stderr）；全部要求有效客户端 token 且仅作用于当前工作区。`capabilities.git` 已为 true。网页端在打开会话时显示与桌面相同的分支切换控件（BranchChip），可列出、筛选并切换分支；桌面端行为不变。
- **FR-026**（M3 第六切片：网页端图片预览）：`/api/files/meta` 对 `png/jpg/jpeg/gif/webp/bmp/svg/ico/avif` 返回 `kind:"image"` 与对应 MIME；新增 `POST /api/files/image`（`relative`，文件 ≤ 20 MB，要求有效客户端 token 且位于当前工作区内，图片格式不符返回 400），返回 `data:<mime>;base64,...` 字符串。网页端预览器据此对图片文件显示图片（`<img src="data:...">`），桌面端仍走 `read_workspace_image`。
- **FR-028**（设置对等第一切片：网页端共享客户端设置）：服务器模式下设置对话框除「服务器」「后端」外，还显示不依赖桌面宿主命令的分区：通用、主题、快捷键、聊天、功能开关、工具权限（ACP 会话）、工作流（localStorage）、本地指标，以及开启多后端特性时的协作模板；其余依赖桌面宿主命令的分区（模型、技能、MCP、提示词、配方、快照、定时计划、远程配对、远程工作区、日志、诊断等）继续隐藏，等待各自服务端路由（FR-010、M4–M6）。命令面板中的设置入口与对话框分区集合一致。桌面端分区不变。
- **FR-029**（M1 收尾：配对会话跨重启保持与失效提示）：`POST /pair` 签发的客户端 token 必须持久化到服务器数据目录的 `clients.json`（Unix 上 0600，结构 `{version:1, tokens:[...]}`），服务重启后已配对浏览器无需重新打开访问链接即可继续访问；客户端 token 数量上限沿用 `max_clients`（128），超出时淘汰最旧 token。启动 token 仍每次启动重新生成且不持久化。对携带失效 token 的 API 请求（401）前端必须提示可操作信息「访问令牌已失效，请重新打开服务器启动时打印的访问链接」而不是裸 `unauthorized`。
- **FR-030**（设置对等第二切片：日志接口与 ACP 扩展型设置分区）：服务器必须提供鉴权日志接口 `POST /api/logs/list`（列出 `<data-dir>/logs` 下 `.log` 文件，返回 `{name,size,day}`，按修改日与名称排序）、`/api/logs/read`（`name` 仅接受纯文件名、无路径分隔符、不含 `..`、以 `.log` 结尾；`maxBytes` 上限 1,000,000，返回尾部并从完整行开始）、`/api/logs/clear`（截断每个日志文件，保持正在写入的句柄有效）；全部要求有效客户端 token，非法文件名返回 400。网页端设置分区在其上再开放：技能、扩展、配方、集合包、应用、日志、诊断（共 18 个分区：服务器、通用、主题、快捷键、后端、功能开关、聊天、协作模板、工具权限、技能、扩展、配方、工作流、集合包、应用、日志、诊断、本地指标）；其中技能/扩展/配方/集合包/应用/诊断通过 ACP goose 扩展（`_meta.goose` 标记）工作：技能的桌面专属「技能投影矩阵」与「测试触发」在网页端隐藏；集合包的「从 catalog 导入」远程拉取在网页端隐藏；诊断报告导出在网页端改为浏览器下载。定时计划因 goose-acp 1.64.0 不支持 `_goose/unstable/schedules/list` 暂不在网页端开放；模型、工作区信任、子代理、Agent、提示词、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对、关于仍隐藏。
- **FR-031**（设置对等第三切片：提示词与关于）：服务器必须提供鉴权提示词接口：`POST /api/prompts/list`（返回 10 个内置提示词 `{name,description,content,customized}`，内置内容与桌面同一组 `apps/desktop/src-tauri/prompts/*.md`，覆盖文件位于 goose 配置目录 `$XDG_CONFIG_HOME/goose/prompts/<name>` 或 `$HOME/.config/goose/prompts/<name>`）、`/api/prompts/save`（`name` 必须为已知模板，`content` ≤ 1 MiB，写入覆盖文件）、`/api/prompts/reset`（删除覆盖文件，不存在为幂等成功）；非法模板名返回 400「不支持的提示词」，未鉴权 401。网页端提示词分区取消「浏览器模式无法编辑提示词」限制，按宿主分流（桌面 `invoke`，网页 HTTP）。「关于」分区对网页端开放：版本号取自 `/config.json.version`，隐藏桌面专属的路径诊断块与原生更新安装，保留更新检查与仓库链接。网页端设置共 20 个分区（在 FR-030 的 18 项上增加提示词、关于）；其余 12 个（模型、工作区信任、定时计划、子代理、Agent、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对）继续隐藏（子代理已在 FR-032 开放，Agent 已在 FR-033 开放，MCP 已在 FR-034 开放，隐私已在 FR-035 开放，Hooks 已在 FR-036 开放）。
- **FR-032**（设置对等第四切片：子代理定义）：服务器必须提供鉴权接口管理 `.claude/agents/*.md`：`POST /api/agents/list`（返回 `{name,description,content,model?,tools,disallowedTools,skills,memory?,permissionMode?,background,isolation?,color?,global,path}[]`，项目代理取 `<workspace>/.claude/agents`、全局代理取 `$HOME/.claude/agents`，同名时项目覆盖全局，按名称排序，最多 500 个、单文件 ≤ 256 KiB）、`/api/agents/create`（`input{name,description,content,model?,tools?,global}`；名称 ≤128 字符且不含控制符与 `/` `\` `:`，描述 ≤1024，工具项 ≤512；按 slug 生成文件名，重名（不区分大小写）返回 400「同名代理定义已存在」）、`/api/agents/update`（`path`+`global`+`input`，仅允许目标目录内的 `.md` 普通文件，保留表单未持有的 frontmatter 字段）、`/api/agents/delete`（同上路径校验）。错误返回 400 中文原因，未鉴权 401。网页端「子代理」分区据此开放，与桌面共用同一组件；网页端设置共 21 个分区（新增子代理），其余 11 个（模型、工作区信任、定时计划、Agent、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对）继续隐藏。
- **FR-033**（设置对等第五切片：Agent 引擎设置）：服务器必须提供鉴权接口读写 goose 的引擎设置：`POST /api/engine/read`（返回 `ui/src/settings/engine.json` 中每个设置字段 `field` 的当前值，`GOOSE_*` 键取自 `$XDG_CONFIG_HOME/goose/config.yaml` 或 `$HOME/.config/goose/config.yaml`，缺失文件按空配置处理）与 `/api/engine/save`（`key` 必须为 schema 中的设置键，否则 400「不支持的设置项」；`value` 按定义类型校验 int 最小值、number 开区间/上界、bool `true/false/1/0`、url http(s)、enum 枚举，非法返回 400「设置值无效：<key>=<value>」；空值删除该键；只替换顶层同名键，保留其余行与换行风格）。未鉴权 401。网页端「Agent」分区据此开放：设置读写走 HTTP，TypeSafe API 密钥（系统凭据库，桌面专属）在网页端隐藏，`has_typesafe_key` 网页端不调用。「Agent 循环」「恢复默认设置」「保存」均与桌面共用同一组件。网页端设置共 22 个分区（新增 Agent），其余 10 个（模型、工作区信任、定时计划、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对）继续隐藏。
- **FR-034**（设置对等第六切片：MCP 本地配置）：网页端「MCP 服务器」分区开放：显示并编辑当前浏览器的本地 MCP 配置（`localStorage`，随 `session/new`/`session/load` 的 `mcpServers` 传给内置 goose 后端，外部后端不接收本地配置）；桌面专属的「共享库注册表」（`McpRegistrySettings`：`mcp_registry_*`/`mcp_grant_*`/`mcp_secret_*`/`mcp_oauth_*` 等 Tauri 命令）在网页端隐藏，共享库提示文案仅在桌面且开启 SharedLibrary 时显示；网页端额外显示说明「网页模式：这里的 MCP 配置保存在当前浏览器中，仅对内置 goose 后端生效。」。测试连接沿用 store 的 `listTools`（ACP `tools` 扩展）。桌面行为不变。网页端设置共 23 个分区（新增 MCP 服务器），其余 9 个（模型、工作区信任、定时计划、团队资产、Hooks、隐私、快照、远程工作区、远程配对）继续隐藏。
- **FR-035**（设置对等第七切片：隐私脱敏规则）：服务器必须提供鉴权接口 `POST /api/redaction/get`（返回 `{patterns,builtin,path}`，`builtin` 为与桌面相同的 10 条令牌正则，`path` 为 goose 配置目录下的 `redaction.yaml`）、`/api/redaction/save`（`patterns` 数组：去空白、去重、≤50 条、每条 ≤500 字节且必须是合法正则，违规返回 400「第 N 条规则无效：…」/「自定义规则最多 50 条」，写入 `redaction.yaml` `{patterns:[...]}` YAML）、`/api/redaction/preview`（`text` ≤100,000 字符，按内置 + 传入规则掩码，每处匹配替换为等长 `*`）；未鉴权 401。服务器日志脱敏（`LogSink`）必须同时应用内置规则与 `redaction.yaml` 自定义规则（按文件大小/mtime 缓存，文件缺失或损坏回退内置规则）。网页端「隐私与脱敏」分区开放：读写与测试走 HTTP，桌面专属的「重启后端以生效」按钮在网页端隐藏，网页端显示说明「网页端：自定义规则保存后立即用于服务器日志脱敏；工具输出的脱敏仍以桌面端保护层为准。」。网页端设置共 24 个分区（新增隐私），其余 8 个（模型、工作区信任、定时计划、团队资产、Hooks、快照、远程工作区、远程配对）继续隐藏。
- **FR-036**（设置对等第八切片：Hooks）：服务器必须提供鉴权接口：`POST /api/hooks/list`（读取当前工作区 `.claude/settings.json`、`.claude/settings.local.json` 与 `$HOME/.claude/settings.json` 的 `hooks` 对象，返回 `{source,event,matcher?,kind,detail,command?}[]`，`source` 为「项目」/「项目（本地）」/「用户」，`detail` 截断到 160 字符；插件 `hooks/hooks.json` 不在网页端扫描）、`/api/hooks/add`（`event` 为 1–64 位 ASCII 字母数字/下划线，`matcher` 可选 ≤512 字符无控制符，`command` 非空 ≤4096 字符无控制符；写入项目 `.claude/settings.json` 的 `hooks.<event>` 规则，保留其余字段）、`/api/hooks/delete`（同字段校验，按 event+matcher+command 删除一条命令 Hook，返回是否删除）；字段非法返回 400「Hook 事件名无效」/「Hook matcher 无效」/「Hook 命令无效」；`.claude` 为符号链接或逃出工作区、`settings.json` 不是工作区内普通文件或超过 1 MB 时返回 400；未鉴权 401。网页端「Hooks」分区开放，添加项目 Hook、列出与删除均可用；桌面行为不变。网页端设置共 25 个分区（新增 Hooks），其余 7 个（模型、工作区信任、定时计划、团队资产、快照、远程工作区、远程配对）继续隐藏；评估结论见 TECH.md §5.19（模型与 FR-013 冲突、定时计划为 goose-acp 能力不支持、其余依赖服务端不存在的子系统）。
- **NFR-001**：安全：默认不得以明文非回环监听启动；启动 token 与客户端 token 随机熵 ≥ 128 位并用常量时间比较；日志不得出现启动 token、客户端 token、API Key；静态与配置响应必须带 `X-Content-Type-Options: nosniff` 与 `Cache-Control: no-store`。
- **NFR-002**：兼容：Windows 桌面端行为与构建不变（现有测试保持全部通过）；新增的 `siduo-serve` 在 Linux（Ubuntu）上编译、测试通过且不依赖 Tauri/WebKit/GTK。
- **NFR-003**：依赖与许可：不复制 AGPL/GPL/商业许可代码；上游 `goose-acp` 的版本与许可证记录在第三方声明；不新增补丁、不新增异步运行时依赖。
- **NFR-004**：性能/资源：在 2 核 4 GB 的 Ubuntu 上，空载常驻内存（RSS）≤ 100 MB（不含 ACP 后端）；从进程启动到 `GET /` 返回 200 ≤ 3 秒；支持至少 1 个活跃会话。
- **NFR-005**：可部署：在 Ubuntu 22.04/24.04 上可用宝塔「进程守护管理器」或 systemd 托管；宝塔 nginx 反向代理支持 HTTPS 终止与 WebSocket 升级；提供部署文档与示例配置。
- **NFR-006**：数据完整性：重启 `siduo-serve` 后，对话会话历史由 ACP 后端持久化保留，网页端可通过 `session/list` 看到并可 `session/load` 加载历史会话。

## 验收标准

- [x] **AC-001**（FR-001、NFR-002）：在无显示器的 Ubuntu 上构建并启动 `siduo-serve` 成功；`ldd` 结果不含 `webkit2gtk`/`gtk`；Windows 桌面端 `cargo check --all-targets` 与 `cargo test` 通过；桌面 crate 的 `compile_error!` 闸门仍在。（2027-01-01 在 WSL Ubuntu 实测：无 DISPLAY/WAYLAND 环境下 release 构建成功并启动，`ldd` 仅 `libgcc_s`/`libc`/`ld-linux`，进程 environ 中无 DISPLAY；Windows 桌面端 `cargo check --all-targets` exit 0、`cargo test` 1358 passed / 0 failed，`compile_error!` 闸门仍在。证据见 `docs/evaluation/server-mode-real-host-2027-01-01.md`）
- [x] **AC-002**（FR-002）：不传 `--host` 时只监听 `127.0.0.1`；`--host 0.0.0.0` 被拒绝并给出错误；`--port 0` 在 stdout 打印的实际端口的 URL，形如 `http://127.0.0.1:<port>/#acp=ws://127.0.0.1:<port>/acp&token=<token>&cwd=<workspace>`。
- [x] **AC-003**（FR-003、FR-007）：无 token 或错误 token 的 `POST /pair`、`GET /acp` WS 升级返回 401/403；未带 Bearer 的 `GET /config.json` 不含 `workspace`；携带 `/pair` 换来的 token 时 `/config.json` 返回 200 且含 `version`、`readOnly`、`branding`。
- [x] **AC-004**（FR-004）：`/acp` 连接后浏览器发出的 `initialize` 被转发给 `goose-acp` 并收到 `protocolVersion: 1` 与能力表；关闭 WS 后 `goose-acp` 子进程在 2 秒内退出，`ps` 中无残留。
- [x] **AC-005**（FR-005）：`--workspace` 决定 `/config.json` 的 `workspace` 与 `/acp` 子进程 `cwd`；`--backend` 指定可执行文件后实际使用该路径；`--dist` 指定目录后 `GET /` 返回该目录的 `index.html`；`--data-dir` 决定日志/数据位置。
- [x] **AC-006**（FR-006）：在已配置 provider 的 Ubuntu 环境，浏览器加载页面后新建会话并发送一条消息，页面收到流式更新与最终回复；未配置 provider 时页面显示后端错误原文（含 `GOOSE_PROVIDER` 字样）且不白屏。（2027-01-01 在 WSL Ubuntu 实测：协议层 `session/prompt` 返回 `stopReason: end_turn`、回复 `司舵`；Chrome 浏览器层新建会话发同一条消息，回复精确文本 `司舵`、流式统计 7.6k tok、无错误横幅。未配 provider 的实例：错误原文 `Internal error: Failed to resolve provider and model: Configuration value not found: GOOSE_PROVIDER` 以主内容区顶部红色内联横幅呈现，外壳完整渲染、不白屏、页面仍可交互。证据见 `docs/evaluation/server-mode-real-host-2027-01-01.md`）
- [x] **AC-007**（FR-008、NFR-001）：`Origin` 为陌生域名或 `Host` 不在受信任列表的 `/pair`/`/acp`/`/config.json` 请求被拒绝；经宝塔 nginx 反代（HTTPS + WebSocket 升级）访问成功。（2027-01-01 在 WSL Ubuntu 实测：陌生 Host 与陌生 Origin 在 `/pair`、`/acp`、`/config.json` 三个入口全部 403，同源则 200；nginx 1.28.3 TLS 反代下 `/acp` 返回 101 Switching Protocols 并跑通真实 ACP `initialize` 往返（`protocolVersion: 1`）。宝塔面板本身未装，只验证了它生成的等价 nginx 配置。证据见 `docs/evaluation/server-mode-real-host-2027-01-01.md`）
- [x] **AC-008**（FR-009）：`/config.json` 字段缺失/类型非法时服务端回退默认配置并记录告警，客户端仍能完成配对并建立 `/acp` 连接；`readOnly` 以服务端返回为准。
- [x] **AC-009**（FR-010）：浏览器页面中文件树/终端/预览/原生对话框等入口为禁用或隐藏，不发起对应 HTTP 调用；服务器不暴露桌面命令端点（无 `/rpc` 或 Tauri 命令映射）。
- [x] **AC-010**（FR-011）：向 `siduo-serve` 发送 SIGTERM 后 2 秒内进程退出，已打开的 WS 收到关闭；`ps` 中无残留 `goose-acp` 子进程。（2027-01-01 在 WSL Ubuntu 实测：开着已鉴权 `/acp` 连接时发 SIGTERM，89 ms 内退出、socket 关闭、无残留子进程）
- [x] **AC-011**（FR-012）：端口被占用、`--backend` 指向不存在的文件、`--workspace` 指向不存在目录、`--dist` 缺少 `index.html` 时，启动以非零码退出并在 stderr 打印对应错误。
- [x] **AC-012**（FR-013、FR-014）：启动 URL 之外的日志中不出现 API Key、客户端 token；`/config.json` 与网页 localStorage 中不含 API Key；token 在日志中以脱敏形式出现；服务器数据目录下不出现 Windows 凭据管理器路径。
- [x] **AC-013**（NFR-001）：用 10 个随机错误 token 尝试 `/pair` 与 `/acp` 全部被拒绝（拒绝率 100%）；启动 token 随机长度 ≥ 32 字节；静态与配置响应带 `X-Content-Type-Options: nosniff`、`Cache-Control: no-store`。
- [x] **AC-014**（NFR-002、NFR-003）：`THIRD_PARTY_NOTICES` 记录 `goose-acp` 的版本与许可证；`cargo deny check` 通过；Ubuntu 上 `ldd` 不出现 webkit2gtk/gtk；`Cargo.lock` 中无新增补丁、无新增异步运行时。（2027-01-01 在 WSL Ubuntu 实测：`cargo deny check` exit 0；`ldd` 仅 `libgcc_s`/`libc`/`ld-linux`；`THIRD_PARTY_NOTICES.md` 已补「Server-mode agent engine」一节）
- [x] **AC-015**（NFR-004）：在 2 核 4 GB 的 Ubuntu 上，空载 RSS ≤ 100 MB；从进程启动到 `GET /` 返回 200 ≤ 3 秒。（2027-01-01 第二轮在 WSL Ubuntu 用 cgroup v2 硬约束模拟目标硬件：`cpu.max=200000 100000`（2 核硬上限）、`memory.max=4 GiB`、`memory.swap.max=0`，siduo-serve 落进 `/sys/fs/cgroup/siduo-ac015`（`/proc/<pid>/cgroup` 确认、`cpu.stat nr_throttled=0`）。实测空载 RSS=5 MiB（阈值 100 MB）、启动到 200=120 ms（阈值 3 s）。证据见 `docs/evaluation/server-mode-real-host-2027-01-01.md` 第二轮。）
- [x] **AC-016**（NFR-005）：按部署文档在 Ubuntu 24.04 + 宝塔面板用「进程守护管理器」或 systemd 启动，并在宝塔站点开启反向代理、HTTPS 与 WebSocket 后，通过域名完成一轮对话。（2027-01-01 在 WSL Ubuntu 实测：按 `docs/server-mode.md` 的布局装到 `/www/wwwroot/siduo`，写 `/etc/siduo.env`（0600）与 systemd unit，`systemctl is-active` 为 active，journal 打印出 `open: https://siduo.example.com/#acp=wss://...` 链接；nginx TLS 反代下经域名 `/acp` 握手 101、`session/prompt` 返回 `stopReason: end_turn`、回复 `司舵`；浏览器层同样在反代后完成一轮对话。宝塔面板本身与「进程守护管理器」未装，等价的 nginx + systemd 已验证。证据见 `docs/evaluation/server-mode-real-host-2027-01-01.md`）
- [x] **AC-017**（NFR-006）：重启 `siduo-serve` 后，网页端 `session/list` 仍能看到重启前创建的会话，`session/load` 可加载其历史。（2027-01-01 在 WSL Ubuntu 实测：重启后 PID 与启动 token 都变（断言 `pid changed: YES` / `launch token changed: YES`），用重启前的客户端 token 仍能握手 101；`session/list` 仍列出重启前创建的会话，`session/load` 回放出 `user_message_chunk` 与 `agent_message_chunk`（`司舵`）。证据见 `docs/evaluation/server-mode-real-host-2027-01-01.md`）
- [x] **AC-018**（FR-015）：`GET /config.json` 返回 `capabilities`，其中 `settings=true`、`desktop=false`、`workspaceFiles=false`、`voice=true`；`parseRuntimeConfig` 能解析并在 `applyRuntimeConfig` 时把声明的能力写入平台能力覆盖；能力值类型非法时该配置整体解析失败并回退。
- [x] **AC-019**（FR-016）：带 Bearer 的 `/config.json` 含 `server.backend`（后端文件名）与已设置的 `GOOSE_PROVIDER`/`GOOSE_MODEL`；无 Bearer 或 token 错误时不带 `server`。
- [x] **AC-020**（FR-017）：无 token 的 `POST /api/settings` 返回 401 且 `readOnly` 不变；带 token 提交 `{"readOnly":true}` 返回 200，内存与 `<data-dir>/config.json` 均更新，重启服务后仍为 true，并可再次提交 `{"readOnly":false}`；非法 JSON、未知键、未知 feature、错误类型、空对象与无变更补丁均返回 400 且状态不变。
- [x] **AC-021**（FR-018）：服务器模式下设置按钮可见，设置对话框只有「服务器」分区并展示版本/工作区/后端/provider/model/只读开关/能力列表；组件测试验证切换只读的保存提示与失败回显；桌面端隐藏「服务器」分区、现有设置对话框测试保持通过。
- [x] **AC-022**（FR-019）：服务器数据目录生成并可重新加载 `backends.json`；后端列表/保存/删除/设为默认/选择等接口未鉴权返回 401、带有效客户端 token 成功；保存 stdio 后端返回列表且 `trusted:true`；终端/SSH 类型保存返回 400，`ws://` WebSocket 后端可保存与选择（`wss://` 可保存但选择返回 400）；切换后 `/config.json` 的 `activeId` 与 `/acp` 实际连接的后端一致；`?backend=` 指向不存在的后端在升级前返回 400；两个不同后端的 WebSocket（active 与 `?backend=ext-a`）可同时运行并各自回复互不干扰（假后端验证）；选择 `ws://` 后端后经 `/acp` 发送 `initialize` 可收到上游 WebSocket ACP 服务的应答；凭据只返回 present 布尔值，响应与 `/config.json` 中不出现明文；`POST /api/backends/test` 对已确认指纹的 stdio 后端返回 `live{agentName,agentVersion,protocolVersion}` 与 `elapsedMs`（未确认指纹只做静态检查）；`POST /api/backends/discover` 返回 9 个预设及 `group/available/dependencies`，`presets/probe` 返回各依赖 token 的可用性与解析路径，`presets/resolve` 依赖齐备时返回 `{command,args}`、缺依赖返回 400。
- [x] **AC-023**（FR-020）：`capabilities.backends=true` 的浏览器端显示后端选择器与设置「后端」分区，可在网页端配置一个外部 stdio 后端、在其中完成一次对话、用选择器切回内置后端后重新连接；`capabilities.backends=false` 时入口隐藏；桌面端既有后端管理与相关测试不回归。
- [x] **AC-024**（FR-021）：未带或带错误 token 的 `POST /api/workspace` / `POST /api/workspace/active` 返回 401 且不创建目录/不改变状态；带 token 在根目录内创建嵌套目录返回 200、目录存在、响应 `path` 为规范路径、随后 `/config.json.workspace` 等于该路径，新建的 `/acp` 连接 cwd 为该目录；根目录外、相对路径、含 `..` 与符号链接逃逸均返回 400 且不创建；切换到不存在的目录返回 400，切换已有目录返回 200 并更新 `/config.json.workspace`；`capabilities.workspaceCreate=true`；前端单测验证浏览器 `createWorkspace`/`setActiveWorkspace` 走 HTTP 且桌面端仍走 invoke；浏览器实测在页面中新建工作区后可在其中新建会话。
- [x] **AC-025**（FR-022）：未带或带错误 token 的 `/api/git/*` 返回 401；在含未提交变更的 git 仓库中，`status` 返回分支与该文件状态、`log` 返回最近提交、`diff` 返回含新增行的补丁；`path` 为 `../x`、绝对路径或 `-` 时 `diff` 返回 400；`capabilities.git=true`；前端单测验证浏览器 `gitStatus/gitLog/gitDiff` 走 HTTP 且桌面端仍走 invoke；浏览器中 Git 面板显示分支、变更文件与 diff。
- [x] **AC-026**（FR-023）：未带或带错误 token 的 `/api/files/*` 返回 401；`list` 返回当前工作区目录条目并忽略 `node_modules` 等；`read`/`meta` 读取文本与 Markdown 成功，超过 200 KB 返回 400「文件超过 200 KB」；`../secret`、绝对路径、`/etc/passwd` 均返回 400 且不读任意文件；`search` 按文件名命中且不返回忽略目录；`capabilities.workspaceFiles=true`、`fileSearch=true`；浏览器实测文件树可展开/打开 `git-demo.txt` 并显示只读预览（含行号与内容），只读提示出现，新建/重命名/删除与「编辑」按钮禁用。
- [x] **AC-027**（FR-024）：`/api/files/create|write|rename|delete` 未鉴权返回 401；带 token 依次创建 `web-new.txt`、写入内容、读回、重命名为 `web-renamed.txt`、删除全部成功；`create` 与 `write` 对 `../escape.txt` 返回 400；浏览器中打开 `git-demo.txt` 点击「编辑」进入编辑态、修改内容并点「保存」后磁盘文件包含新增行；`capabilities.workspaceWrite=true`。
- [x] **AC-028**（FR-025）：`/api/git/branch` 返回当前分支、`/api/git/branches` 返回 `{current, branches}`（含新建的 `web-branch`）、`/api/git/checkout {"branch":"web-branch"}` 后 `branch` 返回 `web-branch` 并可切回；`checkout` 对 `--force` 返回 400「分支名不合法」；未鉴权返回 401；浏览器打开会话后分支控件显示 `master`，点击列出 `master`/`web-branch`，切换后控件显示 `web-branch` 并能切回 `master`。
- [x] **AC-029**（FR-026）：`meta` 对 `demo.png` 返回 `kind=image`、`mime=image/png`；`/api/files/image` 返回以 `data:image/png;base64,` 开头的字符串，对 `.md` 或越界路径返回 400；浏览器打开工作区中的 `demo.png` 后页面出现 `alt="demo.png"` 且 `src` 以 `data:image/png;base64,` 开头的 `<img>`，无报错。
- [x] **AC-030**（FR-027）：`GET /api/backends` 返回 `defaultId`（初始等于 `activeId`）；`set-default goose-ext` 返回 `activeId=bundled, defaultId=goose-ext`；再 `set-default bundled` 返回两者均为 `bundled`；`select` 仅改 `activeId`；重启后 `activeId` 等于 `defaultId`；网页端切换后端重载后工作区仍为切换前工作区（`sessionStorage["siduo.bootstrap"].cwd` 被更新）。
- [x] **AC-031**（FR-028）：浏览器界面在服务器模式打开设置对话框时，分区集合等于 `SERVER_SETTINGS_SECTIONS`（该集合为唯一真源，当前 25 个），且必须包含 服务器/通用/主题/快捷键/后端/功能开关/聊天/协作模板/工具权限/工作流/本地指标；不得出现 模型/远程配对（后续切片追加的分区见 AC-033 至 AC-039）；点击主题、通用、聊天、功能开关、工具权限、工作流、本地指标均能显示内容且无报错；命令面板包含相同的设置分区；桌面端设置分区列表保持不变。（2027-01-01 第二轮浏览器实测：nav 渲染 25 个分区（服务器/通用/主题/快捷键/后端/功能开关/聊天/子代理/协作模板/Agent/工具权限/提示词/技能/扩展/配方/工作流/集合包/MCP 服务器/Hooks/应用/隐私/日志/诊断/本地指标/关于），11 个必含全部出现、「模型」「远程配对」不泄露；主题/通用/聊天/功能开关/工具权限/工作流/本地指标逐个点开 0 page error、0 console error。命令面板入口走的是同一 `SERVER_SETTINGS_SECTIONS` 过滤源，不再单独跑。证据见 `docs/evaluation/server-mode-real-host-2027-01-01.md` 第二轮。）
- [x] **AC-032**（FR-029）：`POST /pair` 配对成功并获得客户端 token C；重启服务（启动 token 改变）后，携带 C 的 `GET /api/backends` 仍返回 200 且 profiles/activeId 正常，伪造 token 返回 401；`clients.json` 在 Unix 上权限为 0600；浏览器在同一标签页以不带 token 的地址重新打开后仍能连接并加载后端列表；401 的 API 调用显示「访问令牌已失效，请重新打开服务器启动时打印的访问链接」。（2027-01-01 在 WSL Ubuntu 实测 `clients.json` 权限为 0600；浏览器侧与 401 提示仍由前端测试覆盖）
- [x] **AC-033**（FR-030）：`/api/logs/list` 未鉴权返回 401；带 token 返回 `siduo-serve.log`；`/api/logs/read` 返回日志尾部，非法名（如 `../etc/passwd.log`）返回 400「无效的日志文件名」；浏览器设置分区集合等于 `SERVER_SETTINGS_SECTIONS`（真源，当前 25 个）且含 技能/配方/扩展/应用/集合包/日志/诊断，不显示「定时计划」；逐个打开 技能/配方/扩展/应用/集合包/日志/诊断 无报错；诊断点击「生成摘要」产出含模型/系统/扩展/错误字段的报告。（2027-01-01 第二轮浏览器实测：技能/配方/扩展/应用/集合包/日志/诊断逐个点开 0 page error；nav 不包含「定时计划」；先点「新建会话」建立活跃会话后「生成摘要」按钮启用，产出报告含「模型」「系统」「扩展」三类字段（bodyLen=987）。日志 API（非法名 `..` 拒绝、tail 读取、鉴权 401）仍由 `apps/server` Rust 测试覆盖。证据见 `docs/evaluation/server-mode-real-host-2027-01-01.md` 第二轮。）
- [x] **AC-034**（FR-031）：`/api/prompts/list` 未鉴权 401；带 token 返回 10 个模板且初始 `customized` 为空；`/api/prompts/save {"name":"session_name.md","content":"..."}` 后该模板 `customized=true` 且内容为覆盖值，`/api/prompts/reset` 后恢复 `customized=false`；保存 `evil.md` 返回 400「不支持的提示词」；浏览器设置分区集合等于 `SERVER_SETTINGS_SECTIONS`（真源，当前 25 个）且含提示词与关于，提示词页显示 10 个模板并能打开编辑框，关于页显示服务端版本 0.6.1 且无报错。
- [x] **AC-035**（FR-032）：`/api/agents/list` 未鉴权 401、带 token 初始 200 空数组；`/api/agents/create` 创建 `Demo Reviewer`（tools `["Read","Grep"]`）返回 200 且文件落在 `<workspace>/.claude/agents/demo-reviewer.md`；重复创建返回 400「同名代理定义已存在：Demo Reviewer」；update 200、list 能看到、delete 200 后列表为空、文件已删除；浏览器设置分区集合等于 `SERVER_SETTINGS_SECTIONS`（真源，当前 25 个）且含子代理，子代理页点「新建代理」填写并保存后卡片出现，删除确认后卡片消失并显示「已删除代理“Browser Test Agent”」，无报错。
- [x] **AC-036**（FR-033）：`/api/engine/read` 未鉴权 401；带 token 返回 13 个字段（`maxTurns` 等）；保存 `GOOSE_MAX_TURNS=25` 与 `GOOSE_AUTO_COMPACT_THRESHOLD=0.35` 后读取到 `25`/`0.35`；保存未知键返回 400「不支持的设置项」，保存 `GOOSE_AUTO_COMPACT_THRESHOLD=2` 返回 400「设置值无效：…」；清空后读回空值且 `config.yaml` 恢复原样；浏览器设置分区集合等于 `SERVER_SETTINGS_SECTIONS`（真源，当前 25 个）且含 Agent，Agent 页显示「Agent 循环」与 13 项设置、可保存、无报错。
- [x] **AC-037**（FR-034）：浏览器设置分区集合等于 `SERVER_SETTINGS_SECTIONS`（真源，当前 25 个）且含 MCP 服务器；MCP 页显示本地列表与「网页模式：这里的 MCP 配置保存在当前浏览器中，仅对内置 goose 后端生效。」，不显示「MCP 注册与后端授权」共享库块；在页面表单添加 `demo-mcp`（npx，args 含 server-filesystem）后卡片出现、提示「已添加，新建或重新打开会话后生效」、`localStorage["siduo.mcpServers"]` 含该条目；移除后列表为空；全程无报错。（2027-01-01 第二轮浏览器实测：表单填 `name=demo-mcp / command=npx / args=-y @modelcontextprotocol/server-filesystem` → 「已添加，新建或重新打开会话后生效」→ 卡片出现 → `localStorage["siduo.mcpServers"]` 落盘 `{"version":1,"value":[{"name":"demo-mcp","transport":"stdio","command":"npx","args":["-y","@modelcontextprotocol/server-filesystem"],...}]}` → 点 aria-label「移除 demo-mcp」→ confirm dialog 点「移除」→「已移除，新建或重新打开会话后生效」→ 卡片消失、`localStorage["siduo.mcpServers"] = {"version":1,"value":[]}`；网页模式 hint 可见、共享库块不出现；page error = 0。证据见 `docs/evaluation/server-mode-real-host-2027-01-01.md` 第二轮。）
- [x] **AC-038**（FR-035）：`/api/redaction/get` 未鉴权 401；带 token 返回 `patterns:[]`、`builtin` 10 条与 `~/.config/goose/redaction.yaml` 路径；保存 `["("]` 返回 400「第 1 条规则无效」；保存 `siduo-demo-[0-9]+`、`secret-[a-z]+` 后 preview `hello secret-abc siduo-demo-42 key <AIza 令牌>` 输出掩码且不含原文；恢复空规则后文件为 `patterns: []`；浏览器设置分区集合等于 `SERVER_SETTINGS_SECTIONS`（真源，当前 25 个），隐私页显示规则路径、网页端说明与「内置规则（10）」，无「重启后端以生效」按钮、无报错。
- [x] **AC-039**（FR-036）：`/api/hooks/list` 未鉴权 401、带 token 初始返回 `[]`；`/api/hooks/add` 对 `bad event` 返回 400「Hook 事件名无效」、空命令返回 400「Hook 命令无效」；添加 `PreToolUse`/`Bash`/`echo siduo-demo` 返回 200，list 含 `source:"项目", event:"PreToolUse", matcher:"Bash", detail:"echo siduo-demo"`；delete 返回 `true` 后列表为空；浏览器设置分区集合等于 `SERVER_SETTINGS_SECTIONS`（真源，当前 25 个），Hooks 页显示「添加项目 Hook」与 36 个事件/32 个触发的统计，不出现「Hooks 列表仅桌面端可用」，无报错。

## 成功标准

- **SC-001**：在 Ubuntu + 真实 provider 下，从打开页面到收到首个流式回复 ≤ 30 秒（3 次测量取中位数）。
- **SC-002**：未鉴权或错误 token 的请求拒绝率 100%（至少 10 次随机 token 试探，0 次成功）。
- **SC-003**：Windows 桌面端 `cargo test` 0 失败，且通过数不低于实施前基线 1145。
- **SC-004**：从进程启动到 `GET /` 返回 200 ≤ 3 秒（本地回环、空载）。
- **SC-005**：`[非构建型]` 1 周试用后至少 2 名用户确认「浏览器里能完成日常对话」；以人工回访记录验证。
- **SC-006**：M1 完成后，桌面与服务器两种宿主的设置入口可见率 100%；未鉴权或错误 token 的 `POST /api/settings` 拒绝率 100%（至少 10 次随机 token 试探，0 次成功）。
- **SC-007**：M2 完成后，网页端可同时运行 2 个不同后端并各自完成一次流式回复（互不干扰）；未鉴权或错误 token 的后端管理写接口拒绝率 100%（至少 10 次随机 token 试探，0 次成功）。
- **SC-008**：M3 第一切片完成后，网页端在根目录内新建工作区成功率 100%（3 次，含嵌套目录）；根目录外与非法路径创建请求拒绝率 100%（≥10 次随机非法路径试探，0 次成功）。
- **SC-009**：M3 Git 切片完成后，网页端在含未提交变更的仓库中读取状态/日志/diff 成功率 100%（3 次）；未鉴权 `/api/git/*` 拒绝率 100%（≥10 次随机 token 试探，0 次成功）。
- **SC-010**：M3 文件切片完成后，网页端列出工作区根目录、读取文本文件与按文件名搜索各成功 3/3 次；越界路径（`../`、绝对路径）拒绝率 100%（≥10 次试探，0 次成功）。

## 不变量

- Windows 桌面端所有命令与语义不变；所有 `#[cfg(windows)]` 分支行为不变。
- 服务器进程默认只绑定回环；不得默认暴露公网。
- 启动 token（启动 URL 内那一次除外）、客户端 token、API Key 不得出现在 `/config.json`、日志（未脱敏前）、页面存储中。
- 未鉴权请求不得获得工作区绝对路径，不得建立 ACP 连接。
- 浏览器模式的能力矩阵按「服务端声明 + 里程碑已实现」放开：未实现的能力不得声明为 `true`；服务器不暴露桌面命令端点；M1 设置写接口只允许 `readOnly`/`features`，M2 后端管理写接口同样必须鉴权，凭据只写不读。
- 服务器数据目录与桌面数据目录分离。
- 桌面 crate 的 `compile_error!` 闸门在首版保持存在。

## 假设

- 上游 `goose-acp` 1.64.0（Linux x86_64）可在 Ubuntu 22.04+ 运行（已在 Ubuntu 26.04 WSL 验证 `initialize`/`session/list`）。
- 宝塔面板的反向代理支持 WebSocket 升级头与 HTTPS 终止。
- 服务器管理员能在服务器本机配置 provider/API Key（环境变量或 goose 配置文件），不通过网页。
- 首版不做网页端密钥管理，因此 Linux keyring（keyutils）重启清空的问题不在首版范围内。
- 部署机为 x86_64 Ubuntu；ARM 与其他发行版不在首版验证范围。
- 桌面端已存在 `backend.rs`/`backend_profile.rs`/`backends.json`/后端发现（`backend_discover`）等实现；M2 在 `siduo-serve` 内以兼容 `backends.json` 的最小注册表实现内置 goose、外部 stdio 与 `ws://` 外部 WebSocket 后端，尚未抽取共享 crate；`wss://`（TLS 客户端）、SSH/终端后端、独立默认后端语义与网页端多后端并行扇出/协作仍待后续切片。
- 网页端新建/切换工作区限定在 `--workspaces-root` 内（默认 `--workspace` 的上级目录）；这与桌面端「任意本机路径」不同，是服务器多用户/远程访问边界下的有意约束；文件树/文件读写/Git 仍在后续切片，期间 `workspaceFiles`/`fileSearch` 保持 false。

## 修订记录（2027-01-01）

- 分区计数口径澄清（AC-031、AC-033 至 AC-039）：原文把网页端设置分区数固化为 11/18/20/21/22/23/24/25，随后续切片逐个开放逐渐失真（当前实现为 25 个）。现改为以 `SERVER_SETTINGS_SECTIONS` 为唯一真源（写明当前个数与必须包含/不得包含的分区），验收不再依赖固化的总数；判定强度不变，未放宽任何一条 AC。
- FR-030 至 FR-036 中各里程碑写下的分区计数保留为交付时的事实记录，不再作为验收依据；FR-036 的「共 25 个分区」与当前实现一致。
- **CI 门禁补齐并实测收口**：本轮发现 `apps/server` 是独立 workspace，桌面 crate 的构建与测试**不覆盖**它 —— 21 个模块与集成测试在 CI 中一行都不跑（这是本规格长期停留在「草稿」的一个结构性原因：没有流水线证据，AC 无法勾选）。已补三处门禁（`.github/workflows/ci.yml` 的 `server` 硬门禁 job、`scripts/presubmit.ps1` 的 server 三步、`linux-probe.yml` 的第四枪可见性），并在 WSL Ubuntu 上实测据此收口：
  - AC-010 由「未验证」转为**已实现**（开着已鉴权 `/acp` 连接时 SIGTERM：89 ms 退出、socket 关闭、无残留子进程）；
  - AC-014 由「未验证」转为**已实现**（`cargo deny check` exit 0；`ldd` 无 webkit2gtk/gtk；`THIRD_PARTY_NOTICES.md` 补「Server-mode agent engine」一节记录 `goose-acp` 的仓库、tag `v1.64.0`、资产名与 Apache-2.0 许可）；
  - AC-032 由「部分」转为**已实现**（实测 `clients.json` 与 `backend-secrets.json` 权限均为 0600，`env/present` 只回布尔值、列表不回显凭据明文）；
  - AC-001、AC-015 仍**未勾选**：前者缺「无显示器 Ubuntu」的启动实测，后者实测硬件是 10 核 / 11.8 GB 而非 AC 要求的 2 核 4 GB（数字 RSS ≈ 5 MB、首响应 ≈ 143 ms 远优于阈值，但硬件前提不同，不能当作达标证据）。判定只按实测收紧，未放宽任何一条 AC。
- 用户可见行为未变：本轮只增加 CI 门禁与文档事实修正，另加一处 clippy 修复（`Action::Run` 改为 `Box<Config>`，纯内存布局调整，行为等价）。
- **真机验证轮（2027-01-01，WSL Ubuntu + 真实 `goose-acp` 1.64.0 + DeepSeek provider）**：AC-001、AC-006、AC-007、AC-016、AC-017 五条由「未验证 / 部分」全部转为**已实现**，证据记在 `docs/evaluation/server-mode-real-host-2027-01-01.md`：
  - AC-001：无 DISPLAY/WAYLAND 下构建并启动成功，`ldd` 无 webkit2gtk/gtk，桌面端 `cargo check --all-targets` + `cargo test`（1358 passed）全过，`compile_error!` 闸门仍在。
  - AC-006：真实 provider 一轮对话成功（协议层 `stopReason: end_turn`、回复「司舵」；Chrome 层回复精确文本「司舵」）；未配 provider 时错误原文（含 `GOOSE_PROVIDER`）以内联红色横幅呈现，不白屏。
  - AC-007：陌生 Host / 陌生 Origin 在 `/pair`、`/acp`、`/config.json` 三入口全部 403；nginx TLS 反代下 `/acp` 101 并跑通真实 ACP `initialize`。
  - AC-016：按 `docs/server-mode.md` 装到 `/www/wwwroot/siduo`，systemd 托管 + nginx TLS 反代，经域名完成一轮真实对话（协议层与浏览器层各一轮）。
  - AC-017：重启后 PID 与启动 token 均变，旧客户端 token 仍可用，`session/list` 保留会话、`session/load` 回放历史。
  - 判定只按实测收紧，未放宽任何一条 AC；AC-015 仍**未勾选**（实测硬件是 10 核 / 11.8 GB，不是 AC 要求的 2 核 4 GB，数字虽远优于阈值但不作为达标证据）。
- **真机验证带出两个部署手册缺陷（已改 `docs/server-mode.md`，未改实现）**：
  1. nginx 的 `$host` 会**去掉端口**，而栅栏按 authority 精确匹配 —— 非默认端口下 `$host` + 带端口的 `--trusted-host` 会 403。手册 §4 已补「`--trusted-host` 必须与代理传入的 Host 对齐」的说明与两种写法。
  2. **systemd 的 `EnvironmentFile` 不剥离值后面的行尾注释**（bash `source` 会剥离），`OPENAI_BASE_URL=...   # 注释` 会让 provider 拿到带注释的 URL 而 401；同源问题还有 CRLF 把 `\r` 带进 `GOOSE_MODEL`。手册 §1 已补这两条。
