# Host 代理定义管理（host-agents）

- ID：`host-agents`
- 状态：已实现
- 关联计划：无

## 意图

`.claude/agents/*.md` 代理定义此前只能由 Host 只读展示，用户必须手工编辑文件。让 Host 直接管理这些定义（新建、编辑、删除），并按工作区信任门禁约束项目级写入；各后端是否加载 `.claude/agents` 仍由后端自身决定（Claude Code 原生读取）。

## 目标

- Host 提供 `native_agent_create` / `native_agent_update` / `native_agent_delete` 三个命令；项目级位于 `<workspace>/.claude/agents/`，全局级位于 `~/.claude/agents/`。
- 代理定义为带 YAML frontmatter 的 Markdown 文件；编辑时保留未知 frontmatter 字段，管理 `name`、`description`、`model`、`tools` 与正文。
- 设置页「子代理」增加新建、编辑、删除入口；桌面版且已打开工作区时可用，列表和工具覆盖展示不变。

## 非目标

- 不实现 hooks 编辑、插件管理或 `.claude/settings.json` 写入。
- 不迁移其他后端格式的代理定义（Codex/Gemini 等仍不加载 `.claude/agents`，页面仅展示本地定义）。
- 不解析或重写代理深层语义字段（skills、memory、permissionMode 等未知字段原样保留）。

## 功能需求

- **FR-001**：三个命令注册进 `main.rs`、`build.rs` 权限清单与 `capabilities/default.json`；命令先做本地作用域与活动工作区校验，项目级写入前调用工作区信任门禁。
- **FR-002**：名称必填（≤128 字符、无控制字符与路径分隔符）、描述必填（≤1024 字符）、正文与序列化结果 ≤256 KB；`model` ≤128 字符，`tools` 每项非空 ≤512 字符；同目录同名代理拒绝创建。
- **FR-003**：新建按名称 slug 生成文件名（冲突追加 `-2`）；更新只接受目标目录内的 `.md` 普通文件，保留未知 frontmatter 字段并把正文替换为新内容；写入使用原子替换。
- **FR-004**：拒绝符号链接/junction 根与库外路径；`agent_file_in_dir` 要求规范化父目录等于 agents 根且为普通 `.md` 文件。
- **FR-005**：`ClaudeAgentSettings` 显示新建/编辑/删除操作；新建/编辑表单字段为名称、描述、模型（可选）、工具（逗号分隔，可选）、指令内容；保存与删除后刷新列表并显示消息；失败显示错误。新增文案走 `t()` 中英文成对。

- **FR-006**（2026-12-28 修订）：Host 代理定义的创建/更新/删除在共享进程内锁内做读-改-写（在锁内检查同名与生成 slug 文件名，并发新建不互相覆盖；未知 frontmatter 字段保留）；对可被外部并发修改的定义文件使用 reread-retry 或 OS 级锁（有限次后返回可读错误且不覆盖）；大小上限、原子写与格式版本校验一致，未知/未来版本拒绝写回。

## 验收标准

- **AC-001**（FR-001）：代码审查确认命令注册与权限同步（capabilities 检查门禁通过），项目级创建/更新/删除均经 `require_trusted`。
- **AC-002**（FR-002）：Rust 测试覆盖同名代理拒绝、非法名称、空描述被拒绝。
- **AC-003**（FR-003）：Rust 测试覆盖新建/更新/删除往返、slug 文件名、更新保留未知 frontmatter 字段。
- **AC-004**（FR-004）：Rust 测试验证代理目录之外的文件无法被更新或删除。
- **AC-005**（FR-005）：UI 测试中点击新建并保存后调用 `native_agent_create` 且参数正确、页面显示已保存消息；i18n 测试通过。

- **AC-006**（FR-006）：并发新建两个同名代理得到不同文件名且都完整；更新保留未知 frontmatter 字段；写前被外部修改时有限重试合并/或拒绝且不覆盖外部内容；未来版本文件不被改写；超限被拒。

## 成功标准

- **SC-001**：Rust 与 UI 单测覆盖 AC-001 至 AC-005；全量 UI 测试、UI 构建、Rust 测试、clippy、fmt、`check:specs`、workspace-guards 通过。
- **SC-002**：[非构建型] 桌面版在「设置 → 子代理」可新建、编辑、删除 `.claude/agents` 定义，Claude Code 后端可加载这些定义。

## 不变量

- 不降低路径与文件安全边界；不改写 hooks、插件或 settings.json。
- 既有只读列表、工具覆盖提示与所有后端的展示行为不回归。
