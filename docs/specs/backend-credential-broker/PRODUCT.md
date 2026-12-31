# 后端凭据代理

- ID：`backend-credential-broker`
- 状态：草稿
- 关联决策：`docs/adr/0011-tool-invocation-governance-gateway.md`（凭据代理有意并入治理 ADR，理由见该 ADR「为什么把凭据代理并入本 ADR」）
- 关联计划：`docs/superpowers/plans/2026-12-30-tool-invocation-governance-gateway.md`（§6 密钥代理、§12.1）
- 关联规格：`docs/specs/tool-governance-gateway/PRODUCT.md`、`docs/specs/multi-backend/PRODUCT.md`（MCP 注册表与凭据注入）、`docs/specs/external-backend/PRODUCT.md`、`docs/specs/remote-workspace/PRODUCT.md`

## 意图

把「每个后端各自拿到可复制的长期密钥」改为「密钥只由宿主网关读取并按后端支持度投放」：外部后端拿到的是绑定会话的短期票据、profile 声明过的环境变量名对应的值，或回环代理地址，而不是可以直接带走的长期凭据。

## 目标

- Windows 凭据管理器只由宿主网关读取；`secrets.rs` / `mcp_secrets.rs` 的读取点收敛到一个入口，既有 key 命名不变。
- 按后端支持度选择三种投放模式之一，并在保护矩阵与设置页写明每个后端实际用的是哪种模式。
- 任何解析出的秘密值都登记进运行时脱敏集，日志、通知、本地控制事件、桥出站帧、审计与报告自动继承掩码。
- 票据绑定 `(backendId, sessionId, incarnation)` 并有短期 TTL；后端重启或会话结束即失效。
- 模式只能按文档升级（A 不得静默降为 B），降级必须同时改规格与矩阵。

## 非目标

- 不防「后端把取到的值转发出去」：模式 A/B 都承认这一残余风险，不做进程内秘密隔离。
- 不代替后端管理 provider 登录或 OAuth 授权流程本身（授权仍在浏览器完成，见 `multi-backend` 的逐 host 授权与 hostId 绑定条目）。
- 不支持把本机凭据投放到远端 host；远端 host 需要凭据时必须用户显式确认发送或远端自持。
- 不新增独立密钥服务或网络代理进程。
- 不改变 `backends.json`、grant/registry/manifest 的既有格式与版本。

## 功能需求

- **FR-001**：系统必须提供三种凭据投放模式并按后端支持度选择：A 短期票据 + 回环 broker（内置 goose 经补丁缝隙；未来任何愿意读 env 契约的后端）、B 子进程环境变量（外部 stdio、终端托管、SSH）、C 回环 HTTP 代理（OAuth MCP 已有；provider base URL 仅对支持自定义 base URL 的供应商）。
- **FR-002**：模式 A 的票据必须绑定 `(backendId, sessionId, incarnation)`，TTL 不超过 10 分钟（对齐 `siduo_mcp` 的 `CALLER_TOKEN_TTL_SECS`），并携带 scope；后端重启、会话结束或 incarnation 变化后票据必须失效。
- **FR-003**：模式 B 只注入 profile 显式声明过的环境变量名，值从 Windows 凭据管理器读取，会话结束即销毁；界面与矩阵必须标注「浅代理：子进程可读取」，不得宣称「密钥不进子进程环境」。
- **FR-004**：模式 C 的后端只拿到 `127.0.0.1:<port>/<不可猜 id>`；网关按请求注入 Authorization，上游返回 401 时执行一次单飞刷新并重试同一请求一次，第二次 401 直接透传、不循环。
- **FR-005**：凭据管理器必须只由网关读取；`secrets.rs`、`mcp_secrets.rs` 的调用点收敛到网关凭据入口，既有 secret key 命名与 target hash 语义不变。
- **FR-006**：任何解析出的秘密值（≥8 字符）必须登记进运行时脱敏集，使日志、通知、本地控制事件、桥出站帧、审计与保护报告继承掩码；少于 8 字符或全为掩码/空白的值不登记。
- **FR-007**：凭据不得写入 `backends.json`、localStorage、会话记录、WebView、治理审计事件或保护报告；审计只记 `{name, backendId, sessionId}`，不记值。
- **FR-008**：不得为兼容而静默把模式 A 降级为模式 B；如需改变某后端的投放模式，必须同时更新本规格、保护矩阵与发布说明，并保留旧票据的失效路径。
- **NFR-001**：不新增后台进程、常驻服务或第三方依赖；broker 沿用既有回环 HTTP 形态与常量时间比较。
- **NFR-002**：broker 并发连接数与请求大小上限沿用现有实现（最多 16 连接），超限必须拒绝而不是排队放大。
- **NFR-003**：秘密值不得进入任何落盘面；`check-redaction-parity.ps1` 的清单一致性门禁必须继续通过（详见 `tool-governance-gateway` 与 `backend-contract` 的脱敏条目）。
- **NFR-004**：新增用户可见文案必须走 `t()` 且中英文成对；「浅代理」与「子进程可读取」的说明必须在设置页与保护矩阵同时可见。

## 验收标准

- **AC-001**（FR-001）：内置 goose 使用模式 A（子进程环境只有 broker URL 与票据，没有秘密值）；外部 stdio 使用模式 B（只有声明过的 env 名被注入）；OAuth MCP 使用模式 C（后端配置里只有回环代理地址）；三者在设置页各显示对应模式名。
- **AC-002**（FR-002）：用过期票据、其他会话票据或其他 incarnation 票据请求 broker 均被拒绝；同一会话在 TTL 内可重复取用；重启后端后旧票据失效。
- **AC-003**（FR-003）：未在 profile 声明名字的 secret 不出现在子进程环境中；扫描子进程 env 与界面文案，确认显示「浅代理：子进程可读取」。
- **AC-004**（FR-004）：代理在上游首次 401 后触发一次刷新并以新令牌重试得到 200；不刷新时透传 401 且只尝试一次；代理地址缺少不可猜 id 时返回 404。
- **AC-005**（FR-005）：全仓检索凭据管理器读取调用点，只剩网关入口；既有 `${secret:...}` 重写与 target hash 校验的测试保持通过。
- **AC-006**（FR-006）：登记一个不匹配任何内置令牌模式的秘密值后，日志行、通知、桥出站帧与报告均把它掩码为等长 `*`；过短值不登记也不误伤普通文本。
- **AC-007**（FR-007）：对 `backends.json`、localStorage、会话记录、审计文件与导出的保护报告做秘密扫描，明文命中数为 0；审计事件只有名字与归属字段。
- **AC-008**（FR-008）：把某后端从模式 A 改为 B 的变更未经规格与矩阵更新时，门禁失败；更新后矩阵显示新模式且旧票据被拒绝。
- **AC-009**（NFR-001）：变更未新增依赖与进程；broker 仍为回环 HTTP 且使用常量时间比较。
- **AC-010**（NFR-002）：并发连接超过 16 时新连接被拒绝且不排队放大；超限请求体被拒绝。
- **AC-011**（NFR-003）：`powershell -File scripts/check-redaction-parity.ps1` 通过；落盘面扫描秘密命中数为 0。
- **AC-012**（NFR-004）：新增文案中英文成对、`i18n.test.ts` 通过；英文界面显示「shallow proxy」说明且不出现中文。

## 成功标准

- **SC-001**：三模式在后端支持矩阵中 100% 标注，未标注模式的后端数为 0。
- **SC-002**：秘密值出现在 `backends.json`、localStorage、会话记录、WebView、审计与报告中的次数为 0。
- **SC-003**：票据越权用例（过期、跨会话、跨 incarnation）拒绝率 100%。
- **SC-004**：模式 C 的 401 单飞刷新用例中，重复刷新请求数为 0（同一 `(hostId, serverId)` 并发只发一次网络请求）。
- **SC-005**：新增依赖数 0、新增常驻进程数 0。

## 不变量

- Windows 凭据管理器只由宿主网关读取；任何渲染层与后端进程都不能直接读凭据管理器。
- 票据必须绑定后端与会话并短期有效；跨会话、跨 incarnation、过期即拒绝。
- 模式 B 只注入声明过的名字，且必须标注为浅代理。
- 秘密值不得进入 `backends.json`、localStorage、会话记录、WebView、审计与报告。
- 模式不得静默降级；降级必须改规格、矩阵与发布说明。
- 本机凭据默认不投向远端 host；需要时由用户显式确认。

## 假设

- 内置 goose 愿意读 `SIDUO_SECRET_BROKER_URL/TOKEN/ENV_NAMES` 契约（现有 `0048` 缝隙已实现按需取用），因此模式 A 可行。
- 外部 stdio 与终端托管后端只能通过环境变量拿到秘密，故按模式 B 处理并标注为浅代理。
- 供应商若不允许自定义 base URL，则无法使用模式 C，只能退回后端自身配置凭据；这一点在矩阵中如实标注。
- 远端 host 不能复用本机回环代理，模式 C 仅适用于本机。
- `check-redaction-parity.ps1` 的目标形态（清单为唯一真源 + 校验阶段断言三处一致）在 G2 落地；本规格不改变其门禁强度。

## 修订记录

- 2026-12-31：初稿（G0 规格先行），与 `tool-governance-gateway` 同批落盘；实现归入计划 G2。
