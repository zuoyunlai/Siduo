# Host 代理定义管理 — Tech

- 关联 `PRODUCT.md`：`docs/specs/host-agents/PRODUCT.md`

## 现状代码

- `apps/desktop/src-tauri/src/claude_agents.rs` 已有 `collect_with`/`read_agent` 解析 `.claude/agents`（`ClaudeAgentInfo`），`list_claude_agents` 受本地作用域与活动工作区校验。
- `ui/src/components/settings/ClaudeAgentSettings.tsx` 只读展示列表与工具覆盖。

## 方案要点

### 2026-12-28 批次 6（FR-006 锁与版本校验）

- `apps/desktop/src-tauri/src/claude_agents.rs`：创建/更新/删除在共享锁内读改写（锁内同名检查与 slug 生成），写前重读比对/有限重试，保留未知 frontmatter，拒绝未知/未来版本改写，大小上限与原子写一致。

- `claude_agents.rs` 新增 `NativeAgentInput`、`render_agent_text`（frontmatter 以 `serde_yaml::Mapping` 读-改-写，保留未知字段）、`ensure_dir_under`/`existing_dir_under`（拒绝重解析点与越界）、`agent_file_in_dir`（规范化父目录校验 + `regular_file_within`）、`create_agent_at`/`update_agent_at`/`delete_agent_at` 与三个 Tauri 命令；`ClaudeAgentInfo` 增加 `content`（正文）供编辑回填。
- 命令：三个命令均先 `require_local_scope` + `require_active_workspace`；项目级再 `require_trusted`（`state.home`、workspace），全局级使用 `dirs::home_dir()` 下的 `.claude/agents`。
- 前端 `ClaudeAgentSettings.tsx`：抽出 `reloadAgents`；增加 `editor` 状态与表单；`saveAgent` 调 `native_agent_create`/`native_agent_update`，`removeAgent` 经 `confirmDialog` 后调 `native_agent_delete`；新增中英文案进入 `i18n.ts`。
- 未选方案：直接让前端读写文件（绕过信任门禁与 containment）；把编辑入口放到 goose RPC（外部后端不可用）。
- 复杂度：复用现有 filesystem 校验模式，无新依赖/补丁/后台服务。

## 宪法检查

- [x] I. 规格先行：本规格描述用户可见的新建/编辑/删除能力。
- [x] II. 验证门禁：Rust/UI 单测与全量门禁（见测试）。
- [x] III. 安全边界：信任门禁、路径 containment、重解析点拒绝、原子写、大小上限。
- [x] IV. 补丁与依赖：无新增补丁/依赖。
- [x] V. 许可证与来源：格式来自本仓既有 `.claude/agents` 解析代码。
- [x] VI. 界面与文案：新增文案走 `t()` 中英文成对。
- [x] VII. 简单优先与可回滚：新增命令与 UI 分支可单独移除，不影响只读列表。

## 风险

- 其他后端不加载 `.claude/agents`，在这些后端下创建的定义只有 Claude Code 会使用；页面不按后端隐藏（与列表一致）。
- 更新会重写整个文件（正文替换、frontmatter 保留未知字段）；并发编辑同一文件时后写覆盖先写。

## 测试

- Rust `claude_agents::tests`：新建/更新/删除往返、保留未知字段、同名/非法字段/越界路径拒绝（AC-002/003/004）。
- UI `ClaudeAgentSettings.test.tsx`：新建代理调用 `native_agent_create` 并显示消息（AC-005）。
- `npm --prefix ui test -- --run`、`npm --prefix ui run build`、`cargo test`、`clippy -D warnings`、`fmt --check`、`check:specs`、workspace-guards。

## 回滚

- 移除三个命令注册、`NativeAgentInput`/CRUD 函数与测试；恢复 `ClaudeAgentSettings.tsx` 只读版本并移除新增 i18n 键。已有代理文件不动。

## 复杂度跟踪

无。
