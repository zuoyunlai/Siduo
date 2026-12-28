# ACP 流式更新保真：计划展示、chunk 批处理与用量对齐

- ID：`acp-transcript-fidelity`
- 状态：已实现
- 关联任务：`docs/specs/acp-transcript-fidelity/TASKS.md`
- 来源：本地借鉴报告 `参考/agent-client-protocol-acp-components-borrowing-report.md`（不提交）

## 意图

把 ACP 协议已经能送达、但司舵目前静默丢弃或低效处理的更新接通：`plan`/`plan_update`/`plan_removed` 变成用户可见的执行计划，标准 `usage_update.cost` 进入上下文用量状态，未知 `sessionUpdate` 类型有界保留；同时把高频文本 chunk 合并写入 transcript，降低多会话并发流式下的渲染压力。

## 目标

- 用户在对话中能看到 agent 的执行计划（清单或 Markdown）及其进度更新；`plan_removed` 会移除对应计划。
- 同一会话内的文本 chunk 在 16ms 窗口内合并写入；首个文本块立即可见；非文本更新到达前先冲刷以保序；切换/关闭/丢弃连接前冲刷不丢字；不同会话、不同后端的同 id 会话互不串流。
- 标准 `usage_update` 携带的 `cost { amount, currency }` 随 `used`/`size` 进入上下文用量状态并在状态栏可见；未携带时不覆盖已有值。
- 未知 `sessionUpdate` 类型在内存中按会话、按 kind 有界保留（上限 64 种），不进入会话历史、不进入导出、不落盘。
- 边界：不改 goose sidecar 与 `patches/goose/*`；不做 ACP v2 wire 迁移；不引入新依赖；存量 `_goose/unstable/*` 私有扩展不改名。

## 非目标

- 不要求 goose 1.64 一定发送 `plan` 类更新或 `usage_update.cost`；实现以协议为准，缺失时静默。
- 不把 plan 接入接力种子、任务账本等既有消费者；导出 HTML 以纯文本/列表呈现 plan（不渲染交互卡片）。
- 不新增设置项或开关（批合并窗口不做用户配置）。
- 不迁移存量私有扩展命名；命名纪律只约束新增扩展。
- 不把 `raw` 写入归档、导出、持久化或界面（仅供内存调试/后续协议升级使用）；不改变现有通知横幅的视觉样式。

## 功能需求

- **FR-001**：`applyUpdate` 必须消费 ACP `plan`（以 `entries` 全量替换当前清单）、`plan_update`（按 `planId` upsert，支持 `items` 与 `markdown` 两种内容类型，同 id 变更类型也替换）、`plan_removed`（按 `planId` 移除，未知 id 忽略）。
- **FR-002**：计划必须以对话内 item 展示：清单型展示每条 `content` 与状态（`pending`/`in_progress`/`completed`）、优先级（`high`/`medium`/`low`）；Markdown 型展示内容文本；空 `entries` 的清单不展示（隐藏/移除）。界面标签走 `t()`，中英文成对。
- **FR-003**：未知 `sessionUpdate` 类型必须按会话有界保留：每种 kind 只保留最近一条 `{ update, receivedAt }`，最多 64 个 kind，淘汰最旧；不写入会话 transcript、不进入导出/持久化快照。
- **FR-004**：同一连接上同一会话（按 `backendId + sessionId` 区分）的纯文本 chunk 必须在 16ms 窗口内合并后写入 transcript；窗口外的首个块立即应用（leading edge）；非文本更新（tool_call、plan、session_info_update、usage_update、notice 等）处理前必须先冲刷该会话缓冲；连接关闭、被丢弃、切换当前会话前冲刷不丢字；合并仅限相邻且 `sessionUpdate` 与 `messageId` 相同的文本 chunk，带 `_meta` 的 chunk 不合并。
- **FR-005**：标准 `usage_update` 的 `cost { amount, currency }` 必须随 `used`/`size` 写入当前会话上下文用量状态并在状态栏显示；未携带 `cost` 时保留原值。
- **FR-006**：新增私有扩展（方法名/元数据键）必须使用 `_siduo/<name>` 与 `_meta.siduo.*` 命名，不再新增 `_goose/unstable/*` 依赖。
- **FR-007**：ACP `notice` 更新必须走 live 通知通道：仅当活动后端且 `sessionId` 为当前可见会话时写入 `state.notice`（`title`；若有 `description` 则为 `title：description`），不写入 transcript items、不进入快照/回放捕获/导出；后台会话或非活动后端的 notice 静默忽略；空标题且空描述忽略；`severity` 仅作提示，不改变现有横幅样式。
- **FR-008**：由协议更新派生的 transcript item（`user`/`assistant`/`thought`/`tool`/`plan`）必须保留最近一次原始协议 update 为可选 `raw` 字段（内存调试用）；消息追加或 upsert 时 `raw` 更新为本次 update；`raw` 不写入归档、导出、持久化，归档清洗必须剥离该键。
- **FR-009**（2026-12-28 修订）：标准更新不得被静默丢弃。`current_mode_update` 必须进入已知更新集合与回放活跃集合，不作为 transcript item 追加；当活动后端的当前会话收到带非空 `currentModeId` 的 `current_mode_update` 时，更新 `state.modes.currentModeId`（保留 `availableModes` 等既有字段），后台会话与非活动后端忽略但不记为未知更新。`session_info_update` 除既有的 goose `activeRunId`/`queuedSteer` 处理外，还必须把 `title`（字符串替换、`null` 清除）与 `updatedAt`（字符串替换）同步到 `state.sessions` 中同一 `sessionId` 的条目；缺失或类型不符的字段不改写，未知会话忽略。`applyUpdate` 对这两类实时更新返回原 `items`（纯函数、不追加 item）。
- **NFR-001**：不新增运行时依赖、不修改 goose 补丁与后端持久化格式；未知更新与批合并缓冲均为内存态，不写入 localStorage、`threads.json` 或任何导出。
- **NFR-002**：批合并窗口 16ms（不提供用户配置）；窗口内首块立即应用（leading edge）；按 `backendId + sessionId` 分桶，跨后端同 id 会话互不串流。

- **FR-010**（2026-12-28 修订）：未知 `sessionUpdate` 保留缓存的会话数必须有界（`MAX_RETAINED_SESSIONS = 32`，按最近写入 LRU 淘汰最旧会话），同一会话写入刷新其新近度；后端连接关闭/重置（`handleClosedConnection`/`resetBackend`）、会话删除（`deleteSession`）与侧聊关闭/过期 fork 清理时，必须清除对应后端前缀（`<backendId>:`）或该会话键的保留缓存，不得跨连接/会话生命周期残留。

## 验收标准

- **AC-001**（FR-001）：给定空 transcript，发 `plan` 两个条目后再发 `plan` 三个条目 → 只有一个 plan item 且 entries 为最新三个；发 `plan_update {planId:"p1", type:"items"}` 更新同 id → 对应 plan item 替换；发 `plan_update {type:"markdown"}` 同 id → 该 plan item 变为 Markdown 型；发 `plan_removed {planId:"p1"}` → 移除；未知 planId 的 `plan_removed` 不改变 items。
- **AC-002**（FR-002）：渲染组件对 high/medium/low 与 pending/in_progress/completed 分别显示本地化标签（中英文均有）；空 `entries` 的清单型 plan 不渲染。
- **AC-003**（FR-003）：同一会话先后发送 80 种未知 `sessionUpdate` 类型，每种 2 次 → 保留 64 种且每种为最后一次内容；`items` 长度与导出不变；合成会话 A 与 B 各自独立计数。
- **AC-004**（FR-004、NFR-002）：单测用假时钟在同一 16ms 窗口内发 20 个相邻文本 chunk → 首块同步可见，窗口结束时文本为拼接结果，且 `set` 写入次数为 2（首块即时 + 1 次合并冲刷）；窗口内插入 `tool_call` → 缓冲文本先于 tool item 落盘；断连/切会话前冲刷不丢字；同 sessionId 的两个后端互不串流。
- **AC-005**（FR-005）：`usage_update {used,size,cost:{amount:1.25,currency:"USD"}}` → `state.usage` 含 cost，StatusBar 显示；后续 `usage_update` 不带 cost → 原 cost 保留。
- **AC-006**（NFR-001、NFR-002）：`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs` 全绿；不新增依赖；既有无 `plan`/`cost` 的会话行为不变。
- **AC-007**（FR-006）：[非构建型] 本轮不新增私有扩展方法/元数据键；TECH「方案要点 §5」记录命名纪律作为后续扩展评审依据。
- **AC-008**（FR-007）：对当前可见会话发 `notice {severity:"warning", title:"会话提醒", description:"请检查配置"}` → `state.notice` 为「会话提醒：请检查配置」，`items` 为空且不进入未知保留；只带 `title` 时为 `title`；对后台会话（`sessionId` 非 `currentId`）发 notice → `state.notice` 保持不变、`items` 不变。
- **AC-009**（FR-008）：`applyUpdate` 产生的 user/assistant/thought/tool/plan item 带 `raw` 等于最近一次对应 update（追加/upsert 后更新为新 update）；`transcriptArchiveContent` 输出中无 `raw` 键且不含仅存在于 raw 的标记文本。
- **AC-010**（FR-009）：当前会话在 `modes = {currentModeId:"auto", availableModes:[...] }` 时收到 `current_mode_update {currentModeId:"plan"}` → `state.modes.currentModeId` 为 `"plan"`、`availableModes` 不变、`items` 不变且不进入未知保留；后台会话的 `current_mode_update` 不改变当前会话的 `modes`。收到 `session_info_update {title:"新标题", updatedAt:"2026-12-28T10:00:00Z"}` → `sessions` 对应条目更新且其它会话不变；`title:null` 清除该条目标题；同时带 goose `activeRunId` 时原有运行状态处理仍生效；`applyUpdate` 对这两类更新返回原数组引用或等值数组、不追加 item。

- **AC-011**（FR-010）：写入 33 个不同会话键后仅保留最近 32 个，重新写入最旧键使其保留且淘汰下一个最旧；`clearRetainedUpdatesForBackend("a")` 只清 `a:*` 不影响 `b:*`；关闭连接/重置后端后该后端保留缓存为空、删除会话后该会话键为空且其它会话不受影响。

## 成功标准

- **SC-001**：`applyUpdate` 的 default 分支只处理未知类型（有界保留路径），三类 plan 更新与 `usage_update.cost` 均有单元测试覆盖；[非构建型] 真实 goose 是否发送 plan 取决于 sidecar，测试以协议夹具为准。
- **SC-002**：16ms 窗口内 20 个相邻文本 chunk 合并为 1 次 transcript 写入（单测断言写入/合并次数）。
- **SC-003**：未知更新保留上限 64，单测断言淘汰最旧；不进入导出。

## 不变量

- `applyUpdate` 保持纯函数语义（输入数组不被原地修改，返回新数组），既有 `acp/transcript.test.ts` 断言继续通过。
- 既有连接生命周期（断线重连、审批/elicitation 路由、能力门控）不被改变；`store` 既有测试全绿。
- 同一消息的文本追加语义（相邻同 kind 拼接、跨 user 边界不拼接）不变。
- 未知更新、批合并缓冲均为内存态，不写入 localStorage、`threads.json` 或任何持久化文件。
- `raw` 仅存在于内存中的 transcript item，归档/导出/持久化必须剥离；`state.notice` 保持为字符串，现有横幅渲染契约不变。
- 不修改 `docs/specs/multi-backend/TECH.md`（另一对话写作用域）。

## 假设

- 目标后端 goose 1.64 走 ACP v1（`protocolVersion: 1`），本规格只针对 v1 `SessionUpdate` 变体。
- 现有 `MessageBubble` 等渲染入口可承载新增的 `plan` item kind；不在导出的 HTML 中渲染 plan 可接受。
- 16ms 合并窗口不影响现有单块即时可见的测试假设（leading edge 保留）。
