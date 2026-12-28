# 跨后端设置页可用性 — Tech

- 关联 `PRODUCT.md`：`docs/specs/backend-settings/PRODUCT.md`

## 现状代码

- `ui/src/components/settings/ClaudeAgentSettings.tsx`：代理列表来自 Host `list_claude_agents`；此前 `tools` 为 `off` 时整页展示 UnsupportedNotice。
- `ui/src/components/settings/AutonomySettings.tsx`：per-tool 权限依赖 `_goose/unstable/tools/*`；`modes` 在 store 中由 ACP 会话响应填充（`parseModes` 位于 `ui/src/app/appViewState.ts`）。
- `ui/src/components/settings/BundleSettings.tsx`：技能与配方导出；此前仅按 `useCapability("skills")` 门禁，且 `listRecipes` 失败会阻断导出。
- `apps/desktop/src-tauri/src/backend_profile.rs`：外部后端通过 `env_clear()` + `ENV_ALLOWLIST` 重建环境；此前不含 `NO_PROXY`/`no_proxy`。

## 方案要点

- 子代理页移除 `tools` 整页门禁；`toolsOff` 只跳过 `listTools` 与工具覆盖计算（FR-001）。
- 工具权限页在 `toolsOff` 时解析 store 的 `modes`，渲染 ACP 原生模式按钮并调用 `setMode`；无模式时才回退 UnsupportedNotice（FR-002）。
- 集合包页改用 `skillPageDisabled(useCapability("skills"), useNativeSkillScope(workspace))`；导出时 `listRecipes` 失败按空配方处理（FR-003）。
- `ENV_ALLOWLIST` 加入 `NO_PROXY`、`no_proxy`；`build_stdio_command_with_env` 保存继承值并在设置环境变量阶段合并 `LOCAL_PROXY_BYPASS = "127.0.0.1,localhost,::1"`，确保未设置时也注入（FR-004）。
- `UnsupportedNotice` 增加可选 `hint` 段落（FR-005，2026-12-28 修订）；扩展页 hint 指向「MCP」设置页（跨后端 MCP 由共享注册表管理，见 `mcp_registry.rs`），定时计划页 hint 如实说明 goose 独占调度。指引文案走 `t()` 中英文成对。
- 未选方案：修改 Windows 系统代理注册表（越界副作用）；让前端每个设置页自行判断后端名（继续耦合）；为扩展/配方伪造可用入口。
- 复杂度：无新依赖、补丁、后台服务或存储键；NO_PROXY 属于既有环境白名单的定向补充。

## 宪法检查

- [x] I. 规格先行：用户可见的设置页行为已写入 `PRODUCT.md`。
- [x] II. 验证门禁：补充相关单测并运行 UI/Rust/clippy/spec 检查。
- [x] III. 安全边界：仍 `env_clear` 后白名单注入，未扩大秘密传递；仅追加本机回环绕过。
- [x] IV. 补丁与依赖：无新增补丁或依赖。
- [x] V. 许可证与来源：本仓原创；Codex 技能目录依据 Codex CLI 本机字符串与 `~/.codex/skills` 现有目录事实核对。
- [x] VI. 界面与文案：新增文案走 `t()`；无模式时可读降级。
- [x] VII. 简单优先与可回滚：每个页面只改门禁或回退分支；回滚恢复原 `disabled` 判断与白名单即可。

## 风险

- 不同 Codex 版本的原生 `modes` 语义可能变化；UI 只展示后端上报的 id/name，不重写含义。
- Windows 下环境变量大小写不敏感；`NO_PROXY`/`no_proxy` 同时写入对常见 CLI 更稳妥。
- 真实 Codex 会话下的设置页行为仅通过单测与静态构建验证；未在本轮用真实模型跑完整交互。

## 测试

- `ui/src/components/settings/ClaudeAgentSettings.test.tsx`：无 tools 能力仍显示代理列表且不调用 listTools（AC-001）。
- `ui/src/components/settings/AutonomySettings.test.tsx`：无 goose tools 时原生模式按钮调用 setMode（AC-002）。
- `ui/src/components/UnsupportedNotice.test.tsx`（或所在测试）：`hint` 仅在能力为 `off` 时渲染（AC-007）。
- `ui/src/nativeSkills.test.ts` / `ui/src/components/settings/SkillSettings.test.tsx`：Codex 预设标签与原生目录提示（backend-skills AC-001）。
- Rust `backend::tests::drops_every_inherited_variable_outside_the_allowlist` 及新增 NO_PROXY 断言（AC-004）。

## 回滚

- 恢复 `ClaudeAgentSettings` 的 tools 整页门禁、`AutonomySettings` 的 disabled 提前返回、`BundleSettings` 的 `disabled = useCapability("skills") === "off"`；从 `ENV_ALLOWLIST` 与 `build_stdio_command_with_env` 移除 NO_PROXY 注入即可。无数据迁移。

## 复杂度跟踪

无。
