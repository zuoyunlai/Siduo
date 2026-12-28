# 外部后端的扩展视图（host-extensions）

- ID：`host-extensions`
- 状态：已实现
- 关联计划：无

## 意图

goose 扩展是 MCP 服务器连接，外部后端没有 `_goose` 扩展 RPC，扩展页此前只显示不支持提示与一句 MCP 指引。司舵已有共享 MCP 注册表（按后端授权），因此非 goose 后端的扩展等价物就是注册表中已授权给当前后端的服务器；扩展页应直接展示这份只读列表。

## 目标

- `extensions` 能力为 `off` 的桌面后端：扩展页在不支持提示下展示「当前后端的扩展（共享 MCP 注册表）」——列出对当前活动后端已授权（`state=on`、按工作区规则）的注册表服务器（名称、传输、状态）；无授权时显示引导文案；加载失败显示错误。
- goose 后端（`extensions` 能力为 `on`/`unknown`）的行为不变。

## 非目标

- 不在此页编辑注册表或授权（管理仍在「MCP」设置页）。
- 不改变扩展的握手/调用探测判定，不按后端名称硬编码。

## 功能需求

- **FR-001**：扩展页在 `disabled`（能力为 `off`）且桌面端读取 `backendStatus.activeId`，通过 `listMcpRegistry()` / `listMcpGrants()` 加载并按 `entryGranted(entry, grants, activeBackendId, workspace)` 过滤服务器；不依赖 goose RPC。
- **FR-002**：展示区渲染服务器名称、传输、状态；加载中显示文案，空列表显示「还没有授权给当前后端的 MCP 服务器；请在「MCP」设置页添加并授权。」，出错显示错误文本；保留原不支持提示与 MCP 指引。
- **NFR-001**：新增文案走 `t()` 中英文成对；不新增依赖、补丁或后端命令。

## 验收标准

- **AC-001**（FR-001）：UI 测试中 `extensions` 为 `off`、活动后端为 codex、注册表含 github 且授权给 codex 时，调用 `mcp_registry_list`/`mcp_grants_list` 并显示 github。
- **AC-002**（FR-002）：同一测试断言仍显示「当前后端不支持该功能」与 MCP 指引；i18n 测试通过。
- **AC-003**（NFR-001）：代码审查确认无新增依赖/命令；全量 UI 测试、构建与 `check:specs` 通过。

## 成功标准

- **SC-001**：UI 单测覆盖 AC-001/AC-002；全量 UI 测试、UI 构建、`check:specs` 通过。
- **SC-002**：[非构建型] 桌面版非 goose 后端下扩展页可见已授权的共享 MCP 服务器列表，并保留 MCP 设置页引导。

## 不变量

- goose 后端的扩展列表、启停、新增、移除行为不变；没有授权时不伪造可用。
