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
- 边界：不改重试次数与退避、不改 Rust 侧、不改 JSON-RPC 协议错误透传。

## 非目标

- 不新增错误上报服务或日志系统。
- 不改变网络类错误在 `errorMessage` 中的既有归类（如 `ECONNREFUSED` → 网络异常提示）。
- 不重构 `ensureConnectionFor` / 多后端运行时逻辑。

## 功能需求

- **FR-001**：`openSocket` 在 20 次拨号重试全部失败后，必须以 `translate("无法连接后端 ACP 桥：{reason}", { reason })` 抛错；`reason` 取最后一次 `lastError.message`（非 Error 时用 `"websocket error"`）。
- **FR-002**：`ensureConnectionFor` 在 `!isTauri()` 时必须立即抛出本地化错误「当前环境缺少桌面端进程启动能力，无法启动该后端」（不发起 `backend_runtime_ensure` 调用）。
- **FR-003**：`ensureConnectionFor` 在 `backend_runtime_ensure` 返回空对象或缺少 `acpUrl` 时，必须抛出本地化错误「后端运行时未就绪：无法启动该后端或缺少 ACP 桥地址，请检查后端命令与安装状态」。
- **NFR-001**：以上文案通过 `translate()` 走 i18n，`ui/src/i18n.ts` 的 EN 表必须有对应条目；不得出现中文硬编码绕过 `t()`/`translate()` 的新用户可见文本。

## 验收标准

- **AC-001**（FR-001）：FakeWebSocket 在 open 前关闭，重试耗尽后 `connectAcp` reject；中文错误含「无法连接后端 ACP 桥」与底层原因（匹配 `closed|websocket`），英文模式下错误含 `Cannot connect to the backend ACP bridge` 与原因。
- **AC-002**（FR-002）：[非构建型] 代码检查 `ensureConnectionFor` 在 `!isTauri()` 分支先于 `invoke("backend_runtime_ensure")` 抛出该文案；i18n EN 表含对应条目。
- **AC-003**（FR-003）：[非构建型] 代码检查空 `boot`/无 `acpUrl` 分支抛出该文案；i18n EN 表含对应条目。
- **AC-004**（NFR-001）：`npm --prefix ui test -- --run`（含 i18n 扫描）通过；新增 key 在 EN 表存在。

## 成功标准

- **SC-001**：[非构建型] 错误文案同时包含「发生了什么」（无法连接桥 / 缺少桌面能力 / 运行时未就绪）与「下一步」（`reason` 或检查后端命令与安装状态），中英文成对。
- **SC-002**：新增 1 条 `connectAcp` 重试耗尽单测，中文与英文 2 条文案断言均通过。

## 不变量

- 不改变 `openSocket` 的重试次数（20）与 `retryDelayMs`/`connectTimeoutMs` 语义。
- 错误 reason 只来自底层 WebSocket 逻辑错误消息，不含 token/URL 查询参数；不新增敏感信息暴露。
- 既有 `connection.test.ts` 里对 `closed|websocket`、`timeout|websocket` 的断言继续成立。

## 假设

- `connectAcp` 抛出的错误会经 `store.init` 的 `errorMessage()` 透传到 `ConnectionBanner`；中文文案不被 `errors.ts` 的网络类正则改写。
- `isTauri()` 在测试环境默认 false，非 Tauri 分支可通过代码检查确认。
