# 跨后端原生技能管理 — Tech

- 关联 `PRODUCT.md`：`docs/specs/backend-skills/PRODUCT.md`

## 现状代码

- 能力门禁：`ui/src/backendCapabilities.ts` 把 `skills` 映射为 `gooseExtension`，只有握手声明 `_meta.goose` 或调用成功才不是 `off`。
- 技能页：`ui/src/components/settings/SkillSettings.tsx` 在 `useCapability("skills") === "off"` 时只渲染 `UnsupportedNotice`；其余动作依赖 store 的 `listSkills` / `listSkillLayers` / `createSkill` / `updateSkill` / `deleteSkill` / `exportSkill` / `importSkill`。
- store 动作：`ui/src/state/storeCatalog.ts` 通过 ACP 连接调用 `_goose/unstable/sources/*`；`ui/src/acp/connection.ts` 实现对应请求。
- 既有事实：`apps/desktop/src-tauri/src/library.rs` 已把 `claude-code` 预设映射到 `.claude/skills`、`goose` 映射到 `.agents/skills` 作为已核实投影目标；`backend::effective_preset` 从 profile 声明或 argv 推断预设。
- 既有信任与路径工具：`workspace_trust::{is_trusted, require_trusted}`、`workspace::require_active_workspace`、`workspace_scope::require_local_scope`、`fsutil::{read_capped, atomic_write}`。

## 方案要点

### 2026-12-28 批次 5（FR-010 技能附属文件）

- `apps/desktop/src-tauri/src/native_skills.rs`：`read_entry` 枚举并返回 `supporting_files`（普通文件相对路径、排序、有界、不跟随链接）；`NativeSkillExport`/导入支持 `supportingFiles`（相对路径 + 文本内容），缺省为空保持 version 1 兼容；导入时规范化并限制路径/数量/单文件与总大小，拒绝穿越、控制字符与链接；`ui/src/nativeSkills.ts::exportNativeSkill` 同步输出 `supportingFiles`。测试覆盖列表/导出/导入/拒绝路径与旧格式兼容。

- 新增 Rust 模块 `apps/desktop/src-tauri/src/native_skills.rs`，在 `main.rs` 注册命令：
- `native_skill_scope(workspace)`：本地作用域 + 活动工作区校验；按 `state.active_backend()` 对应 profile 的 `effective_preset`（内置后端按 `goose`）返回 `{ preset, projectDir, globalDir }`：`claude-code` → `.claude/skills` / `~/.claude/skills`；`codex` → `.agents/skills` / `~/.codex/skills`；`gemini` → `.gemini/skills` / `~/.gemini/skills`（官方文档另声明 `.agents/skills` 别名）；`qwen-code` → `.qwen/skills` / `~/.qwen/skills`；`kimi` → `.kimi/skills` / `~/.kimi/skills`（官方源码：品牌目录优先，`merge_all_available` 时同时加载 `.claude`/`.codex` 与通用 `.agents`）；`qoder` → `.qoder/skills` / `~/.qoder/skills`（官方 Docs：用户级同名覆盖项目级）；`codebuddy` → `.codebuddy/skills` / `~/.codebuddy/skills`；`goose` → `.agents/skills` / `.agents/skills`；其它未核实预设返回空。
  - `native_skill_list(workspace)`：项目根由预设映射决定（仅在工作区已信任时读取），全局根为用户目录下对应预设目录；每个直接子目录读取常规文件 `SKILL.md`（上限 1 MiB），解析 frontmatter（`serde_yaml` 已在依赖中），未知字段原样放入 `properties`；同名时项目优先，全局条目加 `properties.shadowed = true`；跳过符号链接与 Windows reparse point/junction。
  - `native_skill_create(workspace, input)` / `native_skill_update(workspace, path, global, name, description, content)` / `native_skill_delete(workspace, path, global)` / `native_skill_import(workspace, data, global)`：仅接受已核实技能根内的直接技能目录；写前做 canonical containment 与链接检查；项目级写前调用 `workspace_trust::require_trusted`；写入采用 `atomic_write`；保留原 frontmatter 未知字段；名称/描述不可为空、不可含换行/控制字符；导入冲突自动 `-imported` 后缀。
  - 导出由前端按 version 1 skill JSON 生成，结构为 `{version:1,type:"skill",name,description,content}`，与现有 goose 导出对齐。
- 新增 `ui/src/nativeSkills.ts`：封装 Tauri 调用；`nativeSkillScope(workspace)` 在非桌面或调用失败时返回 `null`；其余调用直接传给 Host 并让错误冒泡。
- 新增 `ui/src/gooseSkills.ts`：goose 预设下合并 Host `.agents/skills` 条目与 goose 只读来源层。Host 条目优先并标记 `hostManaged`；RPC 同路径条目被替换；按 goose `all_skill_dirs_with_snapshot` 的目录顺序（项目 `.agents/.goose/.claude` → 项目插件 → 全局 `~/.agents` → 配置目录 → 其他全局 → 用户插件 → 内置）重算同名 `shadowed`。
- 新增 `ui/src/useNativeSkillScope.ts`：以 `backendStatus` 的 activeId/generation/incarnation 与 workspace 为依赖刷新原生作用域；导出纯函数 `skillPageDisabled(capability, provider)` 供单元测试：仅当 goose 能力为 `off` 且宿主原生作用域不可用时禁用页面。
- 修改 `ui/src/state/storeCatalog.ts`：技能动作先取原生作用域。除 `goose` 外的原生预设全程走 native；`goose` 的列表走 `listGooseSkillLayers` 合并，创建/导入/导出走 Host，编辑/删除仅对 `hostManaged` 条目走 Host，其余（插件/配置目录/内置等）仍调用原 goose 来源接口；无原生作用域时保持原 goose 路径。
- 修改 `ui/src/components/settings/SkillSettings.tsx`：用 `useCapability("skills")` + `useNativeSkillScope(workspace)` 判定 `disabled`；仅非 goose 的原生预设显示目录说明、隐藏技能锁与测试触发并跳过技能锁写入。goose 即使走 Host-first CRUD，仍保留来源层说明、技能锁与测试触发。
- 新增文案在 `ui/src/i18n.ts` 中英文成对加入。
- 补丁边界：本轮不改 `patches/goose/` 与 sidecar；技能/代理执行语义、工作区信任与 Claude hooks 补丁继续服务内置 goose 后端，清理门槛记录在 `patches/goose/LEDGER.md`「2026-12-28 跨后端资产归属修订」。
- 未选方案：为 Claude 实现 `_goose/unstable/sources/*` 私有协议代理（把 UI 语义固化进每个后端）；只在 UI 去掉门禁后照旧调 goose 接口（Claude 会直接失败）；让 Claude 读写 `.agents/skills`（偏离 Claude 原生目录，需改 Claude 加载规则且会退回 goose 依赖）。
- 复杂度说明：不新增依赖、补丁、后台服务或持久化键；新增的是小范围 Host 文件命令与一个纯前端 IPC 封装；目录映射以预设表形式集中，便于后续把 Codex/Gemini 纳入同一适配器模式。

## 宪法检查

- [x] I. 规格先行：`PRODUCT.md` 已描述原生技能管理、降级与边界。
- [x] II. 验证门禁：补齐 Rust 单测、UI 单测、`check:specs`、类型与构建验证。
- [x] III. 安全边界：本地作用域、活动工作区、项目级信任门禁、路径 containment、链接拒绝、1 MiB 读取上限、原子写；不放宽 `read_workspace_file`/goose 门禁。
- [x] IV. 补丁与依赖：无 goose 补丁、无新依赖；`serde_yaml` 与 `fsutil` 均为既有能力。
- [x] V. 许可证与来源：全部为本仓原创实现；Claude 技能目录布局引自 `docs/compatibility/claude-code-compat.md`（文档事实，不复制代码）。
- [x] VI. 界面与文案：新增文案走 `t()`；原生模式隐藏不适用的 goose 专属入口，加载/错误/空状态沿用既有组件。
- [x] VII. 简单优先与可回滚：只新增一个 Host 模块与一个 store 分支；回滚为撤掉 `native_skill_scope` 绑定、恢复页面仅按 `useCapability("skills")` 禁用即可；用户 `.claude/skills` 文件不受回滚影响。

## 风险

- 真实 Claude 模型是否按预期加载由 Claude Code/适配器决定；本切片只保证目录/格式正确，未在自动化中覆盖真实模型触发（交付说明标注未验证）。
- 外部后端不继承司舵的工作区信任门禁：司舵只限制自己管理的读写入口，Claude 自身仍按其规则加载工作区 `.claude` 配置；界面需提示这一边界。
- 非信任工作区下项目技能只从列表隐藏；已有项目文件不会被删除。

## 测试

- Rust `native_skills.rs` 单测：列表/同名遮蔽、创建/更新保留未知 frontmatter/删除、导入重名后缀、名称与描述校验、1 MiB 上限、`..` 与绝对路径/符号链接/junction 拒绝（AC-002、AC-004、AC-006、AC-007）。
- Rust `native_skills.rs` 单测与既有 `workspace_trust` 组合验证信任参数分支（AC-003）。
- UI 新测：`nativeSkills` 作用域/导出格式；`useNativeSkillScope` 的 `skillPageDisabled` 判定；store `listSkills`/`listSkillLayers` 在原生作用域下调用 native 命令并过滤被覆盖项、在无作用域时仍走连接（AC-001、AC-005、AC-006）。
- 门禁：`npm run check:specs`、`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test`（相关模块）。

## 回滚

- 撤销 `native_skill_scope` 在 UI store 中的分支与 SkillSettings 的原生判定，页面恢复完全由 goose 能力门禁控制；删除 `native_skills.rs` 的命令注册与模块。
- 原生目录中的 `SKILL.md` 不被迁移或删除；无数据格式变更、无持久化键需清理。

## 复杂度跟踪

无。
