# ACP 连接失败即时明确报错 — Tech

- 关联 `PRODUCT.md`：`docs/specs/acp-connection-errors/PRODUCT.md`

## 现状代码

- `ui/src/acp/connection.ts:299-342` 的 `openSocket` 最多拨号 20 次，失败后原样抛出 `lastError`（`websocket error` / `websocket handshake timeout` / `websocket closed before open` 等英文原文）。
- `ui/src/state/store.ts:2061` 在 `!isTauri()` 时抛出 `当前环境不支持多后端并行连接`（无 EN 词条、未说明缺少什么能力）；`store.ts:2070` 在 `boot` 为空/无 `acpUrl` 时抛出 `后端运行时未就绪`（无 EN 词条、无可操作提示）。
- `ui/src/errors.ts` 的 `errorMessage()` 透传未匹配网络类正则的消息；`ConnectionBanner` 原样显示 `state.error`。

## 方案要点

### 2026-12-28 批次 4（FR-004）

- `ui/src/acp/connection.ts`：新增统一的控制面请求包装（`withRequestTimeout`）：除 `prompt` 外的 `agent.request` 走带超时的 `request`；`ConnectOptions` 增加可覆盖的超时与拨号次数选项（默认控制超时 30s、拨号 20 次保持兼容）；超时错误带方法语义。
- `ui/src/state/store.ts`：活动连接与外部池连接的连接工厂显式使用单次拨号预算（外层 `connectWithRetry` 保留既有退避序列与整体上限），初始化和控制调用受统一超时约束；代际切换后不再发起新重试。
- 测试：`connection.test.ts` 新增服务端永不响应时控制请求超时 reject、`prompt` 不受该超时影响；`store.test.ts` 断言握手路径只使用单次拨号预算。

- `connection.ts`：引入 `translate`，`openSocket` 重试耗尽抛出 `translate("无法连接后端 ACP 桥：{reason}", { reason: lastError instanceof Error ? lastError.message : "websocket error" })`；保留原有重试次数与延迟。既有测试的 `/closed|websocket/i`、`/timeout|websocket/i` 仍匹配（reason 拼接在文案中）。
- `store.ts`：`ensureConnectionFor` 的两个立即失败分支改用 `translate(...)` 包裹新文案（不改变分支条件与调用顺序）。
- `ui/src/i18n.ts`：EN 表新增三条键（桥接失败、缺少桌面启动能力、运行时未就绪）。
- 未选方案：不在 `errors.ts` 统一拦截英文 websocket 错误（多一处映射且丢失上下文）；不改 Rust 错误返回。

## 宪法检查

- [x] I. 规格先行：PRODUCT 已写三条错误文案行为与边界。
- [x] II. 验证门禁：`connection.test.ts` 新用例 + i18n 扫描 + `ui build` + presubmit。
- [x] III. 安全边界：reason 仅来自底层 WebSocket 逻辑错误，不含 token/URL；不改变桥与密钥路径。
- [x] IV. 补丁与依赖：不新增依赖、不改 goose 补丁。
- [x] V. 许可证与来源：仅借鉴 acp-components 的快速失败思路（MIT），未复制源码。
- [x] VI. 界面与文案：文案走 `translate()`，中英成对。
- [x] VII. 简单优先与可回滚：只改 3 处文案与错误包装，无新开关。

## 风险

- 依赖旧英文原文匹配的上层逻辑（若有）会看到中文包裹；现已核对 `errors.ts` 网络正则不影响（`websocket error` 不被匹配改写）。
- 英文模式下原因仍可能包含底层英文片段，这是预期（保留技术细节）。

## 测试

- `ui/src/acp/connection.test.ts`：新增「reports an explicit localized bridge error after retries are exhausted」，断言中文/英文包裹文案及底层原因（AC-001）。
- `ui/src/i18n.test.ts`：既有 EN 完整性扫描覆盖新 `translate("...")` 字面量（AC-004）。
- 门禁：`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`、`scripts/presubmit.ps1`。

## 回滚

- 全部为前端文案/错误包装改动，回滚 = 还原 `connection.ts`、`store.ts`、`i18n.ts` 与测试文件。

## 复杂度跟踪

无（未新增模块/依赖/持久化）。
