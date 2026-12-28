# ACP 流式更新保真 — Tasks

- [x] T001 [FR-001] 在 `ui/src/acp/transcript.ts` 消费 `plan`/`plan_update`/`plan_removed`，新增 `plan` TranscriptItem 与归一化，并补 `ui/src/acp/transcript.test.ts`。
- [x] T002 [FR-002] 新增 `ui/src/components/PlanCard.tsx` + `PlanCard.test.tsx`，接入 `ui/src/components/MessageBubble.tsx`，`ui/src/i18n.ts` 补中英标签。
- [x] T003 [FR-003] 新增 `ui/src/state/protocolUpdateRetention.ts` + 测试，接入 `connectionNotifications.ts` 未知类型有界保留。
- [x] T004 [FR-004] 在 `ui/src/state/connectionNotifications.ts` 实现 per-session 16ms 文本 chunk 批合并与冲刷，`ui/src/state/store.ts` 生命周期点位冲刷，补测试。
- [x] T005 [FR-005] 扩展 `Usage` 的 cost 字段、`connectionNotifications.ts` usage_update 分支、`ui/src/components/StatusBar.tsx` 显示，补 `StatusBar.test.tsx`。
- [x] T006 [FR-006] 规格/复杂度记录新增扩展命名纪律（不新增代码路径）。
- [x] T007 [NFR-002] 跑 `npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`、`scripts/presubmit.ps1`，回填规格状态与报告修订记录。
- [x] T008 [FR-007] 在 `ui/src/state/connectionNotifications.ts` 将 ACP `notice` 接入 live 通知通道（仅当前可见会话写 `state.notice`），补 `connectionNotifications.test.ts`。
- [x] T009 [FR-008] `ui/src/acp/transcript.ts` 的 user/assistant/thought/tool/plan item 保留最近 `raw` update；`ui/src/transcripts.ts` 归档剥离 `raw`；补 `transcript.test.ts` 与 `transcripts.test.ts`。
- [x] T010 [NFR-001] 跑 `npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`、`scripts/presubmit.ps1`，确认修订四无回归。
