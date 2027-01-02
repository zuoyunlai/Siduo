# 工作区信任门 — Tech

- 关联 `PRODUCT.md`：`docs/specs/workspace-trust/PRODUCT.md`

## 现状代码

- `apps/desktop/src-tauri/src/workspace_trust.rs`：注册表读写、路径规范化、状态查询、最长父条目匹配、统一判定 `is_trusted` / `require_trusted`（FR-011、NFR-004）与 Tauri 命令。
- `apps/desktop/src-tauri/src/workspace.rs`：`workspace_set_active` 与 `require_active_workspace`（FR-012）；文件、搜索与 git 命令在副作用前校验活动工作区根；`require_trusted_workspace` 委托 `require_trusted`。
- `apps/desktop/src-tauri/src/goose.rs`：启动 sidecar 时传入信任注册表路径；`BackendState.active_workspace` 保存活动工作区根。
- `patches/goose/0052-workspace-trust.patch`：信任快照类型、会话字段、schema 迁移，以及 hints、技能、hooks、插件、MCP、agents、recipes、checks 的按快照过滤。2027-01-01 起只保留「应用宿主快照」的缝隙：快照解析 + `allows(目录)` + 各加载器的过滤点，删除未使用的判定 API 与自带的注册表新鲜度缓存（NFR-005）。
- `apps/desktop/src-tauri/src/lsp.rs`、`library.rs`、`mcp_import.rs`、`html_preview.rs`、`review_package.rs`、`acceptance_sheet.rs`：受控入口复用统一判定（FR-011、FR-015）；生成审查包（`write_review_package`）与验收单（`write_acceptance_sheet`）在副作用前调用 `require_trusted`。
- `docs/security/workspace-trust-entrypoints.md`：宿主侧会执行工作区内容的入口清单。
- `scripts/check-workspace-guards.mjs` + `scripts/workspace-guard-manifest.json`：Tauri 命令的工作区守卫清单门禁（2026-12-27）。当前 211 个注册命令中 81 个工作区相关命令列入清单（141 条 required guard links），130 个无路径参数且不可达工作区守卫的 host 命令不要求登记。缺口清单与逐条处置见 `docs/security/workspace-guard-gaps-20261227.md`。
- `library.rs`：2026-12-27 第二至四轮为 `library_list`、`library_bindings_list`、`library_binding_set`、`library_plan`、`library_apply`、`library_remove`、`siduo_stub_sync` 补 local-scope + active-root 守卫（`require_library_workspace` / `require_trusted_library_workspace`）；`library_copy_remote` 源工作区用 `require_trusted_library_workspace`，`destination` 限定为当前活动工作区根（无 UI 调用方；未来同步远程文件夹需先设计目标根确认机制）。
- `mcp_import.rs`：`mcp_import_scan` 仅在传入工作区参数时要求 local-scope + active-root（`require_mcp_scan_scope`）；不传工作区参数的 home-only 扫描保持可用。
- `ui/src/workspace.ts`：`setActiveWorkspace` 在切换/加载工作区时同步活动根；`ui/src/workspaceTrust.ts`：信任查询与写入的界面封装。
- `ui/src/state/store.ts`：工作区切换时的信任提示流程、快照状态与活动工作区同步。
- `ui/src/components/WorkspaceTrustDialog.tsx`、`WorkspaceTrustBanner.tsx`、`WorkspaceTrustBannerGate.tsx`：首次提示、横幅与说明。
- `ui/src/components/settings/WorkspaceTrustSettings.tsx`：信任列表与切换。
- `apps/desktop/src-tauri/src/workspace_watch.rs`、`hooks_info.rs`、`claude_agents.rs`：工作区监听、hooks 与 agents 列举，2026-12-27 起同样受活动工作区根约束（FR-014）。

## 方案要点

- 信任确认对话框的遮罩层序必须高于普通 `app-overlay`（z-50）弹窗：固定使用更高的层级，保证「新建工作区 → 首次信任」这类组合路径不会被遮死。

- 注册表为 JSON，键为规范化路径，值为信任或不信任；写入使用模块级锁与原子写（FR-007、NFR-001）。
- 路径规范化：可 canonicalize 时优先，否则绝对路径；去掉长路径前缀与尾部分隔符；Windows 下折叠大小写；按组件前缀比较（FR-005、FR-006）。
- 状态查询先精确匹配，再取最长覆盖条目；最长条目为不信任时返回不信任（FR-005）。
- 侧车在创建会话时计算快照并写入会话字段；加载器读取会话快照（FR-004、NFR-003）。旧会话或信任根为空的记录在加载时按当前注册表重新解析 `TrustSnapshot::for_dir(working_dir)`（未配置注册表时整体放行）。加载/激活会话时 `TrustSnapshot::revalidated_on_load` 复核撤销（存储信任但实时不信任时降级并打标），ACP 激活路径持久化降级；`SessionUpdateBuilder::working_dir_with_trust` 统一「切换工作目录 + 重新解析快照」入口，用于 `prepare_session_for_activation`、fork 与 `on_update_working_dir`。
- 项目内容加载器在快照不允许时跳过项目目录，全局目录不受影响（FR-002、FR-003）。
- 界面仅在 Tauri 环境查询信任；浏览器模式不提示，侧车仍按注册表执行（FR-001、FR-009）。
- 宿主入口统一判定：`lsp` 诊断、技能投影与移除、仓库 MCP 导入、HTML 预览在副作用前调用 `require_trusted` / `is_trusted`；`workspace_trust.rs` 的结构测试锁定守卫先于动作（FR-011）。
- 活动工作区根：界面在 `setWorkspace`、`enterScope`、连接初始化、后端切换与并行扇出切换工作区时调用 `workspace_set_active`（远程 scope 传 `None`）；文件与 git 命令比较规范化后的根，缺失或不一致即拒绝（FR-012）。信任根与活动根是两层：前者决定项目内容是否加载/执行，后者限制渲染层能把文件命令指向哪里。
- git 面板只读命令与审查包/验收单的 git 读取统一经 `platform::git_command`（禁 fsmonitor、禁 `log.showSignature`、禁系统配置）；`git log` 显式加 `--no-show-signature`，所有 `git diff`（含 `--stat`）加 `--no-ext-diff --no-textconv`，避免仓库配置的 `gpg.program`/diff/textconv 驱动执行命令（FR-015，2026-12-28）。
- 工作区监听、hooks 与 agents 列举的入参是工作区根，与文件命令同口径比较规范化后的活动根（FR-014）。`open_path` 的入参是任意绝对路径，改为要求目标落在活动工作区根之内：`workspace.rs` 的 `resolve_within` 已提供「相对路径 + 根」的 containment 判定，`open_path` 复用同一套根内解析而不是新写一套包含检查。`reveal_path` 保持只挡 UNC：设置页的「数据目录 / 后端目录 / 日志」按钮定位的是工作区外的本机目录，加活动根约束会破坏该功能。
- 路径围栏收敛（FR-016，2026-12-31）：新增 `apps/desktop/src-tauri/src/governance/fence.rs`，输入 `(workspace_root, target)`，用 `platform.rs:300`（`open_file_within`）与 `platform.rs:323`（`open_dir_guard`）的句柄规范路径判定；拒绝 `..` 穿越、指向根外的 reparse point 与无法规范化的离线 UNC/映射盘（fail-closed，沿用 `workspace_trust::normalize_key` 的回退）。宿主代理路径全部改走该入口；`scripts/check-workspace-guards.mjs` 的清单按**命令**登记（`governance/fence.rs` 是被调用模块，不单独登记）。
- git 硬化追加（FR-018，2026-12-31 定稿）：在既有 `platform::git_command`（`platform.rs:139`，已固定 `-c core.fsmonitor=false`、`-c log.showSignature=false`、`GIT_CONFIG_NOSYSTEM=1`）上补 `-c core.hooksPath=%LOCALAPPDATA%\Siduo\git-empty-hooks` 与 `-c protocol.ext.allow=never`。该空目录在应用启动时创建（`setup` 阶段），每次拼参数前校验存在且为空；放在 `%LOCALAPPDATA%` 而不是工作区内，是因为 agent 可以往工作区写文件，`hooksPath` 一旦落在工作区就等于把执行权交给被治理的一方。`core.fsmonitor` 在 2026-12-24 审计 N1 已关闭，不得写成本次新增；同时把审计 2026-12-28 记录的 `review_package` 一类自带参数调用点收回同一封装。
- 进程层诚实边界（FR-017，2026-12-31）：宿主只对本地子进程施加 Job 限额与（默认关闭的）受限令牌，不约束文件路径；后端进程内写入只能靠 ①`0052` 的按快照过滤 ②CLI hooks 拒绝 ③事后快照标记 reparse point。界面与 `docs/security/` 文档必须写明，不得呈现为隔离。
- 未选方案：加载时按实时注册表自动升格已存的不信任快照（会改写“授予只对新会话生效”的快照语义）；撤销必须生效，因此加载时复核只允许降级。未选方案：仅在渲染层做根校验；渲染层被注入时无约束力。
- 判定来源收敛（NFR-005，2027-01-01）：宿主 `workspace_trust.rs` 是唯一判定真源；侧车 `crates/goose/src/workspace_trust.rs` 只做三件事——按 `SIDUO_WORKSPACE_TRUST_FILE` 解析注册表、把工作目录解析成 `TrustSnapshot { trusted, root }`、用 `allows(目录)` 让各加载器跳过不允许的项目目录。删掉的是重复面而不是过滤面：未使用的 `is_trusted` / `matching_root`、`RegistryCache`/`read_cached`（第二份新鲜度状态）、模块内重复的“无条件信任”字面量、`list_agent_sources` 里与 `list_agent_dirs_with_snapshot` 等价的 `if trusted` 分支。**未选方案：宿主经 ACP `_meta` 注入快照**——最长匹配需要覆盖任意子目录、且“显式子条目覆盖父条目”双向成立，宿主无法预展开；线上注入还会给 sidecar 新增一条“可从连接改变信任”的输入，属于放宽。
- 删除 `RegistryCache` 后的代价与取舍：每次解析都读一次注册表文件（宿主也是每次读），解析点只有会话创建/加载、`session/set_working_dir`、无会话的列举路径；`SummonClient` 仍有自己的 60s 源码缓存但把快照纳入缓存键，撤销在下一轮列举生效。换掉的是“按 (mtime,len) 判新鲜”的第二套语义，撤销只会更早生效。
- 工作区命令守卫门禁按「参数名含路径词元」或「经同文件 helper 可达守卫 token」判定入清单；清单 `requires` 与代码可达集合必须一致，新增未分类命令直接失败。它只验证守卫可达，不判断顺序（顺序由既有结构测试锁定）；接受「新守卫也要登记」的维护成本，换取删除 guard 与新增未登记命令都会在提交前暴露。

## 宪法检查

- [x] I. 规格先行：提示、门禁范围、快照与设置管理已写入 PRODUCT。
- [x] II. 验证门禁：Rust 内联测试、侧车补丁测试、前端组件测试与手工冒烟覆盖。
- [x] III. 安全边界：项目内容默认不加载，用户级内容不受影响，注册表位于工作区之外。
- [x] IV. 补丁与依赖：以单个补丁交付，不新增依赖。
- [x] V. 许可证与来源：未复制外部源码。
- [x] VI. 界面与文案：新增文案走 `t()`，中英文成对，对话框含明确说明。
- [x] VII. 简单优先与可回滚：不做沙箱与文件级拦截；移除提示与补丁即回到全信任。

**结论**：无违反。

## 风险

- 路径别名与 junction 在 Windows 上组合复杂，规范化不完整会导致误判。
- 会话快照写入涉及 schema 迁移，旧库升级需要回归。
- 部分加载器调用点可能拿不到会话，需要统一在会话激活时解析快照。
- `workspace_set_active` 由界面调用；它阻止渲染层个别文件命令传入任意根，但不隔离完全失控的渲染层（CSP 与 Tauri ACL 仍是外层防线）。进一步收紧需要把活动工作区限制为原生文件夹选择器确认过的根。

## 测试

- `workspace_trust.rs` 内联测试：缺失、损坏、继承、最长前缀、路径规范化（FR-005 至 FR-007）；`require_trusted_fails_closed_for_missing_and_untrusted`（NFR-004）；`trusted_entries_guard_before_side_effects`（FR-011）。
- `workspace.rs` 内联测试：`active_workspace_root_must_match_the_renderer_root`、`file_commands_check_the_active_root_before_touching_disk`（FR-012）。
- `workspace.rs` / `review_package.rs` 内联测试：带仓库级 `log.showSignature` + `gpg.program` 与 `.gitattributes` textconv 驱动的仓库下，Git 面板 log 与审查包生成不创建探测 marker（FR-015）；`platform.rs` 单测断言 `git_command` 携带 `-c log.showSignature=false`。
- `scripts/check-workspace-guards.test.mjs`：10 个合成夹具覆盖未分类路径命令、删除直接/helper 守卫、注释中的假守卫、新增守卫未登记、空 `requires` 必须有说明、陈旧条目/文件不符/未知 token 等；`scripts/check-workspace-guards.mjs` 在真实仓库上 exit 0。
- `library::tests::command_workspace_guard_requires_local_active_and_trust` 与 `mcp_import::tests::workspace_scan_scope_requires_local_active_and_skips_absent_workspace`：覆盖活动根不匹配、未信任/可信、SSH 远程 scope、home-only 扫描豁免；全量 `cargo test` 966 passed / 0 failed / 10 ignored，fmt 与 clippy（`-D warnings`）通过。
- 侧车补丁测试：快照创建、加载时撤销复核与降级打标、切换工作目录刷新快照、旧会话按当前注册表重解析、各加载器过滤（FR-002 至 FR-004、NFR-003）。
- `ui/src/workspaceTrust.test.ts`、`state/workspace.test.ts`：提示流程、取消、已知状态不提示（FR-001、FR-009）。
- `WorkspaceTrustDialog.test.tsx`、`WorkspaceTrustBanner.test.tsx`、`WorkspaceTrustSettings.test.tsx`：说明、横幅与列表切换（FR-008 至 FR-010）。
- 手工冒烟：6 步流程与路径别名（SC-002）。

## 回滚

- 移除信任提示与横幅即可回到自动信任；侧车补丁可保留但注册表不再写入。
- 未设置注册表环境变量时侧车默认全部信任，可作为一键回退开关。
- 注册表文件可删除重建，不影响工作区文件。
- 2026-12-31 起：`0052` 只删「重复判定与双读目录」（预估可删 ≤ 10%，需先给函数级清单），进程内过滤保留；回滚按发布为单位恢复补丁与 `bridge_policy` 行为，路径围栏入口可回退到各调用点自带的 `platform.rs` 守卫（不改变判定结果）。
- 2027-01-01 实测：`0052` 的重复判定面共 8 项、净删 105 行，另 +38 行为既有测试竞态修复（`#[cfg(test)]` 线程本地注册表钉），`0052` 净 **−67 行**（+2,460/−271 → +2,393/−272，详见 `patches/goose/LEDGER.md` 的「2027-01-01 `0052` 瘦身」）；过滤点、快照与会话持久化一行未动。回滚方式：按发布恢复旧 `.patch` 后 `scripts/build-goose.ps1` 重建 sidecar，不涉及数据迁移。

## 复杂度跟踪

- 工作区命令守卫清单门禁（2026-12-27）：更简单方案是逐命令 grep `require_local_scope`，但会漏掉同文件 helper 包装（如 `require_workspace_access`）、注释中的假命中，也无法区分 `release-only`/远端/仅信任命令；因此采用一份 81 条清单加单个 Node 脚本（无新依赖、无后台服务）。代价是新增工作区守卫时需同步更新清单 `requires`，该成本由清单检查的失败信息显式提示。
