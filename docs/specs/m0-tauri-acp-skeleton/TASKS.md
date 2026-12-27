# Tauri + ACP M0 骨架 — Tasks

- 关联规格：`docs/specs/m0-tauri-acp-skeleton/PRODUCT.md`、`TECH.md`
- 关联计划：`docs/superpowers/plans/2026-12-03-tauri-acp-m0-skeleton.md`

## Phase 1: 已实现

- [x] T001 [FR-001] 在 `apps/desktop/src-tauri/src/goose.rs` 生成一次性令牌与空闲端口，以隔离数据目录启动 sidecar，并由 `ui/src/acp/stream.ts` 通过 ACP WebSocket 连接。
- [x] T002 [P] [FR-002] 在 `ui/src/acp/transcript.ts` 统一归约会话更新，`session/load` 重放历史后再打开不重复、不乱序。
- [x] T003 [FR-003] 在聊天组件（`ui/src/components/ChatPane.tsx`）流式显示助手增量，生成中显示停止按钮，取消后回到就绪。
- [x] T004 [FR-004] 在 `ui/src/components/ToolCallCard.tsx` 显示工具卡标题与本地化状态，输出可折叠。
- [x] T005 [P] [FR-005] 在 `ui/src/components/PermissionDialog.tsx` 与 `ui/src/acp/connection.ts` 让等待审批时取消以 `cancelled` 结束，未决请求只解析一次。
- [x] T006 [FR-006] 在 `ui/src/acp/stream.ts` 让连接关闭只触发一次，流中断线时界面结束生成并显示“连接已断开，请重连”。
- [x] T007 [FR-007] 在 `ui/src/theme/validate.ts` 只接受 cssVars 的 theme/light/dark 白名单键，遇到 `css` 块、HTML、未知键或非法颜色值整体拒绝。
- [x] T008 [FR-008, NFR-001] 在 `apps/desktop/src-tauri/src/secrets.rs` 将 DeepSeek API Key 存入 Windows 凭据管理器，已配置显示“已配置”，不回显、不写日志。
- [x] T009 [P] [FR-009] 在 `apps/desktop/src-tauri/src/bootstrap.rs` 提供配对链接，浏览器模式可连接同一 ACP 端点并看到同一会话。
- [x] T010 [FR-010] 在 `goose.rs` 于关闭窗口或退出时停止 sidecar、释放端口，不留下孤儿进程。
- [x] T011 [NFR-002] 在 `ui/src/theme/apply.ts` 应用主题前移除上一次写入的变量，切换明暗时同名变量按预期覆盖。
- [x] T012 [NFR-003] 在 `ui/src/state/store.ts` 通过 ACP 会话模式与配置项接口切换模式与模型，并以服务端响应覆盖本地状态。
- [x] T013 [FR-002] 在 `ui/e2e/fake-agent.mjs` 与 `ui/e2e/m0.spec.ts` 覆盖流式文本、工具卡、权限允许与主题导入。
- [x] T014 [FR-011] 修正 `fetch_theme_url` 的参数名（`link` → `url`）并与界面调用对齐；`fetchThemeFromUrl` 保留底层失败原因；补跨语言契约测试（界面读取 Rust 源码断言参数名一致）与组件测试。

## Phase 2: 收敛

- [x] T015 [NFR-004] 在 `ui/src/i18n.ts` 补更新检查与附件截断的英文条目，`ui/src/update.ts` 与 `ui/src/App.tsx` 的对应文案改走 `translate()` / `t()`。
- [x] T016 [NFR-004] 在 `ui/src/i18n.test.ts` 补守卫，确保 store 与 update 的用户可见错误文案不会静默失去翻译。
- [x] T017 [NFR-005] 在 `apps/desktop/src-tauri/src/theme_fetch.rs` 按 `skill_collection.rs` 的模式逐跳校验重定向目标，拒绝 http 降级与回环/内网跳转。
- [x] T018 [NFR-006] 在 `ui/src/components/MarkdownMessage.tsx` 对图片 src 做 scheme 校验，远程图片不渲染，与 `ui/src/exportHtml.tsx` 的导出策略一致。
- [x] T019 [FR-012] 在 `ui/src/styles.css` 增加 `--success`/`--warning`/`--info` 语义 token 与 `@theme inline` 映射；扩展 `ui/src/theme/validate.ts` 白名单（状态色、chart、sidebar-primary/ring、border-width、letter-spacing、shadow 基础参数）与 `apply.ts` 的 letter-spacing 应用；把提示与状态组件从字面 `amber`/`emerald`/`sky` 改为语义 token，并补对应测试。
