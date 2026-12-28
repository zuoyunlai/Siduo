# Host 拥有的应用库 — Tech

- 关联 `PRODUCT.md`：`docs/specs/host-apps/PRODUCT.md`

## 现状代码

- `apps/desktop/src-tauri/src/app_store.rs` 只保存 `workflow-runs`/`install-sources`，不保存应用本体。
- goose 应用由 `mcp-apps-cache/*.json` 缓存（`GooseApp { resource, mcpServers, windowProps, prd, deletable }`）与 ACP `_goose/unstable/apps/*` 提供；设置页已有 Host 命令 `prepare_app_html` 与 `write_workspace_file` 做预览和导出落盘。
- `ui/src/components/settings/AppSettings.tsx` 的 `disabled = useCapability("apps") === "off"` 会把非 goose 后端整页禁用；`ui/src/state/storeCatalog.ts` 的 `listApps/importApp/exportApp/deleteApp` 只调用连接方法。
- `apps/desktop/src-tauri/src/native_skills.rs` 已有 junction/重解析点、原子写、上限与名称校验模式可复用（但不共用其斜杠目录映射）。

## 方案要点

### 2026-12-28 批次 6（FR-007 锁与版本校验）

- `apps/desktop/src-tauri/src/native_apps.rs`：导入/删除/扫描在进程内锁内读改写（锁内扫描分配 `_N`），未知/未来 `version` 拒绝加载与改写，统一大小上限与原子写。

### 2026-12-28 批次 5（FR-006 单一 Host 库与一次性迁移）

- `ui/src/state/storeCatalog.ts` 与 `ui/src/nativeApps.ts`：Host 可用时 list/import/export/delete 只走 Host；一次性迁移把 goose 应用导入 Host（名称冲突保留 Host，失败不标记）；未命中不再回退 RPC。测试更新为单一来源、迁移与不回退用例。

- 新增 `apps/desktop/src-tauri/src/native_apps.rs`：库根 `home/.siduo/library/apps`，存 `<slug>.json`（`name`、`description`、`html`、`windowProps`、`mcpServers`、`version`）。
  - `parse_app_html` 提取 JSON-LD 元数据、校验 `name`、移除元数据 `<script>` 得到干净 HTML；其他内容原样保留。
  - `native_app_import` 校验大小/名称，冲突时名称加 `_1` 后缀并重算 `uri = ui://apps/<name>`；`native_app_export` 复现 goose `to_html` 的元数据注入规则（`</head>` / `<head>` / 包裹）；`native_app_delete` 按名称定位文件后删除。
  - 路径安全：仅扫描库根一层、拒绝重解析点/符号链接，名称校验排除 `/`、`\`、`..`、控制字符与绝对路径，导出/删除按列表中的名称精确匹配，不做任意路径拼接；`atomic_write` 写入。
- 新增 `ui/src/nativeApps.ts`：`hostAppsAvailable()`（`isTauri()` 安全调用）、`listNativeApps`、`importNativeApp`、`exportNativeApp`（未命中返回 `null`）、`deleteNativeApp`（未命中返回 `false`）；`GooseApp` 增加可选 `hostManaged?: boolean`。
- 修改 `ui/src/state/storeCatalog.ts`：
  - `listApps`：Host 可用时 `listNativeApps()` + `gooseOptional("apps", [], conn.listApps)` 合并，按小写名称去重（Host 优先）；Host 不可用保持原 `gooseAction`。
  - `importApp`：Host 可用时走 `importNativeApp`，否则保持 RPC。
  - `exportApp` / `deleteApp`：Host 可用时先调用 Host 命令，返回 `null`/`false` 再回退 RPC。
- 修改 `ui/src/components/settings/AppSettings.tsx`：`disabled = appsPageDisabled(useCapability("apps"), hostAppsAvailable())`；列表项显示 Host 应用的可删除标记（Host 条目 `deletable: true`）。
- 未选方案：把 Host 应用写进 goose 的 `mcp-apps-cache`（越界改后端缓存、语义耦合）；让前端按后端名判断（继续耦合）；在非 Tauri 环境也声称 Host 应用库可用（无法调用 Rust 命令）。
- 复杂度：新增一个 Rust 模块与一个前端工具文件，不新增依赖/补丁/后台服务；存储为独立用户级 JSON 文件，不影响现有 `app_store.rs`。

## 宪法检查

- [x] I. 规格先行：用户可见行为先写入 `PRODUCT.md`。
- [x] II. 验证门禁：Rust/UI 单测与全量检查（见测试）；补丁兼容与 e2e 因司舵运行中未执行。
- [x] III. 安全边界：名称/大小/路径校验，拒绝重解析点与穿越，库根只读一层。
- [x] IV. 补丁与依赖：无新增 goose 补丁或依赖。
- [x] V. 许可证与来源：格式来自本仓对 goose `GooseApp` JSON-LD 结构的观察，未复制其源码或内置 Clock HTML。
- [x] VI. 界面与文案：复用既有中文文案与 i18n 键，没有新增界面硬编码中文。
- [x] VII. 简单优先与可回滚：Host 应用库是独立目录；回滚为移除路由分支与模块，不影响 goose 缓存。

## 风险

- 导入对 HTML 的要求与 goose 一致（必须有 JSON-LD 元数据 `name`），缺少元数据的普通 HTML 会被明确拒绝。
- 同名 Host 应用覆盖 RPC 条目时，RPC 应用在列表中被隐藏，但仍可在 goose 对话/其他入口使用。
- 本机未用运行中的司舵做真实界面点击验证；以单测与构建为准。

## 测试

- Rust `native_apps::tests`：导入/列表/导出再导入往返、同名 `_1` 后缀、缺元数据/名称非法/超限/穿越拒绝、删除存在/不存在。
- UI `nativeApps.test.ts`：Tauri 判定、调用参数、`null`/`false` 回退语义。
- UI 状态层 `nativeAppsStore.test.ts`：Host 与 goose RPC 合并、Host 优先、Host 未命中回退 RPC、非 Tauri 原路径。
- UI `AppSettings.test.tsx`：`apps` 为 off 且 Host 可用时页面可用（AC-005）。

## 回滚

- 移除 `native_apps` 模块、`main.rs` 注册与 `build.rs` 权限项；删除 `ui/src/nativeApps.ts` 与 store/AppSettings 的 Host 分支，恢复 `disabled = useCapability("apps") === "off"`。`~/.siduo/library/apps` 文件保留，不影响 goose。

## 复杂度跟踪

无。
