# M1 编码体验 — Tech

- 关联 `PRODUCT.md`：`docs/specs/m1-coding-experience/PRODUCT.md`

## 现状代码

- `apps/desktop/src-tauri/src/workspace.rs`：`resolve_within`、`list_dir`、`read_text_file` 与四个工作区命令；路径规范化与工作区内校验。
- `apps/desktop/src-tauri/src/main.rs`：注册工作区命令。
- `ui/src/workspace.ts`：工作区路径的本地持久化与展示。
- `ui/src/state/store.ts`：`workspace` 状态、`setWorkspace` 与会话作用域。
- `ui/src/diff/lines.ts`：基于最长公共子序列的行差，含截断标记。
- `ui/src/acp/transcript.ts`：工具项的 `diffs` 收集。
- `ui/src/components/WorkspaceTree.tsx`：懒加载项目树。
- `ui/src/components/FilePreview.tsx`、`DiffView.tsx`、`ConnectionBanner.tsx`、`PermissionDialog.tsx`：预览、diff、断线横幅与审批详情。
- 当前工具栏工作区入口对应 `ui/src/components/WorkspaceChip.tsx`。

## 方案要点

### 2026-12-28 批次 9（NFR-004 模态框焦点陷阱）

- 新增共享 `ui/src/useFocusTrap.ts`：在 document 上以捕获阶段监听 `keydown`（只处理属于本对话框或焦点已落到 body 的 Tab），Tab 在最后一个可聚焦元素回绕到第一个、Shift+Tab 在第一个回绕到最后一个，焦点在对话框外时拉回第一个（无可聚焦元素时聚焦对话框容器），不改初始聚焦与关闭恢复。
- 在所有 `aria-modal="true"` 的模态框挂载该 hook；单测覆盖 hook 与代表性模态框；既有 Escape/焦点测试保持通过。

### 2026-12-28 批次 12（FR-010 Markdown 块级缓存）

- `ui/src/components/MarkdownMessage.tsx`：新增 `splitMarkdownBlocks(text)`（识别围栏代码块/列表/表格/引用/标题，空白处分块但不拆连续块）；`MarkdownMessage` 按块渲染 `memo(MarkdownBlock)`（每块 `<ReactMarkdown>` 独立 memo，key 用块索引+文本或稳定 key），尾部传入的 `text` 同样按块渲染；`MessageBubble` 的 `split.stable`/`tail` 用法保持。
- 测试：`ui/src/components/MarkdownMessage.test.tsx` 增加块切分稳定性、围栏代码块/列表/表格/引用等价性与 DOM 节点复用断言。

### 2026-12-28 批次 14（FR-011 运行时服务抽取）

- `ui/src/state/runtime/`：新增 `connectionPool.ts`（`ConnectionPool`：`connections`/`connectingByBackend`/`bootstrap`/`closedSignal`/`connectEpoch`/丢弃与 flusher、`ensureActive`/`ensureFor`/`discard`/`connectWithRetry`）、`turnRuntime.ts`（`TurnRuntime`：回合代际/活跃运行/运行集合/排队 steer/失败集合与 `syncRunning`）、`sessionLoader.ts`（`SessionLoader`：会话列表加载、打开中登记、重放捕获与恢复加载集合）、`reconnect.ts`（`ReconnectController`：重连定时与尝试、后端重启与中断标记、重连作用域读取）；`store.ts` 的 `createState` 创建并委托这四个服务，保持对外状态与动作不变。
- 测试：各服务单测（连接池/回合/会话加载/重连），既有 store 行为测试不改断言。

### 2026-12-29 批次 16（C4 长会话性能基线与虚拟化决策）

- `ui/src/components/ChatPane.perf.test.tsx`：可复跑长会话基准（仅 `vitest run --mode perf` 运行，默认全量跳过；`npm --prefix ui run test:perf`）。夹具 N=200/1000/2000（user/tool/assistant 约各 1/3，助手消息 7 个 Markdown 块），测首次挂载、20 次末条助手流式追加、追加新助手消息的耗时与 DOM 节点数，并计数 `ReactMarkdown` 解析与 `MessageBubble`/`ToolCallCard` 渲染次数（每组 3 次中位数，输出 `PERF_ROW`）。
- 基线结论：挂载与流式耗时随 N 线性；流式每次仅 1 个块重解析、仅末条气泡渲染、工具卡 0 渲染、旧消息 DOM 节点复用（批 12 块缓存与既有 memo 生效）。实测数字、"暂缓全量窗口虚拟化"的决定、风险与触发条件见 `docs/evaluation/long-session-baseline-2026-12-29.md`。
- 低风险优化：`ui/src/components/Composer.tsx` 导出改为 `memo(forwardRef(...))`；`ui/src/components/ChatPane.tsx` 用 `useCallback` 稳定 `send`、缺省 `onChange` 改用模块级 noop，使流式 `items` 更新不再重渲染 Composer（同机并发负载下 2000 条流式均值 14.78→11.27 ms，3 次中位数；较空闲复跑同代码为 10.26 ms，绝对值受负载影响大，详见评估文档）。
- 回归：`ui/src/components/ChatPane.renderCount.test.tsx` 断言流式/追加助手不重渲染 Composer 与旧气泡、追加用户消息时 Composer 正常重渲染；`MarkdownMessage.test.tsx` 既有块缓存断言保持不变。
- 未做：消息列表窗口虚拟化（非必要且风险高，触发条件见评估文档）；未新增依赖或源码目录。

### 2026-12-28 批次 4（FR-009）

- `ui/src/App.tsx`：移除 `useAppStore((state) => state.items)` 订阅；续接/接力预览在命令回调执行时读取 `useAppStore.getState().items`；传给 `SessionList` 的回调通过 ref 保持引用稳定（或等效的稳定回调包装）。
- `ui/src/components/SessionList.tsx`：导出 `memo(SessionList)` 隔离父组件无关重渲染。
- 测试：render-count 回归测试断言追加 `items` 不触发 App 重渲染、同一 props 下 `SessionList` 不重渲染、命令拿到最新 items。

- 所有路径先 canonicalize 根目录，再拒绝 `..` 与绝对路径，拼接后再次 canonicalize 并用组件级前缀判断仍在根内（FR-005）。
- 目录列表跳过符号链接条目，限制 500 条并按目录优先排序（NFR-001）。
- 文件读取先检查大小再按 UTF-8 解码，失败返回可读错误（FR-003、NFR-002）。
- 行差用二维动态规划，相同行合并，新旧行号分别递增；超过 2000 行置截断标记（FR-004、NFR-002）。
- transcript 把 `type: "diff"` 内容块收集为结构化 diff，不再拼成文本（FR-004）。
- 工作区切换在生成中直接返回；成功时清空会话相关状态并按新目录刷新列表（FR-001）。
- 未选方案：客户端直接读写磁盘；这会把路径校验分散到界面层，无法统一保证工作区约束。

### 2026-12-29 工具卡动作图标与语义色（FR-012）

- `ui/src/toolTitle.ts`：导出 `ToolAction` 类型与 `toolActionOf(source)`（复用既有 `actionFor` 判定口径，`localizedToolTitle` 行为不变）；动作来源仍是工具名（去前缀小写）→ ACP `toolKind` 的既有顺序。
- 新增 `ui/src/components/ToolActionIcon.tsx`：一张「动作 → 图标 + 语义 class + tooltip 文案键」的映射表（读取 `FileText`/`text-info`、编辑 `Pencil`/`text-warning`、写入 `FilePlus`/`text-success`、删除 `Trash2`/`text-destructive`、移动 `ArrowRightLeft`/`text-muted-foreground`、列出 `FolderOpen`/`text-muted-foreground`、搜索 `Search`/`text-info`、执行 `Terminal`/`text-info`、访问 `Globe`/`text-info`、思考 `Atom`/`text-primary`、切换模式 `Repeat`/`text-muted-foreground`）；组件接收动作，未知动作返回 `null`。
- `ui/src/components/ToolCallCard.tsx`：摘要行标题前插入 `<ToolActionIcon action={toolActionOf(...)} />`；图标 `aria-hidden`（装饰性），tooltip 走 `t()`，标题文字仍是唯一语义载体；工具卡标题本地化开关关闭时图标照常显示。
- 颜色只用主题语义令牌（`text-info` / `text-success` / `text-warning` / `text-destructive` / `text-primary` / `text-muted-foreground`），不写死 hex、不新增主题令牌；明暗模式与调色板由 `styles.css` 的 `--info/--success/--warning/--destructive` 统一供给，暖色系调色板只覆盖 `--primary/--destructive` 等，语义色仍走根值。
- `ui/src/i18n.ts`：补 `写入` / `列出` 两条 EN 对照（其余动作文案沿用既有键）。
- 测试：`ui/src/toolTitle.test.ts`（动作判定：工具名优先、`toolKind` 兜底、未知返回 `undefined`）、`ui/src/components/ToolActionIcon.test.tsx`（11 个动作的图标与语义 class、tooltip 中英文、未知动作不渲染）、`ui/src/components/ToolCallCard.test.tsx`（卡片带图标 / 未知工具不带图标）。
- 未选方案：新增紫色等主题令牌以复刻参考截图的紫色原子图标——那要改主题模型与导入校验，收益不抵成本，思考类改用主题主色。

## 宪法检查

- [x] I. 规格先行：工作区、项目树、预览、diff 与审批详情已写入 PRODUCT。
- [x] II. 验证门禁：Rust 内联测试与组件测试覆盖路径穿越、截断与断线。
- [x] III. 安全边界：路径限制在工作区内，拒绝穿越与符号链接逃逸。
- [x] IV. 补丁与依赖：无新增依赖，无 goose 补丁。
- [x] V. 许可证与来源：未复制外部源码。
- [x] VI. 界面与文案：新增文案走 `t()`，中英文成对。
- [x] VII. 简单优先与可回滚：复用现有组件；移除文件标签与 diff 渲染即可回退。
- [x] VI-2（FR-012）：动作图标复用既有 `toolTitle` 判定与 `lucide-react`，不新增依赖与主题令牌，tooltip 走 `t()`。

**结论**：无违反。

## 风险

- Windows junction 与符号链接的行为需要真机验证。
- 行差在超大文件上耗时，必须靠行数上限兜底。
- 工作区切换与流式回合的竞态要由禁用规则兜住。
- 语义色在不同调色板下的对比度依赖主题令牌本身；新增颜色必须只用既有语义令牌，不允许引入写死色值。

## 测试

- `workspace.rs` 内联测试：排序、截断、路径拒绝、UTF-8 错误（FR-003、FR-005、NFR-001）。
- `ui/src/workspace.test.ts`、`state/workspace.test.ts`：持久化、会话按工作区创建与切换（FR-001）。
- `ui/src/components/WorkspaceTree.test.tsx`：懒加载与重试（FR-002）。
- `ui/src/diff/lines.test.ts`、`acp/transcript.test.ts`、`DiffView.test.tsx`、`FilePreview.test.tsx`：行差、diff 收集与渲染（FR-004、NFR-002）。
- `PermissionDialog.test.tsx`、`ConnectionBanner.test.tsx`：审批详情与断线横幅（FR-006、FR-007）。
- `ui/e2e/m1.spec.ts`：diff 路径与工作区栏（SC-001）。
- `ui/src/toolTitle.test.ts`、`ui/src/components/ToolActionIcon.test.tsx`、`ui/src/components/ToolCallCard.test.tsx`：动作判定、图标与语义色映射、未知动作无图标（FR-012、AC-017）。
- e2e 现状（2026-12-29 实测，非本次改动引入）：`npm --prefix ui run test:e2e` 在本机为 **44 passed / 19 failed**；失败集中在命令面板、设置、主题导入、外部后端与 multi-backend 规格，页面出现「Method not found」横幅（e2e 的 `desktop-ipc.ts` mock 未实现应用当前调用的方法），与工具卡渲染无关。A/B 证据：在干净 worktree 上检出本次改动之前的提交 `7e788d89` 复跑，全量 e2e 同为 **44 passed / 19 failed**；把 `ToolCallCard.tsx` 单独回退到改动前版本后重跑同批失败用例，失败形态完全一致。结论：这批 e2e 失败是 main 上的既有回归（最后一次全绿记录见 `docs/audit/remediation-ledger-2026-12-28.md` 批次 17 的 e2e 62 passed），本次 FR-012 改动未新增任何 e2e 回归；该既有回归不在本规格范围内，需另开条目处理。

## 回滚

- 移除文件标签与预览面板即可回到仅会话列表。
- diff 渲染可退回纯文本输出；不影响聊天主流程。
- 工作区选择可退回 bootstrap 默认目录。
- 工具卡动作图标：移除 `ToolCallCard` 摘要行里的 `<ToolActionIcon ... />` 一行即可回到纯文字标题，不影响其它渲染。

## 复杂度跟踪

为把 5,000+ 行 store.ts 中的运行时状态从 UI 动作闭包里分离，新增 ui/src/state/runtime/ 下四个服务类（ConnectionPool、TurnRuntime、SessionLoader、ReconnectController），让连接生命周期、回合代际、会话加载与重连调度可独立单测、状态归属清晰。更简单的做法（继续留在 createState 闭包里 / 引入事件总线 / 注入几十个逐项回调）已验证不可取：闭包导致测试只能整店启动且改动易回归，事件总线会改变现有消息时序，逐项回调把耦合原样搬到接口上。因此采用服务类各持自有状态、以较小 host 接口接收外部动作。

2026-12-29 批次 16 仅新增测试文件、`docs/evaluation/` 记录与 `ui/package.json` 的 `test:perf` 脚本（无新依赖、无新源码目录），并给既有 `Composer` 外包一层 `memo`、给 `ChatPane` 的 `send`/缺省 `onChange` 稳定引用；未引入虚拟列表或其他新抽象。更重的方案（全量窗口虚拟化）已按基线暂缓，因其会波及查找/滚动/工具卡展开且当前实测为线性、memo 已阻止旧消息重解析；触发条件记录在 `docs/evaluation/long-session-baseline-2026-12-29.md`。基准以 `--mode perf` 单独运行，不进入默认测试集。

2026-12-29 的工具卡动作图标（FR-012）只新增一个映射表组件与一次调用点接入，无新依赖、无新主题令牌、无新抽象层；没有做「用户可自定义图标/颜色映射」，因为没有用户可见需求支撑这类配置项（宪法 VII）。

2027-01-02 依赖升级批次：UI 侧五个既有开发依赖上调补丁/次版本——`vite` 8.4.1→8.4.6、`jsdom` 31.0.1→31.3.0、`shiki` 4.6.1→4.8.2、`lucide-react` 1.87.0→1.96.0、`@playwright/test` 1.65.2→1.66.1。全部是既有依赖的版本推进，没有新增任何依赖项，也没有新增源码目录或抽象层；`ui/package-lock.json` 只在这五个包及其传递依赖上变动。理由是跟随上游修复（vite 与 jsdom 的解析器/打包器缺陷修复、shiki 的语法高亮回归修复），而不是引入新能力。

被拒的更简单方案是钉住旧版本以规避升级带来的行为漂移：代价是测试与打包链继续携带已知缺陷，且 `lucide-react` 跨 9 个次版本后图标集与组件 API 的漂移会持续累积成后续升级的更大风险。折中方案是逐项评估后再决定升级其中一部分，被拒是因为这五个包的改动都落在同一条工具链上（vite 打包、jsdom 承载单测、shiki 供 Markdown 高亮、lucide-react 供图标、playwright 承载 e2e），分批升级反而让中间态的构建与测试组合更难复现。

用户可见行为无变化：图标集未新增或移除组件（`ui/src/components/ToolActionIcon.tsx` 与 `toolTitle` 映射表未改），Markdown 渲染仍由 shiki 提供，单测与 e2e 的运行口径不变；由 `npm --prefix ui test -- --run` 与 `npm --prefix ui run build` 覆盖。
