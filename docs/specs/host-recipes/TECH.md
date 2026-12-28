# Host 拥有的配方库 — Tech

- 关联 `PRODUCT.md`：`docs/specs/host-recipes/PRODUCT.md`

## 现状代码

- `ui/src/acp/connection.ts:672-720` 的配方七件事全部走 `_goose/unstable/recipes/*`；`RecipeSettings.tsx` 的 `disabled = useCapability("recipes") === "off"` 把非 goose 后端整页禁用。
- `apps/desktop/src-tauri/src/native_apps.rs` 已有库根/重解析点/原子写/名称校验模式；`Cargo.toml` 已依赖 `serde_yaml`（native_skills 用于 frontmatter）。
- `newSession(recipeId)` 经 `conn.newSession(..., recipeId, ...)` 由 goose `session/new` 解析，只有 goose 能启动配方。

## 方案要点

### 2026-12-28 批次 6（FR-007 锁与版本校验）

- `apps/desktop/src-tauri/src/native_recipes.rs`：保存/删除/扫描经 `persist` 锁与原子写，新建在锁内重新扫描生成 slug；版本头/格式校验拒绝未知版本；`recipe_sources.rs` 写入纳入同一锁 + 原子写 + reread-retry。

### 2026-12-28 批次 5（FR-006 单一 Host 库与一次性迁移）

- `ui/src/state/storeCatalog.ts` 与 `ui/src/nativeRecipes.ts`：Host 可用时候选库只走 Host（list/save/delete/parse/toYaml）；新增版本化迁移标记与一次性迁移函数（goose 列表 → Host 保存，冲突保留 Host，失败不标记）；`ui/src/nativeRecipes.ts` 的合并函数保留为迁移辅助或移除，删除/回退路径删除。测试更新为单一来源与迁移/失败重试用例。

- 新增 `apps/desktop/src-tauri/src/native_recipes.rs`：库根 `home/.siduo/library/recipes`，每配方一个 `<slug>.yaml`。
  - 最小校验：`version`/`title`/`description` 非空字符串；其余字段（parameters、extensions、settings 等）透传不解释。
  - `host_recipe_save(recipe: Value, id: Option<String>)`：显式 id 更新已存在文件，否则 slug 新建；`host_recipe_to_yaml` / `host_recipe_parse` 做对象↔YAML 互转（serde_yaml，JSON Value 桥接）；`host_recipe_delete(id)` 精确 slug 删除；`host_recipe_list` 返回 id/recipe/filePath/lastModified。
  - 安全：库根一层扫描、拒绝重解析点/穿越/控制字符、1 MiB 上限、`fsutil::atomic_write`。
- 新增 `ui/src/nativeRecipes.ts`：`hostRecipesAvailable()`、`recipesPageDisabled`、`listHostRecipes`、`saveHostRecipe`、`deleteHostRecipe`、`recipeToYamlHost`、`parseRecipeHost`。
- 修改 `ui/src/state/storeCatalog.ts`：`listRecipes` 合并 Host + `gooseOptional` RPC；`saveRecipe` 在 goose RPC 可用时优先 RPC（保持可启动），否则 Host；`parseRecipe`/`recipeToYaml` Host 可用即走 Host；`deleteRecipe` Host 未命中回退 RPC；`decodeRecipe`/`encodeRecipe` 不变。
- 修改 `ui/src/components/settings/RecipeSettings.tsx`：门禁改 `recipesPageDisabled(useCapability("recipes"), hostRecipesAvailable())`；「启动」按钮仅 `recipes` 能力可用时渲染；Host-only 条目（`hostManaged` 且能力 `off`）显示不可启动说明。
- 未选方案：Host 写 goose 配方存储（越界改后端数据）；在 Rust 重实现 deeplink 编解码（协议语义大、无验证途径）；为外部后端伪造「启动」。
- 复杂度：一个 Rust 模块 + 一个前端工具文件，无新依赖/补丁/后台服务。

## 宪法检查

- [x] I. 规格先行：用户可见行为先写入 `PRODUCT.md`。
- [x] II. 验证门禁：Rust/UI 单测与全量检查（见测试）；补丁兼容与 e2e 因司舵运行中未执行。
- [x] III. 安全边界：路径/大小/重解析点校验，原子写。
- [x] IV. 补丁与依赖：无新增 goose 补丁；复用已有 `serde_yaml`。
- [x] V. 许可证与来源：配方格式来自本仓 `ui/src/recipes.ts` 已有 TS 模型，未复制 goose 源码。
- [x] VI. 界面与文案：新增文案走 `t()` 中英文成对。
- [x] VII. 简单优先与可回滚：独立用户级目录；回滚移除模块与前端分支即可。

## 风险

- Host 配方只做资产管理：用户可能误以为能在外部后端启动配方；界面以「仅管理、不可在当前后端启动」提示降低误解。
- 最小校验不解释 parameters/sub_recipes 深层结构；非法深层字段在启动/导入 goose 时才暴露。

## 测试

- Rust `native_recipes::tests`：保存/列表/往返 YAML、必填校验、显式 id 更新、删除存在/不存在/非法 id、库根为文件时拒绝。
- UI `nativeRecipes.test.ts`：门禁与命令转发、null/false 回退。
- UI 状态层 `nativeRecipesStore.test.ts`：合并、保存优先 RPC、能力 off 时走 Host、非 Tauri 原路径。
- UI `RecipeSettings.test.tsx`：`recipes` off 且 Host 可用时页面可用、启动按钮不出现（AC-005）。

## 回滚

- 移除 `native_recipes` 模块、注册与权限项；删除 `ui/src/nativeRecipes.ts` 与 store/RecipeSettings 分支，恢复原 disabled 判断。`~/.siduo/library/recipes` 文件保留。

## 复杂度跟踪

无。
