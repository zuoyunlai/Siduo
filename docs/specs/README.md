# 规格文档约定

每个功能一个目录：`docs/specs/<id>/`，至少包含 `PRODUCT.md` 与 `TECH.md`；实施开始后可增加 `TASKS.md` 与 `checklists/`。

治理基线见 [`CONSTITUTION.md`](CONSTITUTION.md)。所有规格和计划都必须遵守其中的 I–VII 条原则。

## PRODUCT.md

- 状态：草稿 / 待批准 / 已实现 / 暂缓。
- 目标 / 非目标：用户可观察的结果与明确边界。
- 功能需求：`FR-###`（功能）与 `NFR-###`（非功能），每条必须可测试。
- 验收标准：`AC-###`，必须引用至少一个 `FR-###` / `NFR-###`。
- 成功标准：`SC-###`，必须含数字/阈值，或标注 `[非构建型]`。
- 不变量：任何实现都不能破坏的约束。
- 假设：本次不验证但已知成立的前提。
- 关键歧义用 `[NEEDS CLARIFICATION: 具体问题]` 标记，全篇最多 3 个；`已实现` 状态必须为 0。

## TECH.md

- 现状代码、方案要点、风险、测试、回滚。
- 宪法检查：逐条对照 `CONSTITUTION.md`；不适用写“不适用”。
- 复杂度跟踪：只有存在违反或明显偏离时才填；没有写“无”。
- 任务与测试尽量引用 `FR-###` / `AC-###`。

## TASKS.md

- 可选；由 `/spec-converge` 或实施计划维护。
- 格式：`- [ ] T001 [P] [FR-001] 描述，包含精确文件路径`。
- `[P]` 表示可并行；每条任务必须引用存在的需求 ID。
- 收敛阶段只追加 `## Phase N: 收敛`，不改写已有任务。

## checklists/

- 可选；需求质量清单，不是实现测试。
- 文件示例：`requirements.md`、`ux.md`、`security.md`。
- 条目要问“需求是否写清楚”，不要问“功能是否工作”。
- `[x]` 表示评审者确认需求质量项满足；实现者不要替评审者勾选。
- `已实现` 规格的未勾选项会让 `check-specs` 失败。

## 已建立的规格

| 目录 | 状态 | 内容 |
|---|---|---|
| `attention-queue/` | 已实现 | 跨会话审批保留与通知中心（P0-1） |
| `context-chips/` | 已实现 | `@` 引用、附件与选区 chip（P0-4） |
| `session-elicitation/` | 已实现 | ACP 结构化表单（P1-1） |
| `workspace-symbols/` | 已实现 | 工作区符号索引（P1-3 阶段 1） |
| `markdown-section-tool/` | 已实现 | 模型按标题读取 Markdown 单节 |
| `read-only-pairing/` | 已实现 | 局域网只读共享（P2-5） |
| `command-handoffs/` | 已实现 | 命令执行后的下一步操作条（P1-4） |
| `spec-panel/` | 已实现 | 右侧面板的结构化规格视图 |
| `guardrails/` | 已实现 | 上下文与成本护栏 |
| `local-control-events/` | 已实现 | 本地控制事件轮询与发布 |
| `install-import-safety/` | 已实现 | 技能/配方导入冲突、哈希与来源、路径 containment、缓存与内置示例 |
| `skill-layers/` | 已实现 | 技能来源层（项目/插件/全局/内置）与加载优先级 |
| `skill-health/` | 已实现 | 生效技能只读体检摘要与编辑器上下文 Token 估算 |
| `skill-feedback/` | 已实现 | 技能显式结果反馈（有用/部分有效/没帮上）与本地统计 |
| `resumable-workflows/` | 已实现 | 本地可暂停、恢复与审批的分步工作流 |
| `provider-reliability/` | 已实现 | 内置后端 fork、UTF-8/结构化 diff 与 provider 预设 |
| `m0-rustcode-skeleton/` | 已实现 | 历史 RustCode M0 骨架（已被 Tauri+ACP 取代） |
| `m0-tauri-acp-skeleton/` | 已实现 | Tauri + ACP 流式聊天、会话恢复与主题导入 |
| `m1-coding-experience/` | 已实现 | 工作区树、文件预览、结构化 diff 与命令审批 |
| `command-policy/` | 已实现 | 命令级 allow/prompt/forbidden 规则 |
| `provider-ui/` | 已实现 | 多 provider 切换、Key 存储与能力提示 |
| `hook-context-ordering/` | 已实现 | 恢复会话时 hook 上下文不破坏工具调用配对，OpenAI 格式化重排 |
| `session-branching/` | 已实现 | 从任意消息 fork 并切换会话分支 |
| `workspace-trust/` | 已实现 | 不可信工作区门禁与信任管理 |
| `task-review-package/` | 已实现 | 任务简报、审查包与子代理账本摘要 |
| `skill-trigger-eval/` | 已实现 | 技能触发评测与隔离运行 |
| `companion-dock/` | 已实现 | 伴随预览 Dock 与空状态 |
| `bundles-catalog/` | 已实现 | 带哈希的技能/配方集合包与远程 catalog |
| `integrated-terminal/` | 已实现 | 右侧 dock 集成终端（ConPTY + xterm.js） |
| `integrated-terminal-tabs/` | 已实现 | 集成终端多标签（独立进程、标签栏与切换回放） |
| `external-backend/` | 已实现 | 可执行任意本机命令的 profile + 非回环明文 ws 拒绝 |
| `remote-workspace/` | 草稿 | 远端命令在远端用户权限内执行，司舵不加沙箱 |
| `multi-backend/` | 已实现 | 多后端运行时、共享资产（Library/MCP）、司舵 MCP 协作与后端发现向导 |
| `backend-contract/` | 已实现 | 后端契约分层、深度能力三态协商与补丁归属/预算 |
| `differentiation-visibility/` | 草稿 | 差异化能力可见与首次体验（开关默认与分组、能力发现引导、保护矩阵、热生效、示例、本地指标） |
| `collaboration-templates/` | 草稿 | 多后端三阶段协作模板（计划→执行→审查、隔离工作树、审查包、阶段结果、阶段真实改动交付与删除前保留） |
| `fanout-compare/` | 已实现 | 并行扇出结果并排对比面板、一键模型汇总与各路改动统计 |
| `team-assets/` | 已实现 | 团队资产包导出/导入（`.siduo/` 资产 + 非秘密 MCP 结构，受信任与冲突规则保护） |
| `keyboard-shortcuts/` | 草稿 | 全局 keydown 接管 + WebView2 保留组合 |
| `themed-confirm-dialog/` | 已实现 | ui/src 全部确认交互改用跟随主题的应用内模态框（ConfirmDialog + ConfirmHost 队列） |
| `native-control-theming/` | 已实现 | 复选框强调色、文件选择入口与窗口标题栏跟随应用主题 |
| `backend-skills/` | 已实现 | Claude 后端经 Host 原生命令管理 `.claude/skills` 与 `~/.claude/skills` 技能（列表/增删改/导入导出） |
| `backend-settings/` | 已实现 | 外部后端的子代理/工具权限/集合包降级与 NO_PROXY 本机直连 |
| `host-apps/` | 已实现 | Host 拥有用户级应用库（`~/.siduo/library/apps`），外部后端也可导入/预览/导出/删除应用 |
| `host-recipes/` | 已实现 | Host 拥有用户级配方库（`~/.siduo/library/recipes`），外部后端也可管理配方资产；goose 仍是唯一执行者 |
| `host-schedules/` | 已实现 | Host 拥有跨后端定时计划（interval/daily 子集），应用运行期间由前端代表当前后端执行；goose 计划合并展示 |
| `acp-transcript-fidelity/` | 已实现 | ACP 流式更新保真：plan 展示、per-session chunk 批合并、未知更新有界保留、usage cost 对齐 |
| `acp-slash-commands/` | 已实现 | 外部后端经 ACP `available_commands_update` 通告的斜杠命令进入 `/` 补全；goose RPC 仍优先 |
| `acp-connection-errors/` | 已实现 | ACP 连接失败即时明确报错：桥接重试耗尽/缺少桌面启动能力/运行时未就绪的本地化可操作文案 |
| `host-agents/` | 已实现 | Host 管理 `.claude/agents` 代理定义（新建/编辑/删除），项目级受工作区信任门禁约束 |
| `host-hooks/` | 已实现 | Host 管理项目级 `.claude/settings.json` 的 command 型 hooks（添加/删除），保留其他字段并受工作区信任门禁约束 |
| `host-extensions/` | 已实现 | 非 goose 后端扩展页只读展示共享 MCP 注册表中已授权给当前后端的服务器，保留 MCP 设置页引导 |
| `logging-resilience/` | 已实现 | Rust 日志的 stderr 镜像在管道关闭时不 panic，不阻断 ACP 握手与文件日志 |
| `acp-session-resume/` | 已实现 | 仅声明 `sessionCapabilities.resume` 的外部后端用 `session/resume` 恢复会话（无回放，保留本地视图）；支持 `load` 的后端仍走 `session/load` |
| `session-title-language/` | 已实现 | 自动生成的会话标题跟随用户消息语言，技术标识符保持原样 |
| `brand-rename/` | 已实现 | 品牌更名司舵（Siduo）：全量标识更名、舵轮图标与仓库改名 |
| `server-web-mode/` | 已实现 | Ubuntu 无头服务器模式与网页面板（独立 crate `apps/server`；多后端/工作区/文件/Git/25 个设置分区已实现，宝塔反代 + HTTPS 部署；39 条 AC 全部 WSL Ubuntu 真机实测通过；保护能力不对等见 `docs/server-mode.md`） |
| `chat-session-ruler/` | 已实现 | 聊天主栏左侧的会话位置刻度条：等距消息刻度、当前定位刻度、悬停摘要与键盘跳转 |
| `tool-governance-gateway/` | 草稿 | 工具调用治理网关：三层拦截、后端 × 三层保护矩阵、策略求值语义、fail-closed、治理审计与保护报告 |
| `host-parity/` | 待批准 | 宿主护栏对等：服务宿主与桌面宿主在语义层与事后层同保护等级（治理与脱敏单一真源、fail-closed、矩阵如实分档、残余差异三处标注） |
| `client-tiers/` | 待批准 | 客户端能力分层：形态（完整/观察/遥控）声明与授予、端分层行为差异、事件推送、per-client 只读、PWA 遥控端 |
| `backend-credential-broker/` | 草稿 | 后端凭据代理：短期票据 / 子进程环境变量 / 回环代理三模式与按后端投放矩阵 |
| `release-trust/` | 已实现 | 安装包签名脚手架与未签名显式状态、updater 清单生成与产物一致性校验 |

历史设计仍保留在 `docs/superpowers/specs/`（面向实施计划），本目录面向功能语义。

`remote-workspace` 与 `keyboard-shortcuts` 的功能已随版本发布，但各自保留一个诚实的未勾任务（真机输入法矩阵、真实局域网时延），收敛前状态维持「草稿」，行为以代码与各自 `PRODUCT.md` 为准。

产品方向（定位、支柱、阶段路线与度量）见 [`docs/product-strategy.md`](../product-strategy.md)；它不定义行为，行为以本目录规格为准。

## 功能预算与日落

- 新增用户可见开关或改变开关默认值，必须在该规格 `PRODUCT.md` 的成功标准中写明可测量指标，并对应 `docs/product-strategy.md` 的四大支柱之一。
- 每个 minor 版本复核一次开关使用率（本地指标可用后）：连续两个版本无使用证据的实验开关，实现侧提出保留、改为默认关闭或移除的建议；默认值变更与移除先改规格与发布说明。
- 开关默认值与去留决定记录在对应版本的 `docs/superpowers/plans/` 计划「执行记录」中。

## 模板与校验

- 模板：`_template/PRODUCT.md`、`_template/TECH.md`、`_template/TASKS.md`、`_template/checklists/requirements.md`。
- 校验：`npm run check:specs`、`npm run test:specs`。
- 分析：`npm run analyze:specs`、`npm run test:analyze-specs`。
- 两项已接入 `scripts/presubmit.ps1`。

## 技能

- 澄清：`/spec-clarify <id>`
- 分析：`/spec-analyze [id]`
- 收敛：`/spec-converge <id>`

技能定义位于 `.claude/skills/`；司舵运行时的项目技能放在 `.agents/skills/`。
