# 跨后端原生技能管理（backend-skills）

- ID：`backend-skills`
- 状态：已实现
- 关联计划：无
- 关联任务：无

## 意图

让使用 Claude Code 等外部后端的用户也能在司舵设置里管理技能，而不是因为司舵技能页绑定 goose 私有协议就被整页禁用；技能仍由各后端按原生目录与规则加载。

## 目标

- 当前生效后端预设为 `claude-code`、`codex`、`gemini`、`qwen-code`、`kimi`、`qoder` 或 `codebuddy` 时，「设置 → 技能」可用：`claude-code` 管理 `.claude/skills` / `~/.claude/skills`；`codex` 管理 `.agents/skills` / `~/.codex/skills`；`gemini` 管理 `.gemini/skills` / `~/.gemini/skills`（官方同时支持 `.agents/skills` 别名）；`qwen-code` 管理 `.qwen/skills` / `~/.qwen/skills`；`kimi` 管理 `.kimi/skills` / `~/.kimi/skills`（官方优先品牌目录，`merge_all_available` 时也加载 `.claude`/`.codex`/`.agents`）；`qoder` 管理 `.qoder/skills` / `~/.qoder/skills`；`codebuddy` 管理 `.codebuddy/skills` / `~/.codebuddy/skills`。
- 管理的技能以原生 `SKILL.md` 存放在对应目录，Claude Code 按原生规则加载；goose 后端的行为不变。
- goose 预设下，`.agents/skills`（工作区/全局）的增删改、导入导出改由 Host 直接写盘；插件、内置、配置目录等其他来源层继续以 goose 只读层补齐，技能锁与测试触发保留。
- 项目级技能目录受工作区信任门禁约束，路径与文件安全检查不下沉、不放宽。

## 非目标

- 本轮不接 Claude 的斜杠命令、agents、hooks、插件管理或 ACP `available_commands_update`。
- 不迁移 `.agents/skills` 到 `.claude/skills`；跨后端分发仍由共享技能库投影负责。
- 不为 Claude 后端实现 goose 的技能锁与 `测试触发`（两者依赖 goose sidecar / `.agents/skills` 锁文件）；原生模式下隐藏这两个入口。
- 不支持远程工作区；远程模式仍由现有本地作用域门禁拒绝。

## 功能需求

- **FR-001**：当当前运行时后端的预设为 `claude-code`、`codex`、`gemini`、`qwen-code`、`kimi`、`qoder` 或 `codebuddy` 时，技能设置页必须可用，不得仅因后端的 `skills` 能力不属于 `_goose` 扩展就显示「当前后端不支持该功能」；列表读取对应预设的 Projects/Global 原生技能目录下的 `<name>/SKILL.md` 直接子目录（`claude-code`：`.claude/skills` / `~/.claude/skills`；`codex`：`.agents/skills` / `~/.codex/skills`；`gemini`：`.gemini/skills` / `~/.gemini/skills`；`qwen-code`：`.qwen/skills` / `~/.qwen/skills`；`kimi`：`.kimi/skills` / `~/.kimi/skills`；`qoder`：`.qoder/skills` / `~/.qoder/skills`；`codebuddy`：`.codebuddy/skills` / `~/.codebuddy/skills`）。
- **FR-002**：技能页必须能够对上述原生目录新建、编辑、删除技能，保留 frontmatter 中未知字段；项目级与全局级各写各的目录；保存前校验名称与描述，不允许空名称、控制字符或同名冲突（大小写不敏感）。
- **FR-003**：工作区 `.claude/skills` 只有在工作区已信任时才可读取和写入；未信任时列表只返回用户级（全局）技能，项目级创建/修改/删除必须返回可读错误。
- **FR-004**：原生技能命令必须限制在工作区或用户目录的 `.claude/skills` 根内；拒绝路径穿越、符号链接/junction 根与技能目录、超过 1 MiB 的 `SKILL.md`；删除只能删除已核实的技能子目录，不得删除技能根或其外部文件。
- **FR-005**：goose 后端以及未声明宿主原生技能目录的其他后端行为保持不变：仍按现有后端能力门禁走 goose 来源接口，插件/内置层、技能锁与测试触发不退化。
- **FR-006**：项目级与用户级同名技能同时存在时，项目级优先；主列表只显示项目级条目，分层列表中用户级条目带被覆盖标记。
- **FR-007**：原生模式下导入必须兼容 version 1 的 skill JSON（`name`/`description`/`content`，可选 `properties`），冲突时自动追加 `-imported`、`-imported-2` 等后缀；导出结构与现有 goose 技能的 version 1 skill JSON 一致。
- **FR-008**：原生模式下技能页必须显示「当前使用 Claude 原生技能目录」的说明，并不显示依赖 goose 的技能锁与测试触发区块；不得向 `.agents/skills` 写入锁文件。
- **FR-009**：goose 预设下，Host 拥有 `.agents/skills`（项目）与 `~/.agents/skills`（全局）的列表/新建/编辑/删除/导入导出；其他来源层（`.goose/skills`、`.claude/skills`、插件、goose 配置目录技能、内置）由 goose 来源接口只读补齐并按 goose 加载顺序合并去重；`.agents` 条目由 Host 权威提供，非 `.agents` 条目的编辑/删除仍走 goose 来源接口；技能锁与测试触发行为不变。
- **NFR-001**：不得新增 goose 补丁、第三方依赖、后台服务或新的持久化存储键；不得改变 goose 后端既有行为。
- **NFR-002**：新增命令必须经过 `require_local_scope`、活动工作区校验，并在项目级操作前执行工作区信任门禁；写入必须原子替换，读取必须带上限；所有新增用户可见文案走 `t()` 且中英文成对。

- **FR-010**（2026-12-28 修订）：技能以目录为单位保留附属文件：`native_skill_list` 的 `supportingFiles` 返回技能目录内除 `SKILL.md` 外的普通文件相对路径（不跟随符号链接/junction，按名称排序，超量时截断并保持有界）；导出 JSON（version 1）在既有字段外包含 `supportingFiles: [{ path, content }]`（可选，缺省视为空）；导入时缺省兼容旧导出，提供时在技能目录内逐个重建普通文件，拒绝绝对路径、`..`、控制字符、符号链接/重解析点、超单文件/总量/数量上限的内容并给出原因；`native_skill_delete` 只删除通过 containment 校验的技能子目录（`SKILL.md` + 普通附属文件），遇到目录内符号链接/junction 不跟随。对含附属文件但未登记/超限的目录拒绝导出或导入后在错误中说明。

## 验收标准

- **AC-001**（FR-001）：给定当前后端预设 `claude-code`、`codex`、`gemini`、`qwen-code`、`kimi`、`qoder` 或 `codebuddy`（无 `_meta.goose`、能力门禁为关），打开技能页显示对应原生目录的技能列表与说明，不出现「当前后端不支持该功能」。
- **AC-002**（FR-002）：在原生模式下新建技能后，工作区（或全局）`.claude/skills/<dir>/SKILL.md` 存在且 frontmatter 含名称/描述；编辑后正文更新且未知 frontmatter 字段保留；删除后技能目录被移除。
- **AC-003**（FR-003）：工作区未信任时，原生列表只含全局技能；对项目级新建/编辑/删除返回信任错误且不写盘。
- **AC-004**（FR-004）：传入含 `..`、绝对路径、指向技能根外的符号链接/junction、超过 1 MiB 的 SKILL.md 或非直接子目录的删除路径时被拒绝，且外部文件不受影响。
- **AC-005**（FR-005）：goose 预设下 `native_skill_scope` 返回空，store 的技能动作仍调用原 ACP 连接方法；现有能力门禁与侧边栏行为不变。
- **AC-006**（FR-006）：工作区与全局各放置同名技能时，主列表显示工作区条目；`listSkillLayers` 结果中全局条目带 `properties.shadowed = true`。
- **AC-007**（FR-007）：导入一个合法 skill JSON 生成技能条目；目标中已有同名技能时自动改为带 `-imported` 的名称；导出 JSON 含 `version: 1`、`type: "skill"`、`name`、`description`、`content`。
- **AC-008**（FR-008）：原生模式下页面不渲染技能锁与测试触发区块，不产生 `.agents/skills` 写入；显示的说明文案在中文与英文界面都存在。
- **AC-009**（NFR-001）：代码审查与 grep 确认未新增 goose 补丁、第三方依赖、后台服务或持久化存储键；现有 goose 技能相关测试保持通过。
- **AC-010**（NFR-002）：Rust 单测与代码审查确认每个新命令先经过本地作用域与活动工作区校验，项目级读写前校验工作区信任，写入使用原子替换、读取上限 1 MiB；新增文案在中英文 i18n 字典都有关键字且源码无硬编码中文界面文案。
- **AC-011**（FR-009）：goose 预设下 `native_skill_scope` 返回 goose 的 `.agents/skills` / `~/.agents/skills`；列表合并 Host 条目与 goose RPC 层时，同一路径只出现一次、Host 条目带 `hostManaged`，同名按 goose 顺序标记 `shadowed`；goose 下技能锁与测试触发仍可见，发送到 Host 的编辑仅针对 `hostManaged` 条目，其余条目仍调用原 goose 接口。

- **AC-012**（FR-010）：创建含 `references/a.md` 与 `scripts/run.ps1` 的原生技能 → `native_skill_list` 的 `supportingFiles` 含这两个相对路径；导出 JSON 含 `supportingFiles` 两项，导入到另一根后两文件内容一致且重名按 `-imported` 处理；导入含 `../x`、绝对路径或符号链接条目被拒且不写盘；删除技能目录后两附属文件随目录移除，根与外部文件不受影响；旧版无 `supportingFiles` 的 JSON 仍可导入。

## 成功标准

- **SC-001**：Rust 新增 `native_skills` 模块的单元测试覆盖列表/创建/编辑/删除/导入、信任门禁与路径逃逸拒绝（至少 8 项）；UI 单元测试覆盖原生作用域路由与页面启用条件；新增依赖 0、补丁 0、后台服务 0。
- **SC-002**：[非构建型] 在 Claude Code / Codex / Gemini CLI / Qwen Code / Kimi Code / Qoder / CodeBuddy 后端下，技能页 6 类操作（列表、新建、编辑、删除、导入、导出）可用并分别以各自原生目录文件为准；真实账号下模型加载技能不在本轮自动化验证范围。

## 不变量

- 技能管理不按后端实例 id 写死，只按 profile 预设走宿主原生目录；目录映射表位于 Host 单处（`host_skill_targets`），前端仅负责预设名到显示名的映射。
- 原生 `.claude/skills` 文件格式保持与 Claude Code 规范兼容，未知 frontmatter 字段不丢失。
- goose 后端的技能来源接口、技能锁、测试触发与既有测试不改变。
- 任何项目级文件读写都先过工作区信任与活动工作区门禁；不跟随符号链接/junction。
- 不新增 goose 补丁，不改 sidecar 二进制。

## 假设

- Claude Code 后端（`claude-agent-acp`）按其原生规则加载项目 `.claude/skills` 与用户 `~/.claude/skills`；本切片只保证文件写入位置与格式正确，不在自动化中验证模型实际触发。
- 工作区信任状态由司舵已有注册表维护；外部后端自身加载技能的行为不因此改变，界面只约束司舵的读写入口。
