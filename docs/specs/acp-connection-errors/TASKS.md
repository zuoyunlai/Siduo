# ACP 连接失败即时明确报错 — Tasks

- [x] T001 [FR-001] `ui/src/acp/connection.ts` 的 `openSocket` 重试耗尽后抛本地化「无法连接后端 ACP 桥：{reason}」，并补 `ui/src/acp/connection.test.ts`。
- [x] T002 [FR-002] `ui/src/state/store.ts` 非 Tauri 分支改为明确的缺少桌面端进程启动能力错误。
- [x] T003 [FR-003] `ui/src/state/store.ts` 运行时未就绪分支改为可操作的明确错误。
- [x] T004 [NFR-001] `ui/src/i18n.ts` 补三条 EN 词条并跑 i18n 扫描、UI 测试、build、check:specs、presubmit。
