# 外部后端的扩展视图 — Tech

- 关联 `PRODUCT.md`：`docs/specs/host-extensions/PRODUCT.md`

## 现状代码

- `ui/src/components/settings/ExtensionSettings.tsx` 在 `useCapability("extensions") === "off"` 时只渲染 `UnsupportedNotice` 与 MCP 指引。
- `ui/src/backendAdmin.ts` 已有 `listMcpRegistry()` / `listMcpGrants()`；`ui/src/mcp.ts` 已有 `entryGranted(entry, grants, backendId, workspaceId?)`。

## 方案要点

- ExtensionSettings 读取 `workspace` 与 `backendStatus?.activeId`；新增 effect 在 `disabled && desktop && activeBackendId` 时加载注册表与授权，按 `entryGranted(..., activeBackendId, workspace || undefined)` 过滤后渲染名称/传输/状态；加载态 null、空态与错误分别显示对应文案。
- 新增两条 i18n 键；测试 mock `useCapability`（默认 unknown，用例设为 off）并配置平台能力与活动后端。
- 未选方案：在扩展页内嵌授权编辑（与 MCP 设置页重复、越权风险）；按后端预设硬编码服务器列表（不做）。
- 复杂度：无新依赖/命令/补丁；仅一个读取 effect 与只读列表。

## 宪法检查

- [x] I. 规格先行：本规格描述扩展页新增的可见列表。
- [x] II. 验证门禁：UI 单测与全量检查（见测试）。
- [x] III. 安全边界：只读展示注册表已授权条目，不读取凭据值。
- [x] IV. 补丁与依赖：无新增。
- [x] V. 许可证与来源：复用本仓既有 MCP 注册表函数。
- [x] VI. 界面与文案：新增文案走 `t()` 中英文成对。
- [x] VII. 简单优先与可回滚：移除该只读区块即恢复原降级页。

## 风险

- 仅桌面端加载；浏览器/非 Tauri 环境仍只有不支持提示与指引。
- 授权列表与 MCP 设置页各自读取，设置页修改后需重新打开扩展页才刷新（页面挂载时读取）。

## 测试

- `ui/src/components/settings/ExtensionSettings.test.tsx`：新增 `lists shared MCP servers granted to the backend when goose extensions are unsupported`（AC-001/002）；现有 10 项回归通过。
- `src/i18n.test.ts`；`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`。

## 回滚

- 移除 ExtensionSettings 的注册表读取 effect 与只读列表、两条 i18n 键与测试用例；保留原不支持提示。

## 复杂度跟踪

无。
