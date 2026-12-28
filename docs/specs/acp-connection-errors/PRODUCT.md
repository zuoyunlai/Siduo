# ACP 连接失败即时明确报错

- ID：`acp-connection-errors`
- 状态：已实现
- 关联任务：`docs/specs/acp-connection-errors/TASKS.md`
- 来源：本地借鉴报告 `参考/agent-client-protocol-acp-components-borrowing-report.md` B5「缺平台能力时 connect 即抛明确错误」

## 意图

对应借鉴报告 B5：连接 ACP 桥失败、缺少桌面端进程启动能力、后端运行时未就绪时，给用户明确、可操作、跟随界面语言的错误，而不是底层英文 `websocket error/timeout` 原文或含糊的「未就绪」。

## 目标

- 桥接 WebSocket 重试耗尽后，错误消息是本地化明确文案「无法连接后端 ACP 桥：{reason}」，其中 `reason` 为最后一次底层原因（保留 websocket/closed/timeout 信息），英文界面显示对应英文。
- 非桌面（非 Tauri）环境尝试启动外部后端时，在发起任何 Tauri 调用前立即失败，错误信息说明缺少桌面端进程启动能力。
- `backend_runtime_ensure` 返回空/缺少 `acpUrl` 时，错误信息说明无法启动后端或缺少 ACP 桥地址，并提示检查后端命令与安装状态。
- 控制面请求有统一的响应超时：服务端不返回时以本地化超时错误结束，不再永久悬挂；握手与连接建立共用单一重试预算，两层不叠加放大。
- 边界：不改 Rust 侧、不改 JSON-RPC 协议错误透传。

## 非目标

- 不新增错误上报服务或日志系统。
- 不改变网络类错误在 `errorMessage` 中的既有归类（如 `ECONNREFUSED` → 网络异常提示）。
- 不重构 `ensureConnectionFor` / 多后端运行时逻辑。

## 功能需求

- **FR-001**：`openSocket` 在 20 次拨号重试全部失败后，必须以 `translate("无法连接后端 ACP 桥：{reason}", { reason })` 抛错；`reason` 取最后一次 `lastError.message`（非 Error 时用 `"websocket error"`）。
- **FR-002**：`ensureConnectionFor` 在 `!isTauri()` 时必须立即抛出本地化错误「当前环境缺少桌面端进程启动能力，无法启动该后端」（不发起 `backend_runtime_ensure` 调用）。
- **FR-003**：`ensureConnectionFor` 在 `backend_runtime_ensure` 返回空对象或缺少 `acpUrl` 时，必须抛出本地化错误「后端运行时未就绪：无法启动该后端或缺少 ACP 桥地址，请检查后端命令与安装状态」。
- **FR-004**（2026-12-28 修订）：控制面请求必须有统一的无响应超时：`connectAcp` 创建的连接对除 `prompt`（由提示词活动看门狗约束）之外的 `agent.request`（`initialize`、`session/list`、`session/new`、`session/load`、`session/resume`、`session/fork`、`setMode`、`setConfigOption` 及其它控制请求）施加默认响应超时（测试与调用方可通过连接工厂选项覆盖），超时以带方法名语义的可读错误 reject；`prompt` 仍由既有活动看门狗约束。两层重试必须合并为单一预算：`store` 的活动连接握手重试单次只发起一轮底层连接建立（`connectAcp` 使用单次拨号预算），外层按既有退避序列重试并有整体上限，不再出现「每轮 20 次连接 × 7 轮握手」的叠加；外部后端池连接 `ensureConnectionFor` 的启动与初始化同样受该预算约束。取消/切换代际后不再发起新的重试。
- **NFR-001**：以上文案通过 `translate()` 走 i18n，`ui/src/i18n.ts` 的 EN 表必须有对应条目；不得出现中文硬编码绕过 `t()`/`translate()` 的新用户可见文本。

## 验收标准

- **AC-001**（FR-001）：FakeWebSocket 在 open 前关闭，重试耗尽后 `connectAcp` reject；中文错误含「无法连接后端 ACP 桥」与底层原因（匹配 `closed|websocket`），英文模式下错误含 `Cannot connect to the backend ACP bridge` 与原因。
- **AC-002**（FR-002）：[非构建型] 代码检查 `ensureConnectionFor` 在 `!isTauri()` 分支先于 `invoke("backend_runtime_ensure")` 抛出该文案；i18n EN 表含对应条目。
- **AC-003**（FR-003）：[非构建型] 代码检查空 `boot`/无 `acpUrl` 分支抛出该文案；i18n EN 表含对应条目。
- **AC-004**（NFR-001）：`npm --prefix ui test -- --run`（含 i18n 扫描）通过；新增 key 在 EN 表存在。
- **AC-005**（FR-004）：假后端对 `session/list`/`session/set_config_option` 永不响应时，控制请求在配置的超时后以超时错误 reject，不永久悬挂（测试用短超时验证）；`prompt` 不受该控制超时影响；`store` 的握手路径使用单次拨号预算，重试次数不再等于「拨号次数 × 外层轮数」；代际切换后不再发起新的重试。

## 成功标准

- **SC-001**：[非构建型] 错误文案同时包含「发生了什么」（无法连接桥 / 缺少桌面能力 / 运行时未就绪）与「下一步」（`reason` 或检查后端命令与安装状态），中英文成对。
- **SC-002**：新增 1 条 `connectAcp` 重试耗尽单测，中文与英文 2 条文案断言均通过。

## 不变量

- `connectAcp` 默认的直接调用拨号语义保持兼容（默认最多 20 次、`retryDelayMs`/`connectTimeoutMs` 语义不变）；由 `store` 活动连接握手发起的连接显式使用单次拨号并由外层统一重试预算，不再两层叠加。
- 错误 reason 只来自底层 WebSocket 逻辑错误消息，不含 token/URL 查询参数；不新增敏感信息暴露。
- 既有 `connection.test.ts` 里对 `closed|websocket`、`timeout|websocket` 的断言继续成立。

## 假设

- `connectAcp` 抛出的错误会经 `store.init` 的 `errorMessage()` 透传到 `ConnectionBanner`；中文文案不被 `errors.ts` 的网络类正则改写。
- `isTauri()` 在测试环境默认 false，非 Tauri 分支可通过代码检查确认。
