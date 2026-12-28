# 长会话聊天渲染性能基线（2026-12-29，批次 16 / C4）

- 目的：在现有 UI 渲染栈（`ChatPane` / `MessageBubble` / `MarkdownMessage` / `ToolCallCard`）上建立可复跑的长会话性能基线，验证批 12 的 Markdown 块缓存与既有 `memo` 是否阻止旧消息重解析，并据实测决定是否对消息列表做窗口虚拟化。
- 结论：**暂缓全量窗口虚拟化**；实施一项低风险优化（`Composer` 记忆化 + `ChatPane` 稳定回调）使流式更新不再重渲染 `Composer`。默认测试集不受影响，基准用 `npm --prefix ui run test:perf` 单独运行。
- 原始数据：`docs/evaluation/long-session-baseline-2026-12-29.json`（与本文件同次测量）。

## 测量方法

- 基准文件：`ui/src/components/ChatPane.perf.test.tsx`；脚本：`ui/package.json` 的 `test:perf` = `vitest run --mode perf src/components/ChatPane.perf.test.tsx`。基准用 `describe.skipIf(import.meta.env.MODE !== "perf")` 门控，默认 `vitest run` 会跳过，不增加常规 CI 时间。
- 运行命令：

```powershell
npm --prefix ui run test:perf
# 可选覆盖：VITE_PERF_SIZES=200,1000,2000  VITE_PERF_REPEATS=3  VITE_PERF_STREAM_UPDATES=20
$env:VITE_PERF_SIZES='2000'; $env:VITE_PERF_REPEATS='3'; npm --prefix ui run test:perf
```

- 环境：Windows x64、Node v26.13.1、npm 11.20.0、vitest 5.1.2、jsdom 31.0.1、React 19.3.1、react-markdown 10.1.0；React 开发模式（`NODE_ENV=test`）。测量时机器同时运行批次 16 的其他检查，因此每组取 3 次重复的中位数，并保留每次原始值。
- 场景与夹具：
  - N = 200 / 1000 / 2000 条 `TranscriptItem`；按 `user` / `tool` / `assistant` 约各 1/3 循环生成，最后一条固定为 `assistant`，便于流式增长（实际条数见下表）。
  - `assistant` 消息固定 7 个顶层 Markdown 块：标题、段落、无序列表、引用、段落、`text` 围栏代码块、结尾段落（每块带 `[M<index>]` 标记，便于按消息统计解析次数）。围栏语言用 `text`，避免 Shiki 异步高亮进入同步计时。
  - `user` 为纯文本；`tool` 为完成的 `read_file` 卡片（折叠态）。`onSend` / `onCancel` 使用稳定引用，模拟 `App` 在流式期间不重渲染（FR-009）的真实 prop 稳定性。
  - 流式阶段：20 次更新，每次只替换最后一条 `assistant` item（旧 item 引用保持稳定，与 `appendText` 一致），向其文本末尾追加 `" 追加片段N"`，使尾部块增长；`streaming` 保持 `true`。
  - 追加阶段：再追加一条新的 `assistant` 消息（7 个块），模拟新消息进入列表。
  - 计数手段：`vi.mock("react-markdown")` 拦截每次 `ReactMarkdown` 调用（解析计数）；`MessageBubble` / `ToolCallCard` 用同语义 `React.memo` 包装器统计真实渲染次数；DOM 节点数为 `container.querySelectorAll("*").length` 与 `[data-testid="message-list"]` 子树节点数。
- 断言（结构性，不依赖墙钟阈值）：初始解析次数 = 所有助手消息块数之和；流式每次更新仅解析 1 个块（最后一个块）、仅最后一条气泡渲染、工具卡 0 次渲染、旧消息解析 0 次、旧消息 DOM 节点引用不变；追加新助手消息仅解析新消息的 7 个块、仅新气泡渲染；`Composer` 在流式与追加助手时不渲染，追加用户消息（history/lastMessage 变化）时渲染。回归测试 `ui/src/components/ChatPane.renderCount.test.tsx` 在默认测试集覆盖 Composer/旧气泡不重渲染（用轻量 stub 计数，不依赖 perf 模式）。

## 实测数字

### 基线（优化前，3 次中位数）

| items | user/assistant/tool | DOM 节点（容器 / 消息列表） | 首次挂载 ms | 流式平均 ms/次 | 流式最大 ms | 追加新助手消息 ms | 初始解析次数 / 期望块数 | 流式解析/次 | 流式气泡渲染 | 流式工具卡渲染 | 追加解析 / 新气泡 / 工具卡 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 200 | 67 / 67 / 66 | 3,494 / 3,474 | 265.63 | 3.41 | 7.25 | 6.12 | 469 / 469 | 1 | 20（仅 `assistant-199`） | 0 | 7 / 1 / 0 |
| 1000 | 333 / 334 / 333 | 17,371 / 17,351 | 979.26 | 7.52 | 14.47 | 8.39 | 2,338 / 2,338 | 1 | 20（仅 `assistant-999`） | 0 | 7 / 1 / 0 |
| 2000 | 667 / 667 / 666 | 34,694 / 34,674 | 1,868.60 | 14.78 | 27.35 | 15.17 | 4,669 / 4,669 | 1 | 20（仅 `assistant-1999`） | 0 | 7 / 1 / 0 |

### 优化后（`Composer` 记忆化 + `ChatPane` 稳定回调，3 次中位数）

| items | DOM 节点（容器 / 消息列表） | 首次挂载 ms | 流式平均 ms/次 | 流式最大 ms | 追加新助手消息 ms | 初始解析 / 流式解析 | 流式气泡渲染 / 工具卡 | 追加解析 / 新气泡 / 工具卡 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 200 | 3,494 / 3,474 | 250.82 | 2.57 | 5.28 | 5.58 | 469 / 1 每次 | 20 / 0 | 7 / 1 / 0 |
| 1000 | 17,371 / 17,351 | 912.04 | 7.29 | 13.99 | 10.48 | 2,338 / 1 每次 | 20 / 0 | 7 / 1 / 0 |
| 2000 | 34,694 / 34,674 | 1,734.59 | 11.27 | 20.60 | 11.18 | 4,669 / 1 每次 | 20 / 0 | 7 / 1 / 0 |

- 流式平均耗时前后对比：200 条 3.41 → 2.57 ms（-25%）；1000 条 7.52 → 7.29 ms（-3%，处于噪声内）；2000 条 14.78 → 11.27 ms（-24%）。挂载耗时的差异（如 2000 条 1868.6 → 1734.6 ms）主要来自同机并发负载波动，不作为优化收益。
- **测量噪声**：墙钟耗时受同机并行负载影响很大；同代码在较空闲时段复跑（优化后）得到 200 条挂载 158.60 ms / 流式均值 1.35 ms，1000 条 721.93 / 4.78 ms，2000 条 1357.71 / 10.26 ms（见 JSON 的 `afterComposerMemoQuietRerun`）；在负载尖峰时曾观测到 2000 条流式均值 27 ms。受控 A/B 尝试（临时回退 `Composer` memo 后立即复测）同样受到负载切换干扰，因此**不把具体百分比当作严格因果结论**；可稳定复现的是解析/渲染计数与 DOM 复用不变量，以及 `Composer` 由每次流式更新重渲染变为不重渲染（见回归测试）。
- 计数在所有重复中完全一致：流式 20 次更新每次恰好 1 次 Markdown 块解析（仅最后一个块），旧消息解析 0 次；流式气泡渲染 20 次（每次仅最后一条），工具卡 0 次；追加新助手消息解析 7 块、仅新气泡渲染；旧消息 DOM 节点（`assistant-2`）在全部更新后仍是同一节点引用。说明批 12 的块缓存与 `MessageBubble` / `ToolCallCard` 的 `memo` 已阻止旧消息重渲染/重解析。
- 3 次原始值（ms，优化后）：200 条挂载 375.98 / 250.82 / 198.16，流式均值 2.95 / 2.42 / 2.57；1000 条挂载 979.05 / 874.27 / 912.04，流式均值 8.49 / 6.72 / 7.29；2000 条挂载 1734.59 / 1666.19 / 1756.10，流式均值 12.00 / 10.91 / 11.27。优化前原始值见 JSON。

## 瓶颈结论

1. **首次渲染是线性成本，主要花在初始 Markdown 解析 + DOM 创建**：200 → 1000 → 2000 条，解析块数 469 → 2338 → 4669（约 10 倍），挂载 265 → 979 → 1869 ms（约 7 倍）；平均约 0.37–0.40 ms/块（含应用外壳、Composer 与 DOM 创建）。未见超线性/二次方退化。DOM 约 17.3 节点/条，2000 条约 3.47 万节点。
2. **流式追加的瓶颈不是 Markdown 解析，而是 O(N) 的列表协调**：无论 N 多大，每次追加只重新解析 1 个块（约 0.4 ms 量级），但整体 `rerender` 耗时随 N 增长（2000 条约 11 ms/次，优化前约 15 ms/次），说明剩余成本在 `ChatPane` 每次拿到新 `items` 后遍历映射 N 个子元素、React 对 N 个 memo 子节点做 props 比较，以及 `useDeferredValue` 的延迟渲染/面板等固定开销。`Composer` 原本每次流式更新都被重渲染（未 memo），优化后不再随之重渲染（结构性计数见回归测试；墙钟收益受同机负载影响，不单独量化）。
3. **旧消息保护已生效**：解析计数、气泡/工具卡渲染计数与 DOM 节点身份三项证据一致——旧消息没有被重解析或重渲染，批次 12 的块缓存工作正常。

## 是否虚拟化：决定与触发条件

**决定（2026-12-29 批次 16）：暂缓全量列表窗口虚拟化；保留现有全量渲染 + `memo` + Markdown 块缓存，并接受 `Composer` 记忆化这一低风险优化。**

理由：

- 基线呈线性而非二次方；2000 条流式更新在 jsdom/开发模式下约 11 ms/次，低于 16.7 ms 帧预算（但有压力）；200 条典型长会话约 2.6 ms/次，无感。没有出现需要靠窗口化才能解决的白屏/卡死级耗时。
- `memo` + 块缓存已把流式更新中的 Markdown 解析压到 1 块/次；虚拟化主要收益是降低初始 DOM 与 React 协调规模，但会引入高风险改造。
- 全量窗口虚拟化的风险清单：查找（Ctrl+F）的覆盖范围与"第 x / y 个"计数依赖遍历全部 `items` 并可 `querySelector('[data-item-id]')` + `scrollIntoView`；`SubagentPanel.onReveal` 通过全局 `document.querySelectorAll("[data-item-id]")` 查找；`TaskLedger`/`CompanionPanel` 依赖完整 `items` / `revision`；`ChatPane` 的自动滚底依赖 `scrollHeight`（虚拟化后高度估算会导致跳动）；工具卡展开/折叠、代码块换行、CopyButton 等局部状态在虚拟化回收 DOM 时会丢失；`MessageBubble` 的 `useDeferredValue` 流式尾部需要稳定的 key 与滚动锚定；测试大量使用 `getByText`/`getByRole` 在全列表查询。这些需要按行高测量、滚动锚定、查找索引映射与大量 e2e 回归，成本高且容易破坏既有行为。

**重新评估的触发条件**（满足任一条再启动，先轻后重）：

1. 真实浏览器/生产构建在目标 Windows 硬件上，N ≈ 1000 条时流式更新持续超过 16 ms/帧造成可感知掉帧，或 N ≈ 2000 条首次挂载超过 1 s 白屏；或用户反馈长时间会话滚动/输入卡顿，且真实 profile 定位到消息列表渲染。
2. 产品常态会话规模提升（例如常规 > 1000 条 items 成为主流程）。

届时优先顺序：① 用真实浏览器基准验证 `content-visibility: auto` + `contain-intrinsic-size`（注意滚动条高度跳动与查找跳转，需 e2e 验证）等 CSS 优化；② 再考虑保留全量 `items` 数据、只窗口化渲染层的方案，并保留查找/面板/自动滚动/工具卡展开的回归与 e2e；不建议直接引入第三方虚拟列表依赖（宪法要求的新依赖需另立复杂度记录）。

## 已做改动

- `ui/src/components/Composer.tsx`：导出改为 `memo(forwardRef(...))`，组件本身不改逻辑。props 未变时（流式 chunk 追加、新助手消息）跳过整棵 Composer 重渲染；`draft`、`history`、`lastMessage`、`streaming`、回调等变化时照常渲染。
- `ui/src/components/ChatPane.tsx`：用 `useCallback` 稳定传给 Composer 的 `send`（依赖 `onSend`）；`onDraftChange` 缺省值改用模块级稳定 noop，避免每次渲染新建函数使 `memo(Composer)` 失效。其余行为不变。
- `ui/src/components/ChatPane.perf.test.tsx`：新增可复跑基准（仅 `--mode perf` 运行；默认测试集跳过）；断言解析/渲染/DOM 复用不变量并输出 `PERF_ROW` JSON。
- `ui/src/components/ChatPane.renderCount.test.tsx`：新增默认测试集回归，断言流式更新仅重渲染最后一条气泡、不重渲染 Composer/旧气泡/工具卡；追加助手不重渲染 Composer；追加用户消息时 Composer 正常重渲染（memo 不会冻结过期 props）。
- `ui/package.json`：新增 `test:perf` 脚本；无新增依赖。
- 规格与记录：`docs/specs/m1-coding-experience/{PRODUCT,TECH}.md`、本文件、对应 JSON。

## 风险与边界

- jsdom 只测同步 React 渲染 + DOM 创建，**不含**布局、绘制、合成、滚动条与实际 GPU 帧时间，也不代表 Tauri WebView 的真实表现；结论是相对基线与趋势，不是桌面端绝对帧率承诺。
- 基准在 React 开发模式运行，且测量期间机器有其他批次测试并行；单次耗时波动约 ±20–30%，因此用 3 次中位数并保留原始值。计数类指标是确定性的。
- 夹具为合成内容：不含图片/远程图片、超长代码块、Shiki 异步高亮（用 `text` 围栏规避）、展开态工具卡/大 diff、思考过程、用量浮层、查找栏激活等路径；这些路径的耗时需另行测量。
- 只测首帧挂载、最后一条流式增长、追加一条新消息；不覆盖会话切换/重放加载、`useDeferredValue` 极端高频（每帧多次）合并场景、内存占用与 GC。
- `Composer` 记忆化依赖传入 props 的引用稳定（`ChatPane` 已稳定 `send` 与缺省 `onChange`；`onSend` 等来自 `App` 的回调在 `App` 不随 items 重渲染的前提下稳定）。若未来父组件每帧重建回调，`memo` 会自然失效并回退到原有渲染行为，不会产生错误结果。
- 如果后续启动虚拟化，必须补真实浏览器基准与查找/自动滚动/工具卡展开的 e2e；当前不做。
