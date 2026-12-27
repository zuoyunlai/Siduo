# 工作区命令守卫缺口台账（2026-12-27）

- 依据：2026-12-27 全仓架构评审 + `scripts/check-workspace-guards.mjs` 清单门禁初查
- 对应清单：`scripts/workspace-guard-manifest.json`（81 条工作区相关命令）
- 性质：安全缺口记录与处置台账；每条注明现状证据、缺失守卫、影响边界、处置与状态
- 约束：只记录本轮实际核对的缺口；修复属于安全收紧（宪法 III），不改既有功能语义，不降低保护边界

## 缺口清单

| ID | 命令 / 位置（记录时点） | 现状守卫 | 缺失 | 影响 | 处置 | 状态 |
|---|---|---|---|---|---|---|
| G-01 | `library_list` — `apps/desktop/src-tauri/src/library.rs` | `features::require(SHARED_LIBRARY)` | `require_local_scope`、`require_active_workspace` | 渲染层传入任意本地 `workspace` 路径即可读取其 `.zoder/library/skills` 名称列表；远程 scope 下仍会访问本地路径 | 命令入口补 `require_library_workspace`（local-scope + active-root） | 已修（2026-12-27） |
| G-02 | `library_plan` — `library.rs` | `features::require` + `workspace_trusted` 传给 `plan_update`（未受信任时内部拒绝） | `require_local_scope`、`require_active_workspace` | 远程 scope / 非活动工作区可触发计划生成并读取该路径下技能与 manifest | 入口补 `require_library_workspace`；保留既有 trusted 语义 | 已修（2026-12-27） |
| G-03 | `library_apply` — `library.rs` | `features::require` + `workspace_trusted` 传给 `apply_plan`（经 `plan_update` 拒绝未信任） | `require_local_scope`、`require_active_workspace` | 同 G-02；写入会落到传入的工作区投影目录 | 入口补 `require_library_workspace`；保留既有 trusted 语义 | 已修（2026-12-27） |
| G-04 | `library_remove` — `library.rs` | `require_trusted_workspace`（仅信任判定） | `require_local_scope`、`require_active_workspace` | 远程 scope / 非活动工作区可删除传入路径中 Zoder 写入的投影副本 | 改用 `require_trusted_library_workspace`：local-scope + active-root + `require_trusted` | 已修（2026-12-27） |
| G-05 | `zoder_stub_sync` — `library.rs` | `features::require` ×2 + `workspace_trusted` 传给 `sync_zoder_stub`（未受信任时拒绝） | `require_local_scope`、`require_active_workspace` | 远程 scope / 非活动工作区可触发对传入路径的 stub 技能投影/清理 | 入口改用 `require_trusted_library_workspace`：local-scope + active-root + `require_trusted` | 已修（2026-12-27） |
| G-06 | `library_bindings_list` — `library.rs` | `features::require(SHARED_LIBRARY)` | `require_local_scope`、`require_active_workspace` | 传入任意路径即可读取其 `.zoder/library/bindings.json` | 增加 `State<BackendState>` 参数并补 `require_library_workspace` | 已修（2026-12-27） |
| G-07 | `library_binding_set` — `library.rs` | `features::require(SHARED_LIBRARY)` | `require_local_scope`、`require_active_workspace` | 传入任意路径即可改写其 `.zoder/library/bindings.json` | 增加 `State<BackendState>` 参数并补 `require_library_workspace`（写 workspace 配置，与 write_workspace_file 同类，不额外要求 trusted） | 已修（2026-12-27） |
| G-08 | `library_copy_remote` — `library.rs` | `features::require(SHARED_LIBRARY)` | `require_local_scope`、`require_active_workspace`，且 `destination` 未定义可写根 | 传入任意 `workspace` / `destination` 可在目标写 `<destination>/.zoder/library/skills/<name>/SKILL.md`（仅拒绝含秘密标记的内容）；UI 目前无调用点 | 入口使用 `require_trusted_library_workspace` 守卫源工作区，并把 `destination` 限定为当前活动工作区根（`require_active_workspace`）；当前无调用方，未来同步远程文件夹需先设计用户确认的目标根后再放宽 | 已修（2026-12-27，限定活动工作区根） |
| G-09 | `mcp_import_scan` — `apps/desktop/src-tauri/src/mcp_import.rs` | `features::require(SHARED_LIBRARY)`；有 `workspace` 时用 `workspace_trusted` 标记候选 trusted | `require_local_scope`、`require_active_workspace`（仅当 `workspace` 参数非空） | 渲染层传入任意路径可让扫描器读取该路径下 `.mcp.json`、`.claude`、`.cursor`、`.vscode` 等配置并返回候选；扫描结果受信任标记，但路径未受活动根限制 | 新增 `require_mcp_scan_scope`：保留「不传 workspace 仅扫 home」能力；仅当 workspace 非空时补 local-scope + active-root | 已修（2026-12-27） |
| G-10 | `mcp_import_apply` — `mcp_import.rs` | `features::require`；`import_candidates` 内部用 `workspace_trusted` 复核候选来源；`confirm` 显式确认 | 无工作区路径参数；写入 host 级 MCP 注册表/凭据 | 复核后不构成本台账所述「工作区路径越界」缺口；候选来源的信任标记仍需保持 | 不改；由清单 `workspace_trusted`/`is_trusted` requires 锁定不回退 | 复核保留 |

## 非缺口（清单中需说明以免误报）

- `terminal_start_ssh`：`workspace` 是 SSH 远端主机上的路径；由已确认的 SSH profile 决定连接，不适用本地 scope/active-root 守卫。
- `provider_models::{delete_model_provider,set_model_provider_key,clear_model_provider_key,fetch_provider_models}`：`file` 是 goose home 下供应商配置文件名，不是工作区路径。
- `mcp_grant_set` / `mcp_grant_clear`：`workspace_id` 是授权范围标识符，不是文件系统路径。
- `remote_*`（`remote_fs_*`、`remote_connect` 等）：由 `require_remote_scope` / `require_connected_profile` 语义控制；`remote_connect` 本身是 host-only 连接命令，不触发工作区文件访问。

## 门禁与检查边界

- 已由 `scripts/check-workspace-guards.mjs` 锁定：任何参数名含路径词元或经同文件 helper 可达工作区守卫 token 的已注册命令，必须列入清单并声明与代码可达集合一致的 `requires`；空 `requires` 必须带说明。
- 门禁检查的是**守卫可达性**，不检查守卫是否先于每个副作用；顺序仍由 `workspace_trust.rs`、`workspace.rs` 既有结构测试对受控入口锁定。
- 路径参数识别依赖命名约定；非常见参数名且命令体不调用任何守卫的新命令仍可能漏过，需代码评审兜底。
- 本台账只覆盖 2026-12-27 清单门禁初查确认的缺口；不是对全仓所有命令的完整安全审计结论。

## 处置记录

- 2026-12-27 21:35：建立台账，登记 G-01 ~ G-10 与 4 类非缺口。
- 2026-12-27 21:40：修复 G-01 ~ G-07（`library.rs`）：
  - 新增共享守卫 `require_library_workspace(state, workspace)`（`require_local_scope` + `require_active_workspace`）与 `require_trusted_library_workspace(state, workspace, action)`（再加 `require_trusted`）；
  - `library_list`、`library_plan`、`library_apply` 入口补 `require_library_workspace`（plan/apply 保留原有 `workspace_trusted` 传给 `plan_update`/`apply_plan` 的 trusted 语义）；
  - `library_remove`、`zoder_stub_sync` 改用 `require_trusted_library_workspace`（`zoder_stub_sync` 通过守卫后向 `sync_zoder_stub` 传 `true`）；
  - `library_bindings_list`、`library_binding_set` 增加 `tauri::State<'_, BackendState>` 参数（Tauri 自动注入，前端 invoke 参数无需改变）并在入口调用 `require_library_workspace`；
  - `scripts/workspace-guard-manifest.json` 同步 requires：81 条工作区命令 / 138 条 required guard links；
  - 单测：`library::tests::command_workspace_guard_requires_local_active_and_trust` 覆盖未激活/错误活动根、未信任、可信、SSH 远程 scope 五种情形；`workspace_trust.rs` 结构测试中 `library_remove`、`zoder_stub_sync` 的守卫 token 改为 `require_trusted_library_workspace`。
- 2026-12-27 21:40：修复 G-09（`mcp_import.rs`）：新增 `require_mcp_scan_scope(state, workspace: Option<&str>)`，仅在 `workspace` 非空时要求 `require_local_scope` + `require_active_workspace`；home-only 扫描保持不依赖后端 scope。单测 `mcp_import::tests::workspace_scan_scope_requires_local_active_and_skips_absent_workspace` 覆盖无 workspace、活动根匹配/不匹配、SSH 远程 scope 下 home-only 允许而 workspace 扫描拒绝。
- 2026-12-27 21:42：验证：`node scripts/check-workspace-guards.mjs` → `workspace-guards ok: 81 workspace commands classified (138 required guard links), 130 host-only commands skipped, 211 registered` exit 0；`cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check` exit 0；`cargo clippy --all-targets -- -D warnings` exit 0；`cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml` → **966 passed; 0 failed; 10 ignored** exit 0（之后仅移除一处测试 `mut` 并复跑 `mcp_import` 6 / `library` 16 / `workspace_trust` 15 全过、clippy 0；最终全量复跑见报告 §4）。
- 2026-12-27 21:42：G-08 当时保持待评估（未修）；G-10 复核保留（不改）；未修改 `library_copy_remote` 与 `mcp_import_apply` 行为。
- 2026-12-27 21:50（第四轮）：收口 G-08。确认 `library_copy_remote` 在 UI/宿主无实际调用方（仅 `ui/src/library.ts` 导出、main/build/capability 注册）；为保证新命令门禁与已登记缺口不长期带空 `requires`，将 `destination` 明确限定为当前活动工作区根（`require_active_workspace`），源工作区用 `require_trusted_library_workspace`（local-scope + active-root + trusted）。未来若要做「同步远程工作区」复制，必须先有用户确认的目标根机制，不能恢复为任意 destination。清单 `library_copy_remote` requires 同步为 3 个守卫，总计 **81 条 / 141 条 required guard links**；在 `library::tests::command_workspace_guard_requires_local_active_and_trust` 补 `destination` 活动根断言。验证：门禁 exit 0（141 links）；`cargo test` **966 passed / 0 failed / 10 ignored**；fmt/clippy exit 0。
