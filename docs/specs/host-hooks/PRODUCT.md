# Host Hook 管理（host-hooks）

- ID：`host-hooks`
- 状态：已实现
- 关联计划：无

## 意图

`.claude/settings.json` 中的 hooks 此前在设置页只能只读查看。让 Host 提供项目级 hooks 的新增与删除（仅 command 型），写入前经过工作区信任门禁并保留 settings.json 其他字段；用户 hooks、插件 hooks 与本地 settings 仍只读展示。

## 目标

- 增加 `native_hook_add` / `native_hook_delete` 命令：读写 `<workspace>/.claude/settings.json` 的 `hooks` 对象。
- 设置页「Hooks」增加添加项目 Hook 表单（事件、matcher 可选、命令）与项目 command hook 的删除按钮；其他来源 hooks 不可删改。

## 非目标

- 不编辑用户级 `~/.claude/settings.json`、项目 settings.local.json 或插件 hooks.json。
- 不支持 prompt/agent 等非 command 型动作的编辑；不校验事件是否被司舵触发（沿用现有未触发标记）。
- 不实现 hooks 启用/停用或插件 hooks 管理。

## 功能需求

- **FR-001**：`native_hook_add(state, workspace, event, matcher?, command)` 校验事件（≤64 字符、仅字母数字下划线）、matcher（≤512 字符、无控制字符）、command（非空、≤4096 字符、无控制字符）后，按事件与 matcher 查找或创建规则并向 `hooks` 数组追加 `{type:"command", command}`；保留 settings.json 其他字段并原子写入。
- **FR-002**：`native_hook_delete(state, workspace, event, matcher?, command)` 仅在项目 settings.json 中删除第一条匹配的 command 动作；规则动作清空时移除规则；不存在返回 `false`。
- **FR-003**：两个命令先做本地作用域与活动工作区校验，并调用工作区信任门禁；settings.json 必须是工作区内普通文件，`.claude` 拒绝重解析点；非法 JSON 或超过 1 MB 拒绝且不覆写。
- **FR-004**：HookInfo 增加 `command`（完整命令文本，`detail` 仍截断）；HooksSettings 增加添加表单与项目 command hook 删除按钮，新增文案走 `t()` 中英文成对。
- **NFR-001**：命令注册进 `main.rs`、`build.rs` 权限清单、`capabilities/default.json` 与 workspace-guard-manifest；不新增补丁或依赖。

- **FR-005**（2026-12-28 修订）：`.claude/settings.json` 中 hooks 的读-改-写必须在共享进程内锁内进行，并对可能同时修改该文件的外部 CLI 做重读比对重试：读取原始字节 → 在内存中修改 → 写入前重读文件，若内容已变化则基于最新内容重做有限次；仍冲突时返回可读错误且不得覆盖外部修改；保留未知字段，大小上限与原子写一致，失败不留下半写文件。

## 验收标准

- **AC-001**（FR-001）：Rust 测试中向已有 settings 值添加同类 matcher 的 hooks 追加到同一规则、不同 matcher 创建新规则，其他顶层字段保留。
- **AC-002**（FR-002）：Rust 测试中删除仅移除匹配的 command 动作，规则清空后事件数组为空，重复删除返回 false。
- **AC-003**（FR-003）：代码审查确认三个门禁调用与路径/大小校验存在；workspace-guards 检查通过。
- **AC-004**（FR-004）：UI 测试中填写 Hook 命令并点击添加会调用 `native_hook_add` 且显示已添加消息，i18n 测试通过。
- **AC-005**（NFR-001）：capabilities 同步检查、cargo test、clippy、UI build 通过，无新增依赖。

- **AC-006**（FR-005）：在写前模拟外部进程修改 `.claude/settings.json`（内容变化）→ 实现基于最新内容重试成功合并两者的 hooks；持续变化超过重试上限返回可读错误且文件保持外部内容；大文件超限被拒；未知字段保留；并发 add/delete 不会丢失其中一方。

## 成功标准

- **SC-001**：Rust 与 UI 单测覆盖 AC-001、AC-002、AC-004；全量 UI 测试、构建、Rust 测试、clippy、fmt、`check:specs`、workspace-guards 通过。
- **SC-002**：[非构建型] 桌面版在可信工作区的「设置 → Hooks」可添加/删除项目 command hook，settings.json 其他配置保留。

## 不变量

- 不改写用户级与插件 hooks；不破坏 settings.json 未知字段；不降低路径与信任安全边界。
- 既有 hooks 只读列表、未触发标记与加载错误提示行为不变。
