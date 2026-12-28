# ACP 流式更新保真 — Tech

- 关联 `PRODUCT.md`：`docs/specs/acp-transcript-fidelity/PRODUCT.md`

## 现状代码

- `ui/src/acp/transcript.ts:711-781` 的 `applyUpdate` 只处理 `user_message_chunk`、`agent_message_chunk`、`agent_thought_chunk`、`tool_call`、`tool_call_update`；default 分支直接返回原数组，`plan`/`plan_update`/`plan_removed`/`usage_update`/`notice` 等全部丢弃。
- `ui/src/acp/transcript.ts:54-95` 的 `TranscriptItem` 联合只有 `user/assistant/thought/tool/error/notice`；`appendText`（:260-304）已有 last-index O(1) 快路径。
- `ui/src/state/connectionNotifications.ts:124-386` 的 `conn.onSessionUpdate` 是唯一通知消费点：文本 chunk 逐条 `set`/写 snapshot；`usage_update` 分支（:369-377）只写 `{used,size}`，丢弃 `cost`。
- `ui/src/state/store.ts:209-212` 的 `Usage = { used; size }`；`ui/src/components/StatusBar.tsx:82-86` 用量文本只显示 used/size（旁边的成本文本来自 goose `message_usage` 私有通道的 `usageBySession`）。
- `ui/src/state/connectionNotifications.ts` 按 `runtimeKey`（`backendId:sessionId`）分桶捕获/快照；审批与 elicitation 已按后端路由。
- `ui/src/acp/transcript.ts:245-258` `gooseMessageMeta` 读 `_meta.goose`；SDK 版本 `@agentclientprotocol/sdk 2.16.1`，v1 unstable schema 含 `Plan`、`PlanUpdate`、`PlanRemoved`、`UsageUpdate.cost`（`ui/node_modules/.../v1/unstable/schema/types.gen.d.ts:3531-3546,3709-3834,4185-4210,3975-3984`）。

## 方案要点

### 2026-12-28 批次 9（FR-010 保留缓存生命周期）

- `ui/src/state/protocolUpdateRetention.ts`：`MAX_RETAINED_SESSIONS = 32` LRU（写入刷新会话顺序，超限淘汰最旧）；新增 `clearRetainedUpdatesForBackend(backendId)`（前缀 `<backendId>:`）。`store.ts` 的 `handleClosedConnection`/`resetBackend` 调后端清理、`deleteSession` 与 `sideChat.ts` 关闭/过期 fork 调会话键清理。测试：protocolUpdateRetention 新增 LRU/前缀清理用例。

### 2026-12-28 批次 4（FR-009）

- `ui/src/state/connectionNotifications.ts`：`KNOWN_SESSION_UPDATES` 与 `OPEN_REPLAY_LIVE_UPDATES` 加入 `current_mode_update`；`processNotificationNow` 在活动后端的当前会话上把 `currentModeId` 写入 `state.modes`（保留 `availableModes`）；`session_info_update` 在原有 goose `activeRunId`/`queuedSteer` 处理后，把 `title`/`updatedAt` 同步到 `state.sessions` 对应条目。
- `ui/src/acp/transcript.ts`：`applyUpdate` 显式把 `current_mode_update`/`session_info_update` 作为实时更新处理并返回原 `items`（不追加 transcript item）。
- 测试：`connectionNotifications.test.ts` / `store.test.ts` 覆盖当前/后台会话的 mode 更新、标题与更新时间同步、`title:null` 清除、`applyUpdate` 不追加 item。

### 1. plan 消费（FR-001、FR-002）

- `TranscriptItem` 增加 `plan` 变体：
  `{ kind: "plan"; id: string; planId?: string; entries: PlanEntryItem[]; markdown?: string; path?: string }`，
  `PlanEntryItem = { content: string; status: "pending" | "in_progress" | "completed"; priority: "high" | "medium" | "low" }`（未知值归一为默认：status→pending，priority→medium）。
- `applyUpdate`：
  - `plan`：以 `entries` 全量替换「无 planId」的清单项；已存在则原地替换（保位置），否则追加到末尾。
  - `plan_update`：按 `planId` 查找已有 plan item；`items` 型替换 entries 并清空 markdown；`markdown` 型写入 markdown（content）与 path 并清空 entries；同 id 变更类型同样整体替换。未找到则追加。
  - `plan_removed`：按 `planId` 移除；未知 id 不改变 items（返回原数组）。
- 空 `entries` 的清单型 plan 隐藏：`entries.length === 0 && markdown === undefined` 时不新增；已有则移除（符合 AC-002「不渲染」）。保留空 plan 占位会在 UI 出现空卡片，故直接删。
- `transcriptText` 对 `plan` 返回 markdown 内容或按行拼接的清单文本（供复制/搜索等消费方）；`interruptedMarker`/`turnWithoutTextReply` 忽略 plan。
- UI：`ui/src/components/PlanCard.tsx` 渲染清单（状态图标/标签、优先级标签，走 `t()`）与 Markdown 文本；接入 `MessageBubble`（`item.kind === "plan"` 分支）。新增 i18n 文案中英成对。
- 渲染入口：`MessageBubble` 是当前对话 item 的统一渲染点（notice/error/thought 都在此处分支）；导出 HTML（`exportHtml.tsx`）不渲染 plan（非目标）。

### 2. 未知更新有界保留（FR-003）

- 新增模块 `ui/src/state/protocolUpdateRetention.ts`（不依赖 React/store）：
  `retainUnknownUpdate(sessionKey, update)` 用 `Map<sessionKey, Map<kind, { update; receivedAt }>>`，每种 kind 覆盖旧值，超过 64 种时淘汰最旧（Map 插入序）；导出 `getRetainedUpdates(sessionKey)` 供诊断/测试；导出 `clearRetainedUpdates(sessionKey?)` 供测试/诊断显式清理（生产路径不随连接关闭自动清除，每会话上限 64 类）。
- `connectionNotifications.ts` 内 `processNotification` 收到 `sessionUpdate` 不在已知处理集合时调用 `retainUnknownUpdate`，不进入 `items`。
- 已知但未消费的类型（如 `notice`、`available_commands_update` 等）仍按现有路径处理，不算 unknown；「未知」= 本处理器与 `applyUpdate` 都不认识的 `sessionUpdate` 字符串。
- 不持久化、不进导出。

### 3. per-session chunk 批合并（FR-004）

- 在 `registerConnectionNotifications` 内实现 `PerSessionChunkBatcher`：
  - 键：`notificationKey = sessionKey(notification.sessionId)` 即 `runtimeKey`（`backendId:sessionId`），跨后端不串。
  - 只对 `user_message_chunk` / `agent_message_chunk` / `agent_thought_chunk` 且非捕获态（`openReplayCaptures`/`replayCaptures` 不含该 key）生效。
  - Leading edge：该会话无活动窗口且缓冲为空时，当前块立即走原处理逻辑，并开启 16ms 窗口（`BATCH_WINDOW_MS = 16`）。
  - 窗口内的文本块先入队；相邻同 `sessionUpdate` 且同 `messageId`、两者均无 `_meta`、`content` 为纯 `{type:"text",text}` 时合并为一个块（拼接 text）；否则入队为独立块。
  - 非文本事件：先 `flushSession(key)`（按序调用原处理逻辑），再处理当前事件。
  - 定时器到点：`flushSession(key)`，清 timer。
  - 冲刷时重新执行原处理逻辑（重新判断 currentId/sideChat/快照路由），因此窗口期间切换会话不会把旧会话文本写进新会话视图（走快照/丢弃）。
  - 冲刷/清理：连接关闭（store 在 `conn.onClosed` 顶部调用返回的 flush，再走原断连流程）、丢弃连接（`discardConnection`/`softReconnectAfterRestart`/`stopBackendRuntime` 前调用）、以及 `isCurrentConnection` 变 false 时直接丢弃缓冲。
- `registerConnectionNotifications` 返回 `{ flush(): void }`；store 用 `connectionFlushers = new WeakMap<AcpConnection, () => void>()` 记录，并在上述位置调用。
- 不改变 `applyUpdate` 的纯函数语义；测试可用 `vi.useFakeTimers()` 或真实 `setTimeout(20)`。

### 4. usage_update cost（FR-005）

- `store.ts` `Usage` 增加 `cost?: { amount: number; currency: string } | null`。
- `connectionNotifications.ts` `usage_update` 分支：写 `used`/`size`，若 `update.cost` 存在且 `amount`/`currency` 合法则写 cost；缺失则保留当前 `state.usage?.cost`（注意不可用闭包里的旧 state 覆盖其他字段；用 `set((state)=>({usage:{used, size, cost: update.cost ? ... : state.usage?.cost ?? null}}))`）。
- `StatusBar.tsx` 用量文本追加成本显示（如 `· 1.25 USD`）；复制用量也包含；纯数据无新增 i18n key（如需格式化标签走 `t()`）。
- goose 私有 `message_usage` 的 `usageBySession` 逻辑不动。

### 5. 命名纪律（FR-006）

- FR-006 是流程约束：本次不新增私有扩展方法；TECH 记录新扩展命名以 `_siduo/` 开头、`_meta.siduo.*` 放置。

### 6. notice live 通道（FR-007）

- `KNOWN_SESSION_UPDATES` 纳入 `notice`；`OPEN_REPLAY_LIVE_UPDATES` 纳入 `notice`（回放预览捕获不吞掉 live notice）。
- `connectionNotifications.ts` 的 `processNotificationNow` 在未知类型判定后处理 notice：仅 `isActiveBackend() && notification.sessionId === get().currentId` 时写 `state.notice`（`title`；`description` 存在时 `title：description`）；空白标题/描述忽略；不写 items、不写快照/回放捕获/导出；后台会话或非活动后端的 notice 静默忽略；`severity` 仅作提示，横幅样式保持不变。
- 本地错误事件（如连接断开写入 items 的 error/文字）保持既有会话内容通道；协议 notice 走 live 横幅，两条通道互不混用。

### 7. raw 原始协议保留（FR-008）

- `TranscriptItem` 的 user/assistant/thought/tool/plan 变体增加可选 `raw?: unknown`；`applyUpdate` 在创建与追加/upsert 时写入本次 `update`（用户 chunk 合并分支、`appendText`、`upsertTool`、`replacePlanItem` 均透传 update）。
- 仅保留最近一次 update（新 chunk/更新覆盖旧 raw），不进入 UI 渲染；`transcripts.ts` 的 `cleanValue` 跳过 `raw` 键，归档不含它；`exportHtml`/`handoffSeed` 等按字段读取，不读取 raw。
- 取舍：每 item 只留最近一次 update 的副本（文本 chunk 会与 text 短暂重复一份），换取协议升级/排查时原始数据可见；本地 `error`/`notice` item 与 `applyNativeSubagent` 产物不带 raw。

### 8. v2 设计原则内化（P2-2，不迁移）

借鉴报告 P2-2 的三条原则作为 transcript/连接层的内部设计约束（goose v1.64 钉住 `protocolVersion: 1`，v2 仍为 Preview，本轮不做 wire 迁移）：
- 事件驱动回合状态：现有 `session_info_update._meta.goose.activeRunId` 作为回合开始/结束信号驱动 `running/ready`；将来若接入 v2 的 `state_update`，优先映射为同一状态机入口。
- patch/upsert 语义：消息与工具/计划 item 的更新以「省略=保持、明确值=替换、chunk=追加」为准；现有 `upsertTool`、`replacePlanItem` 已按该语义实现，`applyUpdate` 不原地改输入。
- 显式版本选择、不自动探测/不自动降级：`initialize` 固定 `protocolVersion: 1`，能力差异走 `backendCapabilities` 门控与 `-32601` 探测，不因未知版本静默重试。

### 未选方案

- 不引入 acp-components 的 store 分片/Platform 抽象/双端协议适配（违反宪法 VII「不新增抽象」）。
- 不做全局节流（跨会话会互相打断并可能错路由）；按 `backendId:sessionId` 分桶。
- 不在 `applyUpdate` 内做批合并（它必须保持纯函数与逐条语义；批合并属通知调度层）。

## 宪法检查

- [x] I. 规格先行：PRODUCT 已写计划展示、批合并、未知保留、usage cost、notice live 通道与 raw 保留的用户可见/边界行为。
- [x] II. 验证门禁：transcript 单测、store 通知单测、ui build、`check:specs`、presubmit。
- [x] III. 安全边界：不改密钥/路径/命令权限；未知更新只留内存、不落盘。
- [x] IV. 补丁与依赖：不新增依赖、不改 goose 补丁。
- [x] V. 许可证与来源：仅借鉴 ACP 协议与 acp-components 设计思想（MIT），未复制其源码。
- [x] VI. 界面与文案：plan 卡片标签走 `t()` 中英成对；交互状态（空/未知状态有默认）明确。
- [x] VII. 简单优先与可回滚：只增一个 plan 卡片组件与通知层批处理/notice 分支/raw 字段；无新开关、无新依赖，回滚即还原改动文件。

## 风险

- 批合并改变文本落盘时机：依赖同步读取的既有测试可能需要适配（leading edge 已尽量保留单块同步语义）。
- 切会话/断连时若遗漏冲刷会丢字或错路由——用 store 生命周期点位 + 专门的刷新测试覆盖。
- 新增 `plan` TranscriptItem kind 可能触发既有消费方的穷尽检查（TS 编译会暴露），逐处处理。
- 现场 goose 1.64 可能不发 plan / usage_update.cost：功能以单元夹具验证，真实效果取决于后端。
- `raw` 使每个 item 多持一份最近 update（文本 chunk 短暂重复），大数据量工具输出可能增加内存；仅内存态、归档剥离，后续可改为采样/调试开关。
- notice 仅对当前可见会话展示：后台会话的 live notice 被忽略，用户切回后不会看到该提示（符合协议「live、不回放」语义）。

## 测试

- `ui/src/acp/transcript.test.ts`：plan 全量替换、plan_update items/markdown/类型转换、plan_removed 未知 id 忽略、空 entries 移除、归一未知字段（AC-001/AC-002 数据面）。
- `ui/src/components/PlanCard.test.tsx`：标签 i18n、状态/优先级渲染、Markdown 渲染（AC-002）。
- `ui/src/state/protocolUpdateRetention.test.ts`：上限 64、覆盖同 kind、会话隔离（AC-003）。
- `ui/src/state/connectionNotifications.test.ts`（新建）或 store 测试：16ms 合并、leading edge、非文本先冲刷、切会话冲刷、断连冲刷、跨后端同 sessionId 隔离（AC-004）。
- `ui/src/state/store.test.ts` / `StatusBar.test.tsx`：usage_update cost 保留与显示（AC-005）。
- `ui/src/state/connectionNotifications.test.ts`：notice live 通道（当前会话展示、后台忽略、不进 items/未知保留）与 raw 携带（AC-008/AC-009）；`ui/src/transcripts.test.ts`：归档剥离 raw（AC-009）。
- 门禁：`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`、`scripts/presubmit.ps1`（按仓库说明可能需要先关司舵）。

## 回滚

- 全部为前端改动，无持久化格式变更；回滚 = 恢复 `ui/src/acp/transcript.ts`、`ui/src/state/connectionNotifications.ts`、`ui/src/state/store.ts`、`ui/src/components/MessageBubble.tsx` 及新增文件即可。
- 新增 `state.usage.cost` 仅在内存；旧持久化不受影响。
- 批合并若引发问题，可移除 `connectionNotifications.ts` 中的 batcher 包装（恢复逐条处理）而不影响其他改动。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增内存态「未知更新有界保留」模块（`protocolUpdateRetention.ts`） | 为协议演进与诊断保留未知更新的最近证据，不污染历史 | 直接丢弃会让协议新增类型长期不可见且难调试；写进 transcript 会污染会话且无界 |
| 新增 16ms per-session 批合并调度 | 多会话并发流式时降低高频 chunk 写入/渲染压力 | 在 `applyUpdate` 内合并破坏纯函数；全局节流会造成跨会话错路由与互相打断 |
| 每个派生 item 保留一份最近 `raw` 协议 update（内存态） | 协议演进/诊断时保留原始数据，归一化不丢字段 | 不保留则原始数据在归一化后永久丢失；全量通知日志会无界增长且含敏感信息，归档需剥离 |
