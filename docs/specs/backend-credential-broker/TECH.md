# 后端凭据代理 — Tech

- 关联 `PRODUCT.md`：`docs/specs/backend-credential-broker/PRODUCT.md`
- 关联决策：`docs/adr/0011-tool-invocation-governance-gateway.md`
- 关联计划：`docs/superpowers/plans/2026-12-30-tool-invocation-governance-gateway.md`（§6）

## 现状代码

- `apps/desktop/src-tauri/src/secret_broker.rs:114`：回环 HTTP `GET /secret?name=`，单一 Bearer token，最多 16 连接，常量时间比较。
- `apps/desktop/src-tauri/src/goose.rs:931-933`：只向内置 sidecar 注入 `SIDUO_SECRET_BROKER_URL` / `SIDUO_SECRET_BROKER_TOKEN` / `SIDUO_SECRET_ENV_NAMES`。
- `patches/goose/0048-secret-hygiene-bundle.patch`：goose 进程内按需取用 + 环境清理（broker 客户端属「缝隙」，正则块属「桥基线」；2026-12-29 由 `0048 + 0051` 合并为 bundle）。
- `apps/desktop/src-tauri/src/secrets.rs`、`mcp_secrets.rs`、`mcp_registry.rs`：MCP 凭据读写、`${secret:...}` 重写与 target hash 校验。
- `apps/desktop/src-tauri/src/mcp_oauth_proxy.rs:1`：OAuth MCP 回环代理，按请求注入 token 并处理 401 单飞刷新（已在用）。
- `apps/desktop/src-tauri/src/terminal_backend.rs:296` 与 `backend.rs`（`backend_env_values`）：外部 stdio / 终端托管只拿到明文环境变量。
- `apps/desktop/src-tauri/src/siduo_mcp.rs:47`：14 个工具、一次性 caller token、TTL 10 分钟、`CallerScope` —— 票据形态的既有参考实现。
- `apps/desktop/src-tauri/src/redaction.rs`、`ui/src/redaction.ts`、`patches/goose/0048-*`：三处同规则的脱敏（`scripts/check-redaction-parity.ps1` 比对）。

## 方案要点

### 1. 凭据入口收敛（FR-005、FR-006）

新增 `apps/desktop/src-tauri/src/governance/credential.rs` 作为唯一读取入口：内部仍调用 `secrets.rs` / `mcp_secrets.rs`（key 命名不变），返回 `SecretLease { name, value_ref, backend_id, session_id, expires_at }`。所有解析出的值在离开该模块前调用 `redaction::register_secret`（≥8 字符、去重、长值优先），保证宿主全链路自动继承掩码。

### 2. 三种投放模式（FR-001 至 FR-004）

| 模式 | 投放内容 | 实现要点 | 残余风险 |
| --- | --- | --- | --- |
| A 票据 + broker | 子进程只有 `URL` + 票据 + `ENV_NAMES` | 票据 `(backendId, sessionId, incarnation)`，TTL ≤ 10 分钟，scope 沿用 `CallerScope` 设计；`secret_broker.rs` 从「全局 token」改为「按票据校验」 | 子进程可把取到的值转发出去 |
| B 子进程 env | 仅 profile 声明过的名字 | 沿用 `terminal_backend.rs:296` 与 `backend_env_values`，值从凭据管理器读，会话结束销毁；`apply_siduo_child_environment` 仍负责清理 `SIDUO_*` 与 broker token | 浅代理：子进程可读 |
| C 回环 HTTP 代理 | `127.0.0.1:<port>/<不可猜 id>` | 复用 `mcp_oauth_proxy.rs` 的注入与 401 单飞刷新；扩到 provider base URL 仅限支持自定义 base URL 的供应商 | 只对 HTTP 型凭据生效 |

模式选择写入后端配置的非秘密字段（`credentialMode`），由矩阵与设置页读取；不存在运行期自动降级。

### 3. 票据与 broker 改造（FR-002、NFR-002）

- `secret_broker.rs` 保留 HTTP 形态、最多 16 连接与常量时间比较；校验从「单一 Bearer」扩展为「票据表查找 + scope 校验 + 过期判断」，票据表按 `(backendId, sessionId, incarnation)` 索引，incarnation 变化或会话结束时删除条目。
- 请求体/URL 大小上限沿用现有实现；超限直接拒绝而不是排队。
- 与 `siduo_mcp` 的关系：共用同一套票据语义（一次性、短期、scope），不另造第二套令牌体系。

### 4. 禁止落点与审计（FR-007、NFR-003）

- 禁止写入 `backends.json`、localStorage、会话记录、WebView、`governance-audit.jsonl` 与保护报告；审计只记 `{name, backendId, sessionId}`。
- `docs/specs/external-backend` 与 `multi-backend` 的「MCP 注册表 + 秘密只存凭据管理器 + UI 只发送 `${secret:<name>}` 引用」条目仍然有效：本规格只改投放与票据，不改变这些授予与引用语义。

### 5. 脱敏单一来源（NFR-003，与 `backend-contract` 的统一脱敏引擎条目联动）

新增 `ui/src/redactionPatterns.json` 作为唯一真源，Rust `redaction.rs` 用 `include_str!` 读取，`ui/src/redaction.ts` 直接 import；`patches/goose/0048-*` 的正则块**不在构建时改写**（会破坏补丁哈希、`check-patch-compat.ps1` 与重量基线的可复现性），只由 `scripts/check-redaction-parity.ps1` 在校验阶段断言三处等于清单。

### 6. 未选方案

- 把凭据继续留在各后端进程环境（现状）：值可被复制，且无法解释「哪个后端拿到了什么」。
- 新增独立密钥守护进程：与宪法 IV/VII 冲突，且票据校验已能在宿主内完成。
- 用 AppContainer / 独立账户隔离凭据读取：node/npx/git 普遍失败，凭据管理器语义被破坏（ADR 0011 备选已否决）。

## 宪法检查

- [x] I. 规格先行：三种模式、票据语义、禁止落点与矩阵标注已写入 PRODUCT。
- [x] II. 验证门禁：票据越权、401 单飞、脱敏继承与落盘面扫描均纳入测试与 presubmit。
- [x] III. 安全边界：只收紧不放宽——秘密从「多份可复制」变为「一份 + 短期票据」，且模式不得静默降级。
- [x] IV. 补丁与依赖：不新增后台服务与依赖；`0048` 的 broker 客户端保留为缝隙，G4 拆 bundle 时同批重算预算。
- [x] V. 许可证与来源：复用本仓既有实现，无外部源码复制。
- [x] VI. 界面与文案：「浅代理」说明与模式名走 `t()`，中英成对。
- [x] VII. 简单优先与可回滚：复用 `secret_broker` / `mcp_oauth_proxy` / `CallerScope`；回滚以发布为单位。

**结论**：无违反。

## 风险

- 票据机制替换「全局 token」时若漏改某个读取点，会出现「旧 token 仍可用」的窗口；需要一次性检索与测试断言。
- 模式 B 的浅代理容易被读成「密钥不进子进程」；文案与矩阵必须同时标注，否则构成误导。
- 400/401 刷新逻辑与并发刷新竞态：必须按 `(hostId, serverId)` 单飞（沿用 `multi-backend` 既有 OAuth 单飞刷新实现），否则可能覆盖新令牌。
- 凭据管理器不可用时必须 fail-closed（工具调用被拒绝），不能回退到空值继续执行。
- 脱敏清单收敛涉及三处消费方；若在校验阶段之外改写 `.patch`，会破坏补丁哈希与重量基线。

## 测试

- `secret_broker` 测试：票据过期、跨会话、跨 incarnation、scope 不符、并发超 16 连接（FR-002、NFR-002、AC-002、AC-010）。
- 注入路径测试：内置 sidecar 只有 URL + 票据（FR-001、AC-001）；外部 stdio 只有声明名（FR-003、AC-003）；OAuth MCP 走回环代理（FR-004、AC-004）。
- 脱敏继承：`register_secret` 后日志行、通知、桥出站帧与报告掩码（FR-006、AC-006）；`check-redaction-parity.ps1` 与清单一致（NFR-003、AC-011）。
- 落盘扫描：`backends.json`、localStorage、会话记录、审计与报告（FR-007、AC-007、SC-002）。
- 模式变更门禁：未更新规格/矩阵的降级变更失败（FR-008、AC-008）。
- i18n：新增文案中英成对（NFR-004、AC-012）。

## 回滚

- 发布级：回滚 ADR 0011 即同时回滚本规格；`secret_broker` 恢复单一 Bearer token，`governance/credential.rs` 保留但不被调用。
- 能力级：单个后端可回退到模式 B（浅代理），但必须同时更新矩阵与发布说明（FR-008）。
- 数据级：票据表是运行时数据，进程退出即清空；凭据管理器条目与 key 命名不变，回滚不丢用户凭据。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增凭据网关模块 `governance/credential.rs` | 三类后端需要不同投放模式，且必须统一登记脱敏与审计 | 继续让各后端直读 `secrets.rs`：无法解释「哪个后端拿到什么」，也无法在会话结束时统一销毁；脱敏登记会散落到各调用点 |
| broker 从「全局 token」改为「票据表 + scope」 | 全局 token 被任一后端拿到即可读所有秘密，无法按会话失效 | 只加白名单名字：仍是长期凭据，跨会话可用；按后端拆多套 broker 实例：端口与生命周期成本更高，且票据语义仍需实现 |
| 新增 `credentialMode` 非秘密配置字段 | 矩阵与设置页必须显示每个后端实际用的模式 | 靠代码隐含判断：用户与评审都无法核对，模式降级会被静默吸收，违反 FR-008 |
