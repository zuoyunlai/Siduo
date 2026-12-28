# Host 拥有的配方库（host-recipes）

- ID：`host-recipes`
- 状态：已实现
- 关联计划：无
- 关联任务：无

## 意图

goose 配方是带版本、标题、描述与参数定义的 YAML 资产；列表、保存、删除、deeplink 与 YAML 互转全部绑定 goose 私有 RPC，非 goose 后端整页不可用。让 Host 拥有一份用户级配方库管理配方资产，goose 仍是配方的唯一执行者。

## 目标

- Host 在用户级 `~/.siduo/library/recipes/` 以 YAML 文件保存配方，提供 `host_recipe_list` / `host_recipe_save` / `host_recipe_delete` / `host_recipe_to_yaml` / `host_recipe_parse` 五个命令。
- 桌面版（Tauri）下「设置 → 配方」在 `recipes` 能力为 `off` 时仍可管理 Host 配方：列表合并 goose RPC 配方与 Host 配方（同 id Host 优先），新建/编辑保存到 Host；删除先试 Host、未命中回退 goose；YAML 查看与「粘贴 YAML 导入」由 Host 完成，不再依赖 RPC。
- deeplink 导入/导出与「启动」仍是 goose 能力：`decodeRecipe`/`encodeRecipe` 继续走 RPC，「启动」按钮只在 `recipes` 能力可用时出现；Host-only 配方不可启动并在界面如实说明。

## 非目标

- 不实现外部后端的配方执行或 `session/new` 配方注入；Host 配方只做资产管理。
- 不迁移 goose 自己的配方存储；goose 后端读写仍优先走 goose RPC，保持配方可被 goose 解析与启动。
- 不实现定时计划（`schedule_cron`）与斜杠命令（`slash_command`）的 Host 等价物；Host 配方没有这两个字段。
- 不修改 goose 补丁；不新增 npm 依赖。

## 功能需求

- **FR-001**：Host 配方库位于用户主目录 `.siduo/library/recipes/`，每个配方一个 YAML 文件；`host_recipe_list` 返回 `{ id, recipe, filePath, lastModified }`（`scheduleCron`/`slashCommand` 缺省为 null）；命令在 `main.rs` 注册并写入 `build.rs` 权限清单。
- **FR-002**：保存时校验配方为 JSON 对象且 `version`、`title`、`description` 均为非空字符串，反序列化大小上限 1 MiB；显式 `id` 更新已存在的配方（slug 定位），否则生成新 id；YAML 序列化后原子写入。
- **FR-003**：`host_recipe_to_yaml` 把配方对象序列化为 YAML；`host_recipe_parse` 把 YAML 文本解析回 JSON 对象并做与 FR-002 相同的最小校验；解析失败返回可读错误。
- **FR-004**：删除只接受库内已存在的 id（文件名 slug）；拒绝 `.`、`..`、路径分隔符、控制字符；不存在返回 `false`；不得删除库目录或库外文件。
- **FR-005**：桌面 Tauri 下配方页在 `recipes` 能力为 `off` 且 Host 可用时可用：`listRecipes` 合并（goose RPC 失败按空处理）、`saveRecipe`/`parseRecipe`/`recipeToYaml` 走 Host（goose 后端保存优先 RPC 以保持可启动）、`deleteRecipe` Host 未命中回退 RPC；`decodeRecipe`/`encodeRecipe` 与「启动」保持原 goose 门禁；非 Tauri 环境行为不变。

- **FR-006**（2026-12-28 修订，取代 FR-005 中的合并/回退口径）：桌面 Tauri 下 Host 配方库是唯一规范库：Host 可用时 `listRecipes` 只返回 Host 条目（`hostManaged: true`），`saveRecipe`/`deleteRecipe`/`parseRecipe`/`recipeToYaml` 只读写 Host，不再合并 goose RPC 结果、不再在删除/查询未命中时回退 goose RPC；首次启用 Host 库前做一次性迁移：读取 goose 配方并写入 Host（同 id 已存在时保留 Host 条目；迁移失败不标记已迁移并保留 goose 条目可见/可重试），迁移完成后持久化标记；非 Tauri 或 Host 不可用时保持原 goose RPC 行为；`decodeRecipe`/`encodeRecipe` 与「启动」保持原 goose 门禁。

- **FR-007**（2026-12-28 修订）：Host 配方库的保存/删除/扫描与 `recipe_sources` 写入统一走 `persist` 的进程内文件锁 + 原子写 + 大小上限：新建配方在锁内重新扫描并生成 slug（并发保存同名不互相覆盖，得到不同 id）；读取配方文件与来源记录时校验格式/版本头（配方文件头或结构版本不符/未来版本直接拒绝，不把它改写为当前版本；来源记录保持对象校验）；`recipe_sources` 的 `write_at` 为整份原子替换（锁保证调用不交错、读取永不看到半写；跨 IPC 的读-改-写不做自动合并，属已知边界）；对可能被外部并发修改的文件使用 reread-retry 或 OS 级锁，冲突时有限重试后返回可读错误且不覆盖。

## 验收标准

- **AC-001**（FR-001）：Rust 测试保存配方后 `host_recipe_list` 返回 id、title、filePath 与 YAML 内容；命令已注册。
- **AC-002**（FR-002）：Rust 测试覆盖缺少 `title`/`version`/`description` 被拒绝；显式 `id` 更新同一文件；超过大小上限被拒绝。
- **AC-003**（FR-003）：Rust 测试 `to_yaml` 后 `parse` 往返字段一致；非法 YAML 或缺必填字段的 YAML 被拒绝。
- **AC-004**（FR-004）：Rust 测试删除存在的配方返回 `true` 并从列表移除；不存在返回 `false`；`../x` 等非法 id 被拒绝。
- **AC-005**（FR-005）：UI 单测中 Tauri 可用且 `recipes` 为 `off` 时配方页可用且不显示不支持提示；Host 配方与 goose RPC 配方合并展示；「启动」按钮在能力为 `off` 时不出现。

- **AC-006**（FR-006）：Host 可用且已迁移时 `listRecipes` 只含 Host 条目（即使 goose 返回同名/额外条目）；`deleteRecipe` 只删除 Host 条目、不触发 goose 删除，goose 的同 id 条目不会在下一次列表复活；迁移前 goose 独有条目被导入 Host；迁移失败的下一次调用会重试迁移；`isTauri` 为假时仍走 goose RPC；Host 可用时页在 `recipes` 为 `off` 时可用且不显示不支持提示。

- **AC-007**（FR-007）：并发保存两个同名新配方得到不同 id 且都完整可读；`recipe_sources` 并发读写在锁内串行、读取只看到完整合法对象且无半写残留；未来/未知格式的配方文件或来源记录被读取时拒绝且磁盘内容不变；超大写入被拒；原子写失败不留下半写文件。

## 成功标准

- **SC-001**：Rust 与 UI 单测覆盖 AC-001 至 AC-005；全量 UI 测试、UI 构建、Rust 测试、clippy、fmt 与 `check:specs` 通过。
- **SC-002**：[非构建型] 切换到非 goose 后端后，桌面版设置 → 配方页可用，可新建/编辑/导入 YAML/删除 Host 配方；goose 后端的配方启动行为不变。

## 不变量

- 不降低安全边界：库根一层扫描、拒绝重解析点/穿越、大小上限、原子写。
- goose 后端的配方列表、保存、deeplink、启动与定时行为不回归；Host 不写 goose 配方存储。
- 没有等价执行能力时不得把 Host 配方伪装成可启动。
