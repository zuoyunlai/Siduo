# ACP 标准斜杠命令（acp-slash-commands）

- ID：`acp-slash-commands`
- 状态：已实现
- 关联计划：无
- 关联任务：无

## 意图

外部后端的斜杠命令此前只来自 goose 私有的 `_goose/unstable/slash-commands/list`，外部后端即使用 ACP 标准 `available_commands_update` 通告了命令，`/` 补全里也看不到。让标准协议命令进入前端命令源。

## 目标

- 监听 ACP `session/update` 的 `available_commands_update`，按会话记录命令（`name`、`description`、`input.hint`）。
- `listSlashCommands` 合并两个来源：goose RPC 有结果时优先用它（保留既有行为），否则用协议通告的命令；两者都没有返回空。
- 收到 `available_commands_update` 时通知 UI 重新拉取，命令在会话中途到达也能进入 `/` 菜单。

## 非目标

- 不解析或执行命令本身；发送仍按普通提示词走既有管道，由后端决定是否识别。
- 不迁移 agents、hooks、插件管理。
- 不改变本地保留命令（help/mode/model/new/side）的优先级与 `mergeSlashCommands` 规则。

## 功能需求

- **FR-001**：连接层在 `session/update` 通知中识别 `available_commands_update`，把 `availableCommands` 映射为 `SlashCommand[]`（`inputHint = input?.hint ?? null`）并按 `sessionId` 保存；提供 `sessionAvailableCommands(sessionId?)` 读取。
- **FR-002**：`listSlashCommands` 按「goose RPC 非空则用 RPC，否则协议命令」选择来源；继续应用技能可调用性过滤。
- **FR-003**：通知处理器在收到 `available_commands_update` 时递增 store 的 `slashCommandsEpoch`，App 的斜杠命令加载 effect 依赖该值，从而自动刷新菜单。

## 验收标准

- **AC-001**（FR-001）：连接层测试喂入 `available_commands_update` 后，`sessionAvailableCommands("s1")` 返回映射后的命令（有/无 hint 两种），未知会话返回空。
- **AC-002**（FR-002）：状态层测试覆盖：只有协议命令时返回它；RPC 与协议都有时返回 RPC；RPC 为空时回退协议；两者都无返回空。
- **AC-003**（FR-003）：代码审查确认 `slashCommandsEpoch` 在通知中递增且 App 的 effect 依赖包含它；类型检查与全量测试通过。

## 成功标准

- **SC-001**：UI 全量测试、构建与 Rust 全量通过；完整 presubmit 通过；相关测试覆盖 AC-001/AC-002。
- **SC-002**：[非构建型] 外部后端（如声明 ACP 命令的 Codex/Gemini CLI）在会话中通告命令后，`/` 补全显示其命令；goose 后端命令行为不变。

## 不变量

- 不按后端名称硬编码命令来源；本地保留命令不被远端同名命令覆盖。
- 不改变命令发送协议与权限流程。
