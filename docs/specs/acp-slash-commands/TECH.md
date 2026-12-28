# ACP 标准斜杠命令 — Tech

- 关联 `PRODUCT.md`：`docs/specs/acp-slash-commands/PRODUCT.md`

## 现状代码

- `ui/src/acp/connection.ts` 用 SDK `client(...).onNotification(methods.client.session.update, ...)` 把通知交给 `updateHandler`；此前不识别 `available_commands_update`。
- `ui/src/state/storeCatalog.ts` 的 `listSlashCommands` 只调用 `conn.listSlashCommands`（goose RPC），缺失时返回空。
- `ui/src/App.tsx` 的斜杠命令加载 effect 依赖 `[status, currentId, workspace, listSlashCommands]`，会话中途到达的命令不会刷新。

## 方案要点

- connection.ts：模块级 `Map<sessionId, SlashCommand[]>`；在 session.update 通知里先识别 `available_commands_update` 并按会话写入，再转交 `updateHandler`；接口新增可选 `sessionAvailableCommands(sessionId?)`。
- storeCatalog.ts：`listSlashCommands` 先取协议命令，再尝试 goose RPC，RPC 非空覆盖协议结果；其余技能过滤逻辑不变。
- connectionNotifications.ts：校验通知后若 `sessionUpdate === "available_commands_update"`，`set` 递增 `slashCommandsEpoch`；store 接口与初始状态新增该字段；App 的加载 effect 依赖它。
- 未选方案：把命令放进每个会话 transcript 快照（生命周期复杂且与 UI 本地 state 冲突）；新增轮询（浪费且不及时）。
- 复杂度：无新依赖/补丁；一个 Map、一个 store 计数器和一个通知分支。

## 宪法检查

- [x] I. 规格先行：本规格描述用户可见的 `/` 补全来源变化。
- [x] II. 验证门禁：连接层与状态层单测 + 全量门禁（见测试）。
- [x] III. 安全边界：仅 UI 菜单数据来源，不改变发送与权限流程。
- [x] IV. 补丁与依赖：无新增 goose 补丁或 npm 依赖。
- [x] V. 许可证与来源：ACP 类型来自已引入的 `@agentclientprotocol/sdk`。
- [x] VI. 界面与文案：不新增界面文案。
- [x] VII. 简单优先与可回滚：移除通知分支、Map 与 `slashCommandsEpoch` 即回到纯 goose RPC 来源。

## 风险

- 不同后端发送 `available_commands_update` 的时机不同（session/new 后或 prompt 后）；依赖通知刷新，若后端从不发送则无命令，与之前一致。
- 同一连接多会话时命令按 `sessionId` 隔离，读取按当前会话。

## 测试

- `ui/src/acp/connection.test.ts`：`available_commands_update` 映射与按会话隔离（AC-001）。
- `ui/src/state/acpSlashCommands.test.ts`：来源选择与回退（AC-002）。
- 类型检查与全量测试（AC-003）。

## 回滚

- 撤销 connection.ts 的通知拦截与 `sessionAvailableCommands`、storeCatalog 的协议分支、`slashCommandsEpoch` 字段及 App 依赖；goose RPC 路径保持原样。

## 复杂度跟踪

无。
