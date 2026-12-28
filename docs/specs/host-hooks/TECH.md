# Host Hook 管理 — Tech

- 关联 `PRODUCT.md`：`docs/specs/host-hooks/PRODUCT.md`

## 现状代码

- `apps/desktop/src-tauri/src/hooks_info.rs` 的 `HookInfo` 只读解析项目/用户/插件 hooks（`detail` 截断 160 字符），`list_hooks` 受本地作用域与活动工作区校验。
- `ui/src/components/settings/HooksSettings.tsx` 只读展示列表与事件触发标记。

## 方案要点

### 2026-12-28 批次 6（FR-005 锁与外部并发）

- `apps/desktop/src-tauri/src/hooks_info.rs`：settings.json 的 add/delete 改为在 `persist` 路径锁内执行带原始字节快照的读-改-写，写前重读比对，变化则基于最新内容有限重试，仍冲突返回可读错误；保留未知字段、大小上限与原子写。

- `hooks_info.rs`：`HookInfo` 增加 `command: Option<String>`（完整命令）；新增纯函数 `validate_hook_fields`、`add_hook_to_value`、`delete_hook_from_value`，命令 `native_hook_add`/`native_hook_delete` 负责门禁与读写。
- 读取 `read_settings_value`：工作区普通文件校验（`fsutil::regular_file_within`）、1 MB 上限、空文件视作空对象、非法 JSON 报错不覆写；写入 `write_settings_value` 经 `ensure_claude_dir`（拒绝重解析点/越界）与 `fsutil::atomic_write`。
- 删除匹配：事件 → matcher 归一后相等 → 第一条 `{type:"command", command}` 动作；规则清空移除规则。
- 前端 `HooksSettings.tsx`：抽出 `reloadHooks`；增加事件下拉（`HOOK_EVENTS`）、matcher、command 输入与添加按钮；项目来源 command hook 显示删除按钮；`i18n.ts` 补 8 条英文。
- 未选方案：编辑用户级 settings/local/插件 hooks（越权与缓存风险）；直接前端读写文件（绕过门禁）。
- 复杂度：无新依赖/补丁；复用既有 hooks 解析与持久化模式。

## 宪法检查

- [x] I. 规格先行：本规格描述新增的 hooks 管理能力。
- [x] II. 验证门禁：Rust/UI 单测与全量门禁（见测试）。
- [x] III. 安全边界：信任门禁、普通文件/重解析点校验、原子写、大小上限。
- [x] IV. 补丁与依赖：无新增 goose 补丁或 npm/cargo 依赖。
- [x] V. 许可证与来源：格式来自本仓 `hooks_info.rs` 现有解析。
- [x] VI. 界面与文案：新增文案走 `t()` 中英文成对。
- [x] VII. 简单优先与可回滚：命令与 UI 分支可单独移除，不影响只读展示。

## 风险

- 写入 `.claude/settings.json` 会重新序列化 JSON（保留所有键但改变排版）；与用户手工同时编辑时后写覆盖。
- 仅支持 command 型动作；其他类型 hooks 仍只读。

## 测试

- Rust `hooks_info::tests`：按事件/matcher 添加、删除匹配动作、字段校验（16 项总）。
- UI `HooksSettings.test.tsx`：列表展示、空态、添加调用 `native_hook_add`；`i18n.test.ts`。
- 全量：`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`cargo test`、clippy、fmt、`check:specs`、workspace-guards。

## 回滚

- 移除两个命令注册与实现、`HookInfo.command` 与 UI 表单/删除按钮，恢复只读版本并移除新增 i18n 键。settings.json 已写入内容不动。

## 复杂度跟踪

无。
