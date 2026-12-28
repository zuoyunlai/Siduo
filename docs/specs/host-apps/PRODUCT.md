# Host 拥有的应用库（host-apps）

- ID：`host-apps`
- 状态：已实现
- 关联计划：无
- 关联任务：无

## 意图

goose 的「应用」是带 JSON-LD 元数据的 HTML 资产；设置页的预览与导出本就由司舵 Host 承担，但列表、导入、导出与删除仍绑定 goose 私有 RPC，导致非 goose 后端整页不可用。让 Host 拥有一份跨后端可用的应用库，同时保留 goose 原生应用（内置 Clock、对话创建与 MCP 应用）的读取与管理入口。

## 目标

- Host 在用户级 `~/.siduo/library/apps/` 保存应用（元数据 + 干净 HTML），提供 `native_app_list` / `native_app_import` / `native_app_export` / `native_app_delete` 四个命令。
- 桌面版（Tauri）下「设置 → 应用」在所有后端可用：goose 后端展示 goose RPC 应用与 Host 应用库合并结果；没有 goose `apps` 能力的后端展示 Host 应用库。
- Host 应用可导入、预览、导出、删除；goose RPC 应用继续走原 RPC 的导出/删除。合并时同名（大小写不敏感）Host 条目覆盖 RPC 条目。
- 导入沿用 goose 应用 HTML 格式：HTML 内必须含 `<script type="application/ld+json">` 且其中 `name` 为非空字符串；描述、窗口尺寸与 `mcpServers` 可选。

## 非目标

- 不为外部后端实现 MCP 动态应用（`ui://` 资源）发现；MCP 应用仍只来自支持 goose apps RPC 的后端。
- 不迁移、不改写 goose 自己的 `mcp-apps-cache` 或内置 Clock 应用；Host 应用库是独立目录。
- 不新增 goose 补丁、依赖、后台服务或工作区级应用库；应用库只有用户级。
- 不实现应用的对话内运行或外部后端执行；本页只做管理、预览与导出。

## 功能需求

- **FR-001**：Host 提供 `native_app_list`、`native_app_import`、`native_app_export`、`native_app_delete` 命令；应用库位于用户主目录 `.siduo/library/apps/`，每个应用一个 JSON 文件，列表返回与 goose `GooseApp` 兼容的字段（`uri`、`name`、`description`、`mimeType`、`text`、`mcpServers`、`deletable: true`）。
- **FR-002**：导入时必须解析 HTML 中的 JSON-LD 元数据并校验 `name`（非空、无控制字符、长度上限、无路径分隔符）；HTML 与名称上限各 4 MiB / 128 字符；名称冲突（大小写不敏感）自动追加 `_1`、`_2`…；写入使用原子替换。
- **FR-003**：导出时返回带 JSON-LD 元数据的完整 HTML（`@context: urn:goose.ai:schema`、`@type: GooseApp`、`name`、可选 `description`/`width`/`height`/`resizable`/`mcpServers`）；导出的 HTML 可被 Host 再次导入，字段保持一致；`native_app_export` 对不存在的应用返回空值而不是报错。
- **FR-004**：删除只接受应用库内已存在的应用名；拒绝路径穿越、绝对路径、控制字符或超长名称；不存在时返回 `false`；不得删除应用库目录或库外文件。
- **FR-005**：桌面 Tauri 下应用页在 `apps` 能力为 `off` 时仍可用（Host 应用库）；`listApps` 合并 Host 与 goose RPC 应用（同名 Host 优先、不重复）；`importApp` 走 Host；`exportApp`/`deleteApp` 先查 Host，未命中时回退 goose RPC；非 Tauri 环境保持原 goose RPC 行为。

- **FR-006**（2026-12-28 修订，取代 FR-005 中的合并/回退口径）：桌面 Tauri 下 Host 应用库是唯一规范库：Host 可用时 `listApps` 只返回 Host 条目（`hostManaged: true`），`importApp`/`exportApp`/`deleteApp` 只读写 Host，不合并 goose RPC，也不在导出/删除未命中时回退 goose RPC；首次启用 Host 库前做一次性迁移：读取 goose 应用并导入 Host（同名大小写不敏感时保留 Host 条目；迁移失败不标记已迁移并可重试），完成后持久化标记；非 Tauri 或 Host 不可用时保持原 goose RPC 行为。

- **FR-007**（2026-12-28 修订）：原生应用的导入/删除/扫描在共享进程内锁内完成读-改-写（导入在锁内重新扫描分配 `_N` 后缀，并发导入同名不互相覆盖）；`StoredApp` 的 `version`/结构版本未知或高于当前版本时拒绝加载与改写（不丢未知字段）；读取与写入统一大小上限、原子写；可被外部并发修改的文件用 reread-retry 或 OS 级锁，冲突上限后返回可读错误且不覆盖。

## 验收标准

- **AC-001**（FR-001）：Rust 测试中导入应用后 `native_app_list` 返回名称、描述、Uri、HTML 与 `deletable: true`；命令在 `main.rs` 注册并写入 `build.rs` 权限清单。
- **AC-002**（FR-002）：Rust 测试覆盖：缺少 JSON-LD / 名称为空 / 名称含 `../` 被拒绝；同名导入得到 `_1` 后缀；超过上限被拒绝；读取上限不越界。
- **AC-003**（FR-003）：Rust 测试中对导入应用执行导出，得到含 `application/ld+json` 的 HTML，再次导入后名称、描述与 HTML 主体不变；导出不存在应用返回 `None`。
- **AC-004**（FR-004）：Rust 测试中删除 Host 应用返回 `true` 且列表移除；删除不存在应用返回 `false`；带路径分隔符或绝对路径的名称被拒绝。
- **AC-005**（FR-005）：UI 单测中 `isTauri` 为真时 `listApps` 合并 goose RPC 与 Host 条目（同名 Host 胜出），`exportApp` 在 Host 未命中时回退 RPC；`isTauri` 为假时保持原 RPC 路径；`AppSettings` 在 `apps` 为 off 且 Host 可用时显示应用页而非不支持提示。

- **AC-006**（FR-006）：Host 可用且已迁移时 `listApps` 只含 Host 条目（goose 返回同名/额外条目时不出现也不复活）；`deleteApp` 只删 Host 条目且不触发 goose 删除；`exportApp` 未命中 Host 时返回错误而非回退 goose RPC；首次迁移把 goose 独有应用导入 Host；迁移失败可重试；`isTauri` 为假时保持原 RPC 路径；`AppSettings` 在 `apps` 为 off 且 Host 可用时显示应用页。

- **AC-007**（FR-007）：并发导入两个同名应用得到不同名称且都完整；未知/未来版本的存储文件被读取时拒绝且内容不变、不被改写；删除/扫描与导入互斥（并发不丢条目）；超限被拒；原子写失败不留半写文件。

## 成功标准

- **SC-001**：Rust 与 UI 单测覆盖 AC-001 至 AC-005；全量 UI 测试、UI 构建、Rust 测试、clippy、fmt 与 `check:specs` 通过。
- **SC-002**：[非构建型] 切换到非 goose 后端后，桌面版设置 → 应用页可用，可导入并在本机预览 Host 应用；goose 后端的 Clock 等原 RPC 应用仍可见。

## 不变量

- 不降低路径与文件安全边界：应用库根目录、应用名与文件写入都做校验，拒绝穿越与符号链接/重解析点。
- goose 后端的原 RPC 应用（Clock、对话创建、MCP 应用）行为不回归；Host 不写入 goose 缓存。
- 没有 Host 能力或未安装 Tauri 时不得假装应用库可用。
