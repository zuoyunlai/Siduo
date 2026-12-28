# ADR 0010：跨后端资产由司舵 Host 统一管理，后端适配器声明能力并原生执行

- 状态：已采纳
- 日期：2026-12-28
- 相关 ADR：[0008](0008-acp-bridge-security-baseline.md)、[0009](0009-backend-contract-layers.md)
- 相关规格：[`backend-skills`](../specs/backend-skills/PRODUCT.md)、[`host-apps`](../specs/host-apps/PRODUCT.md)、[`host-recipes`](../specs/host-recipes/PRODUCT.md)、[`multi-backend`](../specs/multi-backend/PRODUCT.md)、[`backend-contract`](../specs/backend-contract/PRODUCT.md)、[`skill-layers`](../specs/skill-layers/PRODUCT.md)
- 相关代码：`apps/desktop/src-tauri/src/library.rs`、`apps/desktop/src-tauri/src/native_skills.rs`、`apps/desktop/src-tauri/src/native_apps.rs`、`apps/desktop/src-tauri/src/native_recipes.rs`、`ui/src/backendCapabilities.ts`、`ui/src/nativeSkills.ts`、`ui/src/nativeApps.ts`、`ui/src/nativeRecipes.ts`、`ui/src/components/settings/SkillSettings.tsx`、`ui/src/components/settings/AppSettings.tsx`、`ui/src/components/settings/RecipeSettings.tsx`

## 背景

司舵已经支持多个 ACP 后端，但资产能力仍然按“每个后端各管各的”实现：

- 技能、命令、代理与 hooks 的兼容大多做在 goose 补丁里；内置 goose 因而能读取 `.claude/skills` 等 Claude 生态资产。
- 技能设置页的列表、创建、编辑、删除依赖 goose 私有的 `_goose/unstable/sources/*`；能力矩阵把整个 `skills` 行归为 `gooseExtension`，Claude Code 后端不提供这套方法，于是整页被判定为“不支持”。
- 外部后端不继承 goose 补丁是既定边界；但技能首先是文件系统资产，管理它不需要后端进程内改造。现状把“Host 能做的资产管理”和“后端进程内的执行语义”混成了一个能力门禁。
- 补丁维护成本随 goose 升级持续存在（`patches/goose` 数量与私有增量），而 ADR 0009 已确定原则：桥层能可靠观察或执行的，不新增进程内补丁。

用户需要的是：同一份技能、插件、hooks 等资产，在任意已支持后端上尽量共用；各后端原生能力继续释放，而不是为了统一退化成最低共同功能集。

## 决策

1. **Host 拥有跨后端资产**。技能、命令、代理、hooks、插件与 MCP 条目各自使用规范模型，由司舵 Host 的资产层统一管理；共享来源放在 `.siduo/library/`（工作区）与 `~/.siduo/library/`（用户级），MCP 继续使用现有集中注册表。设置、导入导出、哈希/锁、信任与授权都围绕这一层，不再以某个后端的私有 RPC 作为全局管理入口。
2. **后端适配器声明细粒度能力矩阵**。能力按动作与形态声明（例如技能的 discover / create / edit / execute、hook 事件、插件组件），不再用一个布尔值代表整类能力。矩阵来自后端预设事实表、握手与调用探测；未声明或探测失败按动作降级，界面必须显示降级原因，不得整页静默禁用。
3. **投影与原生执行优先（native-first）**。适配器把规范资产投影到后端原生可读的位置和格式，只写入已核实目录（`docs/compatibility/acp-backends.md` 与 `library.rs` 的 verified targets），由后端自己加载执行；司舵不为了“统一”在原生能力之外再加一层运行时。首个落地：`claude-code` 预设的技能由 Host 直接读写 `.claude/skills` 与 `~/.claude/skills`，保持 Agent Skills `SKILL.md` 规范并保留未知 frontmatter 字段；`goose` 预设的技能 CRUD 同样已由 Host 统一管理（项目 `.agents/skills` 与全局 `~/.agents/skills`，见 `backend-skills` FR-009），不再使用 goose 来源接口；预设展示名、技能目录与 Library 投影目标只由单一适配器事实表（`adapter_facts.rs`）维护并导出给 UI。
4. **只有桥层无法观察或可靠执行的能力才留在后端进程内**。Claude hooks 生命周期、技能/代理 frontmatter 深语义、工作区信任快照、命令策略、脱敏等继续走 goose 补丁（或上游化、后端原生实现），并按 ADR 0009 的能力 ID 记账；不把补丁扩散到资产管理。同一能力必须有唯一执行者，禁止原生与桥层双跑。
5. **标准协议优先**。跨后端菜单、命令与通知优先消费 ACP 标准能力（如后续接入 `available_commands_update`），不把 goose 私有方法固化成司舵 UI 的前提。
6. **渐进迁移与可回滚**。一次只把一个动作从后端私有接口迁到 Host 资产层；旧后端路径保持不变直到对应动作通过测试。回滚以撤销适配器绑定的 Host 动作或开关为粒度，不迁移、不破坏已有资产文件。

## 备选方案

- **继续以 goose 补丁为唯一兼容层**：每加一个后端都要复制 goose 协议或在进程内模拟 goose，外部后端不受司舵控制，且补丁升级成本递增；技能页被单一后端协议绑定的问题无法解决。否决。
- **让所有后端都通过 goose 间接执行资产**：外部后端丢失原生技能、hooks、插件与上下文缓存能力，多一层转发与延迟，且无法覆盖不同后端的专有特性。否决。
- **为每个外部后端实现 `_goose/unstable/sources/*` 私有协议**：把 UI 语义固化进每个适配器，复制 goose 的 source 模型，后续加后端仍要重写。否决。
- **只保留所有后端的共同能力（最低共同分母）**：最省维护，但会主动关闭各后端原生高级能力，违背“多端能力最大化”。否决。
- **全部下沉桥层统一运行 hooks/语义**：桥层无法可靠观察进程内事件（prompt hook、compaction、子代理生命周期等），也拿不到完整的技能加载语义；只能在可观察子集成立。否决作为全量替代，但保留作可桥接子集方案。

## 影响

- 正面：技能管理不再被 goose 握手卡住，包括 goose 在内的各预设后端均可直接管理原生技能；共享库投影可继续作为跨后端分发入口；新增后端只需在单一适配器事实表声明展示名、技能目录与投影目标，不改技能页；goose 补丁只承担深语义与安全不变量，便于按 ADR 0009 逐步收缩。
- 负面：新增 Host 原生命令与按预设的目录映射需要维护；不同后端的技能目录/格式差异需要逐项核实并标注；Host 管理项目级资产必须执行工作区信任门禁，而外部后端自身是否加载不受司舵控制，界面需如实提示保护边界。hooks/plugins 的通用化比技能更晚，短期仍会出现按后端差异。
- 需同步：`docs/specs/backend-skills/`、`docs/specs/multi-backend/TECH.md`、`docs/specs/backend-contract/TECH.md`、`docs/compatibility/acp-backends.md`、`ui/src/backendCapabilities.ts`、`library.rs` 的 verified targets、`library.rs` 的投影计划/矩阵文案。

## 回滚

- 决策级：退回 ADR 0009 的后端契约分层，停止新增 Host 资产入口，保留现有 goose 路径。
- 动作级：移除 `claude-code` 预设的 Host 技能动作绑定，技能设置页恢复按 goose 能力门禁显示；原生 `.claude/skills` 文件不被迁移或删除，用户手工维护的技能仍然有效。goose 预设的技能 CRUD 已由 Host 统一管理（项目 `.agents/skills` 与全局 `~/.agents/skills`，见 `backend-skills` FR-009），不回退到 goose 来源接口。
- 命令级：删除 `adapter_facts.rs` 的预设映射与 `native_skills.rs` 的命令注册并撤销前端调用；`.siduo/library` 投影与 manifest 不受影响。

## 验证

- `backend-skills` 的 AC：Claude 后端技能页可用；CRUD/导入导出读写原生目录；工作区信任门禁与路径 containment 生效；goose 后端回归不变（Rust 单测、UI 单测与 `check:specs`）。
- 首切片落地前不修改任何 goose 补丁与 sidecar 二进制；`patches/goose/` 的兼容门禁保持原状。
- 后续动作（命令、hooks、插件）必须先有各自规格与 AC，并按能力矩阵声明与探测，不以本 ADR 直接扩权。
