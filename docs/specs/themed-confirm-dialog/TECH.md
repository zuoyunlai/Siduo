# 主题内确认对话框 — Tech

- 关联 `PRODUCT.md`：`docs/specs/themed-confirm-dialog/PRODUCT.md`

## 现状代码

- 原先 `ui/src` 共 42 处 `window.confirm`：`App.tsx`（切换后端、放弃未保存修改、撤销快照覆盖/放回、删除会话、删除工作区）、`FilePreview.tsx`（关闭/取消编辑）、`RightPanel.tsx`（返回列表/关闭面板），以及 17 个设置组件（重置、清除、删除、覆盖导入等）。
- Tauri WebView2 把 `window.confirm` 渲染成浏览器原生对话框（标题「tauri.localhost 显示」，白底蓝按钮），不读取应用主题变量，也无法与既有 `app-dialog` 视觉对齐。
- 既有模态框模式见 `ui/src/components/WorkspaceTree.tsx`、`WorkspaceTrustDialog.tsx`、`SessionRenameDialog.tsx`：`.app-overlay fixed inset-0 z-50` 遮罩 + `<section role="dialog" aria-modal="true" class="app-dialog ...">`，并用 `useShortcutScope("dialog", { onEscape })` 处理 `Escape`。

## 方案要点

- `ui/src/components/ConfirmDialog.tsx`：
  - 保留受控组件 `ConfirmDialog`（`open` / `title` / `description` / `confirmLabel` / `cancelLabel` / `destructive` / `onConfirm` / `onCancel`）；标题 id 由 `useId()` 生成并用于 `aria-labelledby`，说明存在时设 `aria-describedby`。
  - 新增模块级确认队列：`confirmDialog(options): Promise<boolean>` 创建待处理请求并通知订阅者；`ConfirmHost` 通过 `useSyncExternalStore` 订阅，仅在有请求时渲染 `<ConfirmDialog key={id} open .../>`。
  - `settleConfirm(confirmed)` 先清空待处理请求并通知，再 resolve Promise；重复触发因请求已清空而为空操作。新请求到达时旧请求 `resolve(false)` 后被替换。
  - 因为 `ConfirmHost` 只在请求存在时挂载对话框，`useShortcutScope("dialog", { onEscape, isEnabled: () => open })` 的条目在打开时才入栈，排在底层设置/编辑对话框之后，`Escape` 只关闭确认框。
  - 打开时焦点落在「取消」按钮，`openerRef` 记录打开前焦点，关闭/卸载时归还。
- `ui/src/App.tsx`：在根 `ShortcutProvider` 内挂载 `<ConfirmHost />`；`deleteWorkspace` 仍用局部 `pendingWorkspaceDelete` 驱动受控 `ConfirmDialog` 以保留 scope 语义与现有回归（同一组件），其余 5 处（切换后端、放弃未保存文件、撤销覆盖确认、放回确认、删除会话）改为 `await confirmDialog(...)`。`confirmDiscardFile` 改为异步并让所有调用点 `await`；`openAttachment`、`FilePreview.requestClose/cancelEditing`、`RightPanel.confirmDiscardFile` 等相应改为 async。
- `ui/src/components/FilePreview.tsx`、`RightPanel.tsx` 与 17 个设置组件（Agent / App / Backend / Chat / Extension / General / Log / Metrics / Model / Privacy / Prompt / Recipe / RemoteWorkspace / Schedule / Skill / Snapshot / Theme / Workflow 中涉及 confirm 的）改为 `await confirmDialog({...})`，保留原 `t()` 文案与确认后的逻辑；文案作为标题，按钮标签复用现有 i18n key（确认 / 删除 / 移除 / 恢复默认 / 恢复 / 重启 / 清空日志）。
- `ui/src/test-utils.tsx`：`renderWithShortcuts` 在 `ShortcutProvider` 内附带 `<ConfirmHost />`，作为组件测试的统一宿主；`FilePreview.test.tsx` / `RightPanel.test.tsx` 的手工 `ShortcutProvider` 包裹同步加入 `ConfirmHost`。
- 未选方案：每个调用点手写 `useState` + `<ConfirmDialog>`（40 处重复样板）；全局同步阻塞（浏览器中不可实现）；保留 `window.confirm` 只改样式（WebView2 不支持主题化原生对话框）。

## 宪法检查

- [x] I. 规格先行：本目录先于实现写入用户可见行为，并在迁移完成后更新。
- [x] II. 验证门禁：组件单测 + App 回归 + 受影响组件测试 + 全量 UI 单测 + build + check:specs。
- [x] III. 安全边界：未触碰密钥、路径与命令权限；确认仅替代交互层。
- [x] IV. 补丁与依赖：无新增依赖、无新补丁。
- [x] V. 许可证与来源：未复制外部代码。
- [x] VI. 界面与文案：复用既有 `t()` key 与 `app-dialog` 模式，焦点与 Esc 行为完整。
- [x] VII. 简单优先与可回滚：单一组件 + 模块级队列 + `ConfirmHost`，无新依赖。

## 风险

- 原同步 `window.confirm` 改为 `await confirmDialog`：部分调用点由同步函数改为 async，需确认调用方不依赖同步返回值（已逐个改为 `void`/`await`）。
- 异步确认期间底层状态可能变化（例如编辑表单重渲染）：各处理函数在确认后继续使用原闭包中的快照，与既有 async 处理器模式一致；工作区删除保留局部 pending 状态以使用当前 `projects`。
- 单测必须使用带 `ConfirmHost` 的渲染助手；若遗漏，`confirmDialog` 的 Promise 会悬挂。
- 仍有 `.test.tsx` 中为断言「未调用原生确认框」保留的 `window.confirm` 替身，属于测试代码，不计入产品源码。

## 测试

- `ui/src/components/ConfirmDialog.test.tsx`：主题类名、确认/取消回调、`Escape`、焦点归还；`confirmDialog` 队列的 `true` / `false` / 取代 / 只生效一次。
- 更新 17 个原 `vi.spyOn(window, "confirm")` 测试文件及 `FilePreview`、`RightPanel`、`SettingsDialog`：改为等待主题对话框出现并点击其中的确认/取消按钮；`AppScopeArchive.test.tsx` 继续断言 `window.confirm` 未被调用。
- 运行 `npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs` 与 `scripts/presubmit.ps1`（若 Zoder 正在运行则如实记录无法执行）。

## 回滚

- 逐一恢复各调用点的 `window.confirm` 分支并移除 `ConfirmHost` 挂载与 `ConfirmDialog.tsx` 即可；无持久化格式变化，无新增开关。

## 复杂度跟踪

无。
