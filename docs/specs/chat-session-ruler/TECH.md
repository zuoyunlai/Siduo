# 会话位置刻度条 — Tech

- 关联 `PRODUCT.md`：`docs/specs/chat-session-ruler/PRODUCT.md`

## 现状代码

- `ui/src/components/ChatPane.tsx`：聊天主栏根节点是 `flex flex-col`；消息列表是 `div[data-testid="message-list"]`（`ref={listRef}`，`app-scroll overflow-y-auto`），其内层是 `div.mx-auto.flex.flex-col.gap-4.p-5` 承载 items；已有 `handleScroll`（算 `pinned`）、`scrollToBottom`、Ctrl+F 查找条与「回到底部」按钮。
- `ui/src/components/MessageBubble.tsx` / `ToolCallCard.tsx` / `PlanCard.tsx`：消息根元素带 `data-item-id`（定位锚点）；本轮为它们补 `data-item-kind`（`user` / `assistant` / `tool` / `plan` / `thought` / `error` / `notice`），供刻度区分用户消息与悬停摘要取类型标签。
- `ui/src/styles.css`：`--border` / `--muted-foreground` / `--primary` / `--popover` 等主题令牌经 `@theme inline` 暴露为 `text-*` / `bg-*` 类，明暗与调色板自动适配。
- `ui/src/components/ChatPane.perf.test.tsx`：长会话基线（默认跳过，`npm --prefix ui run test:perf`），记录 DOM 节点数与挂载/流式耗时（`PERF_ROW`）。

## 方案要点

### 组件与接线

- 新增 `ui/src/components/SessionRuler.tsx`（`memo` 包裹），props：`listRef`（滚动容器）、`contentRef`（items 容器）、`measureKey`（`items.length` + 首条消息 id 拼成，换会话必变）。
- `ChatPane.tsx`：给内层 items 容器加 `contentRef`；在消息列表的 `relative` 容器内渲染 `<SessionRuler listRef={listRef} contentRef={contentRef} measureKey={...} />`，组件自身 `absolute inset-y-0 left-0 w-4` 覆盖在左侧留白（正文自带 `p-5` = 20px，刻度条 16px 不遮正文）。

### 刻度构造（等距，不读消息几何）

- 触发时机：仅在 `measureKey` 变化（消息条数或首条 id 变化）与窗口 `resize` 时重算；滚动与流式 chunk 不重算（NFR-003）。
- 刻度集合：遍历 `contentRef.current.children`，取带 `data-item-id` 的元素，**跳过 `data-item-kind` 为 `thought` / `tool` 的项**（执行过程不出刻度）。
- 刻度数量：刻度簇跨度 `clamp(列表可视高度 * 0.22, 120px, 320px)`，节距固定 9px，根数 = `min(floor(跨度 / 9) + 1, 有刻度的消息条数, 150)`；刻度**等距**排布并**垂直居中**：`pct = ((可视高度 - (n - 1) * 9) / 2 + index * 9) / 可视高度 * 100`（用户 2026-12-29 明确「刻度间距改小，上下不必顶到头，收拢在中间，上下居中」）。
- 刻度指向：第 `index` 根刻度指向 `round(index * (消息数 - 1) / (tickCount - 1))` 条消息，悬停与点击都用这条映射。
- **不读任何消息的高度或 `offsetTop`**：刻度等距是产品要求（用户 2026-12-29 明确「刻度间距相等即可，不必要按实际拉大距离」），同时也让长会话不必为每条消息付一次布局读取。
- 流式漂移：不再存在（刻度位置只依赖条数与列高，不依赖内容高度）。

### 刻度、定位刻度与摘要

- 刻度是 10px 高的透明按钮（悬停命中区），可见线条用 `background-image: linear-gradient(currentColor, currentColor)` + `background-size: 100% 1px` 居中画出：一个节点一条刻度，避免伪元素/额外子节点。
- **思考过程与工具执行不产生刻度**（`data-item-kind` 为 `thought` / `tool` 的项在测量时跳过），刻度只表达对话结构。
- 悬停时该刻度加长（12px → 22px，内联宽度 + 过渡），既给指针一个明确的目标，也标出「正在看哪一条」。
- 定位刻度：一根更亮更长（`w-5`、`bg-foreground/80`）的刻度，落在当前所在的那根刻度上；位置按滚动比例换算成刻度下标后写 `style.top`，**没有拖拽、没有 `role="scrollbar"`**（FR-003 / 非目标）。
- 悬停摘要：`mouseenter` 时才按 `data-item-id` 找到对应消息元素读 `textContent`（`replace(/\s+/g, " ").trim().slice(0, 90)`），在刻度右侧显示浮层：类型标签 + 「第 N / M 条」+ 摘要（NFR-005）；`mouseleave` 关闭。浮层宽度用内联 `width: max-content; max-width: 320px`——刻度条容器只有 16px 宽，浮层若用 Tailwind 任意值类会被压成竖排（构建产物里也没有这些任意值类）。
- 键盘：刻度条容器 `role="group"` + `aria-label` + `tabIndex=0`，`↑/↓`（及 `←/→`）在相邻刻度间跳转、`Home/End` 到首尾；容器内有一个 `sr-only` + `aria-live="polite"` 的朗读区播报当前序号（FR-006）。
- 出现条件：`scrollHeight > clientHeight + 4` 才渲染；否则整个刻度条不出现（FR-001）。

### 文案

- `ui/src/i18n.ts` 新增 `会话位置`、`第 {current} / {total} 条`、`你的消息`、`助手回复`、`工具调用`、`错误消息`、`消息`（中英成对；`执行计划` / `思考过程` 复用既有键）。

## 宪法检查

- [x] I. 规格先行：新建 `docs/specs/chat-session-ruler/PRODUCT.md` 与本文件后再实现；中途按用户反馈把「可拖动滑动条」改成「刻度 + 定位标记 + 悬停摘要」时，先改规格再改实现。
- [x] II. 验证门禁：新增 `SessionRuler.test.tsx` 覆盖行为；实现后跑 `npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`，并跑 `test:perf` 记录 N=2000 的节点与耗时。
- [x] III. 安全边界：纯展示控件，不读写会话数据、不发请求、不触碰路径与密钥。
- [x] IV. 补丁与依赖：无新增运行时依赖，无 goose 补丁。
- [x] V. 许可证与来源：未复制外部源码。
- [x] VI. 界面与文案：新增文案走 `t()` 并中英成对；刻度条可聚焦、可键盘操作，有无障碍名称与朗读区。
- [x] VII. 简单优先与可回滚：一个新组件 + 一处接线 + 三处 `data-item-kind` 属性；删除即回退；未做 minimap、canvas、时间轴、设置项与可拖动滑块。

**结论**：无违反。

## 风险

- 绝对定位的刻度条在极窄窗口下可能压到正文左缘（正文左内边距 20px，刻度条 16px，留 4px 余量）；窄窗口下正文左缘仍有可读空间，若实测不够再收窄为 12px。
- 窗口缩放、主题切换（字号/行高变化）会改变消息高度：靠 `resize` 监听重测；主题切换不触发 resize，行高变化造成的刻度偏移在下次 resize 或切会话时纠正（可接受近似）。
- 悬停摘要读取的是消息元素的完整 `textContent`（工具卡可能含大段输出），单次读取成本可接受但不是零；已用「只在悬停时读、只读一条、截断到 90 字」限制（NFR-005）。
- 长会话抽样后部分消息没有刻度：抽样刻度仍可点击定位，精确文本定位由既有 Ctrl+F 查找条承担，二者互补。

## 测试

- `ui/src/components/SessionRuler.test.tsx`：不可滚动时不渲染（AC-001）；刻度与有刻度的消息一一对应、用户刻度样式不同、思考/工具项无刻度、抽样上限与节点预算（AC-002）；滚动后定位标记比例正确且零重渲染（Profiler）（AC-003）；点刻度触发 `scrollIntoView`（AC-004）；悬停后刻度变长且出现类型 + 序号 + 摘要浮层、移开恢复（AC-005）；键盘 ↑/↓/Home/End 跳转与朗读区文本（AC-006）；切换会话后刻度重新对齐（AC-007）。
- `npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`：全绿（AC-008）。
- `npm --prefix ui run test:perf`：复跑 N=2000 无新增失败；该夹具跑在 jsdom（无布局引擎，`scrollHeight`/`clientHeight` 恒为 0），刻度条在其中不渲染，因此 PERF_ROW 的 `domNodes` 与「不挂刻度条」完全一致（3956 / 19702 / 39356，两次 A/B 实测相同）；真实浏览器的刻度节点数由「刻度簇跨度 / 9px 节距」与 ≤153 的单测断言兜底（SC-001、SC-004）。

## 回滚

- 删除 `ui/src/components/SessionRuler.tsx` 与 `ui/src/components/SessionRuler.test.tsx`，去掉 `ChatPane.tsx` 里的 `<SessionRuler ... />` 与 `contentRef` 接线即可；`data-item-kind` 属性留着也无副作用（非破坏性增量）。无数据迁移、无配置项需要还原。

## 复杂度跟踪

- 刻度上限 150 而非「每条消息一个刻度」：长会话 N=2000 时逐条渲染会给已偏重的 DOM 再加 2000 个节点（NFR-002、SC-001）；等距抽样保留整体结构感，用户要精确定位时用既有 Ctrl+F 查找条。
- 定位标记直接写 DOM 样式而不是走 React state：滚动事件每帧都可能触发，走 state 会把整棵聊天列表拖进重渲染（NFR-003、SC-002），与 `m1-coding-experience` NFR-005 的长会话纪律一致。
- 不做可拖动滑块：左侧已有系统滚动条，再加一条能拖的滑块是重复控件，且会把「刻度」这条视觉语言变成两条控件叠加；当前定位用一根主色短横线表达。
- 悬停摘要不做预览浮层（消息卡片预览）：预览要渲染消息内容，成本与复杂度都上一个量级，先用「类型 + 序号 + 截断摘要」满足「简要信息」。
- 不引入 canvas 画刻度：canvas 需要额外的 DPR 处理与主题色读取，150 个上限下 DOM 方案足够。
