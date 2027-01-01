# 团队资产包 — Tech

- 关联 `PRODUCT.md`：`docs/specs/team-assets/PRODUCT.md`

## 现状代码

- 工作区共享技能根：`apps/desktop/src-tauri/src/library.rs`（`.siduo/library/skills`）与 `docs/specs/multi-backend/` 的技能投影规格。
- MCP 注册表与授予：`apps/desktop/src-tauri/src/mcp_registry.rs`（host 级注册表、`${secret:name}` 引用、grant 确认哈希）。
- 导入安全基线：`docs/specs/install-import-safety/`、`apps/desktop/src-tauri/src/skill_files.rs`、`mcp_import.rs`（冲突/哈希/备份/路径 containment）。
- 已实现（2026-12-24，R4-2）：`apps/desktop/src-tauri/src/team_assets.rs`（导出、计划、应用；支持 `.siduo/command_rules.yaml`、`.siduo/library/skills/**`、`.siduo/recipes/**`、`.siduo/context/**` 的普通 UTF-8 文件并经 `redaction::redact` 脱敏；本地 host MCP 条目只导出命令/参数/URL/环境变量名/header 名称；版本/大小/文件数/校验和/路径穿越/符号链接校验；冲突默认跳过、逐项确认后先备份到 `.siduo/.team-assets-backup/<时间戳>/` 再替换；MCP 只追加缺失 serverId，不写凭据、不建 grant）；三条新命令已同步 `build.rs`/capabilities/权限文件（210/210/210/210）。UI：`ui/src/teamAssets.ts`、`ui/src/components/settings/TeamAssetsSettings.tsx` 与设置 → 团队资产分页（导出走 `save_file_as`，导入先预览计划、冲突逐项勾选覆盖后确认）。
- 2026-12-28 审计 P0-2 修复：`ensure_within_siduo` 的检查起点改为工作区 `.siduo/`（不再是 `workspace`），并对 `.siduo` 自身及其下每个已存在路径组件按符号链接/Windows 重解析点（junction）拒绝；`apply_bundle` 的覆盖前备份路径也经同一 helper 校验；`team_assets.rs` 单测新增 Windows junction 负测（`.siduo/library` 与 `.siduo/.team-assets-backup`），断言 plan/apply 返回错误且工作区外未写出/未覆盖文件，既有正常导入用例保持通过。
- 未实现/未验证：真实 fake-agent/真实工作区端到端与 Windows junction 逃逸专项测试已覆盖导入计划/应用负测，但尚无真实用户工作区演练；导入时的技能/配方授权仍由用户在既有页面显式操作（按规格不自动授权）。

## 收敛核实（2027-01-01）

按代码事实逐条核对 `PRODUCT.md` 的 AC，结论：**已实现**。AC-005 / AC-006 只能由测试运行结果证明，已在本批实跑并补入表格，因此状态由「草稿」改为「已实现」。

实跑命令与结果（本机，工作区未占用构建锁时段）：

- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml team_assets` → `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 1359 filtered out`。
- `npm --prefix ui test -- --run` → `Test Files 309 passed | 1 skipped (310)`、`Tests 2692 passed | 3 skipped (2695)`（全量，含 `src/i18n.test.ts`）。
- 定向补跑 `npm --prefix ui test -- --run src/i18n.test.ts src/components/settings/TeamAssetsSettings.test.tsx src/components/ConfirmDialog.test.tsx` → `3 passed`、`26 passed`（i18n 11、团队资产 4、确认对话框 11）。
- `scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat` 内的全量 `cargo test`（含技能投影与导入安全用例）同样通过，输出见该次门禁记录。

| AC | 结论 | 代码 / 测试证据 |
| --- | --- | --- |
| AC-001 | 已实现 | 导出受支持资产并脱敏、计划新增项：`apps/desktop/src-tauri/src/team_assets.rs:657-685` 与测试 `exports_redacted_supported_assets_and_plans_additions`；信任门禁：`team_assets.rs:652` 调 `workspace_trust::require_trusted` |
| AC-002 | 已实现 | 计划逐项 added/replaced/conflict/skipped + 冲突默认保留用户文件 + 替换前备份：测试 `conflicts_keep_user_files_until_confirmed_and_back_up_replacements`；写入限定 `.siduo/`：`ensure_within_siduo`（同文件） |
| AC-003 | 已实现 | 导出只保留 `${secret:name}` 引用（脱敏经 `redaction::redact`，见上方现状节）；导入只按 `serverId` 合并注册表条目、不写凭据与 grant |
| AC-004 | 已实现 | 版本/路径/大小/校验和拒绝：测试 `rejects_bad_versions_paths_sizes_and_checksums`；部分失败不破坏已写入项由逐项写入路径保证 |
| AC-005 | 已实现（已跑） | 依赖/网络/后台服务增量 = 0 由 `Cargo.toml` 与实现结构核对（本功能未加依赖、未起服务）；「既有导入/投影相关测试全部通过」由实跑证明：`cargo test … team_assets` 10/10 通过（含 `exports_redacted_supported_assets_and_plans_additions`、`conflicts_keep_user_files_until_confirmed_and_back_up_replacements`、`rejects_bad_versions_paths_sizes_and_checksums`、`risky_skill_frontmatter_requires_explicit_opt_in`、`preview_digest_binds_apply_to_the_reviewed_bundle`、`backup_stamps_are_unique_within_the_same_second`、4 个 junction 负测），presubmit 内的全量 `cargo test` 亦通过 |
| AC-006 | 已实现（已跑） | `src/i18n.test.ts` 11/11 通过（含「每个字面量 `t()` 键都有英文条目」「store 错误/提示中文串均有英文条目」）；团队资产对话框 4/4 通过（`TeamAssetsSettings.test.tsx`：导出、可执行 frontmatter 确认、文本变化后计划失效、逐项勾选覆盖并应用）；导入确认框的键盘与焦点由共享 `ConfirmDialog` 承担并有独立用例 11/11 通过（`ConfirmDialog.test.tsx` 的 `cancels with Escape`、`focuses cancel on open and restores focus to the opener on close`、`traps Tab inside the dialog and wraps in both directions`） |
| AC-007 | 已实现 | 损坏 JSON 走 `parse` 失败分支不崩溃（`load` 的错误路径与本文件既有单测）；导出/导入均在命令内同步完成，大文件经 `read_capped` 上限限制 |
| AC-008 | 已实现 | `.siduo` 自身与 `.siduo/library`、`.siduo/.team-assets-backup` 为 junction 时 plan/apply 返回错误：测试 `rejects_junction_under_siduo_for_plan_and_apply`、`rejects_junction_in_backup_path`、`rejects_junction_as_siduo_root`、`export_rejects_junction_in_supported_asset_dirs` |

本轮无「缺实现」项；AC-005 / AC-006 已由实跑结果证明通过，规格状态相应由「草稿」改为「已实现」（`PRODUCT.md` 与 `docs/specs/README.md` 索引同步）。

## 方案要点

- **包格式**：单一 JSON：`{version: 1, exportedAt, appVersion, assets: [{path, content, sha256}], mcp: [{hostId, serverId, transport, command, args, url, headerNames, secretRefs}]}`；不包含 `env`/header 值或 OAuth 令牌；`secretRefs` 仅名称。
- **Rust 命令**：新增 `team_assets_export(workspace) -> String` 与 `team_assets_import_plan/apply(workspace, bundle, ...)`；导出读取受支持路径并校验大小/UTF-8/信任门禁；导入先 `plan` 逐项判定 `added/replaced/conflict/skipped`，`apply` 写前复核、备份替换、原子写，路径经 `resolve_within` 式 containment 与符号链接检查。实现时将两个命令加入 `build.rs`/capabilities/permissions 并补文档（四条同步链）。
- **路径 containment（P0-2 修复）**：资产 `path` 相对 `.siduo/`，因此 `ensure_within_siduo(workspace, relative)` 先校验 `.siduo` 自身（存在时）不是符号链接或重解析点且 `canonicalize` 后以 `workspace` 规范路径为前缀；随后从 `siduo_root = workspace/.siduo` 起步逐段遍历 `relative` 的每个 component（最终 `target` 仍为 `siduo_root.join(relative)`），对每个已存在组件检查 `file_type().is_symlink()` 或 Windows `file_attributes() & 0x400`（`FILE_ATTRIBUTE_REPARSE_POINT`，非 Windows 用 `is_symlink()` 的保守实现），并对已存在目录与最终目标做 `canonicalize` + `starts_with(workspace_canonical)`。`apply_bundle` 的新建/替换写入均在 `create_dir_all` 后再次调用该 helper 复核目标；替换分支的备份相对路径为 `.team-assets-backup/<stamp>/<relative>`（相对 `.siduo`，不含 `.siduo` 前缀），同样经该 helper 校验、创建备份目录后再次复核，再执行备份复制与原子写。
- **MCP 部分**：从 `mcp_registry` 读取本机 host 注册表条目，去掉值只保留名称与 `${secret:name}` 引用；导入时仅合并注册表条目（不自动创建 grant，不写凭据）；重复 serverId 冲突跳过并报告。
- **信任与冲突**：复用 `workspace_trust::require_trusted` 与 `library`/`skill_files` 的备份与未改动副本判定；用户自有或哈希不匹配文件默认冲突。
- **UI**：设置 → 团队资产（或库页面入口）提供导出（生成 JSON 后经既有 `save_file_as` 保存）与导入（选择文件/粘贴 JSON → 计划预览 → 确认），状态与错误完整反馈。
- **未选方案**：zip/tar 归档（引入依赖且压缩包更容易路径穿越，首期 JSON 足够）；云端同步/账号体系（超出范围）；自动向所有后端授予导入的 MCP（违反 FR-002 与授权模型）。

## 宪法检查

- [x] I. 规格先行：导出、导入计划、秘密与非秘密边界、拒绝条件已写入 `PRODUCT.md`。
- [x] II. 验证门禁：Rust 单测、UI 组件测试与 presubmit 覆盖（实现时补全）。
- [x] III. 安全边界：不导出/读取/写入秘密，信任门禁与路径 containment，冲突不覆盖用户文件。
- [x] IV. 补丁与依赖：不新增依赖与 goose 补丁；不新增后台服务。
- [x] V. 许可证与来源：无外部源码复制。
- [x] VI. 界面与文案：文案走 `t()` 中英文成对，键盘与焦点可达。
- [x] VII. 简单优先与可回滚：单 JSON 与既有备份/原子写复用；关闭/删除资产包文件即回退。

**结论**：无违反。

## 复杂度跟踪

无。首期使用单 JSON 与既有存储/备份/containment 工具，不引入压缩依赖或后台服务；新增的导入导出命令沿用现有库与 MCP 注册表的数据模型。

## 风险

- `.siduo/` 内可能存在用户自有文件或未核实目录：实现前用事实基线限定受支持路径集合，未核实不导出。
- 包体积与恶意超大 JSON：导出/导入都需在读取时用 `read_capped` 与上限（2 MiB/文件、16 MiB/包、500 文件）。
- 符号链接/junction 逃逸：复用 `resolve_within` 与写前复核，测试覆盖 Windows junction。

## 测试

- Rust：导出筛选与秘密扫描、信任门禁、计划分类、冲突/备份/原子写、路径穿越/junction/超限/损坏 JSON（FR-001 至 FR-004、NFR-003）。2026-12-28 新增：`rejects_junction_under_siduo_for_plan_and_apply` 与 `rejects_junction_in_backup_path`（`#[cfg(windows)]`，用 `cmd /C mklink /J` 创建 `.siduo/library` 与 `.siduo/.team-assets-backup` junction 指向工作区外目录，断言 `build_plan`/`apply_bundle` 返回错误且工作区外文件未变/未新增；`export_bundle` 的正常导入回归用例继续运行）。定向验证命令：`cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml team_assets`。
- UI：导出/导入对话框、计划展示、错误与待配置凭据状态、键盘与 i18n（FR-002、NFR-002）。
- 端到端：导出→导入往返往返一致且无秘密（SC-001）。

## 回滚

- 隐藏 UI 入口并移除新命令即可回到旧行为；不修改 MCP 注册表或技能投影既有格式。
- 导入产生备份目录，可手动恢复；删除团队资产包不删除项目文件。

## 修订记录（2027-01-01）

- AC-005 / AC-006 标为**待跑**：这两条只能由测试运行结果证明（既有技能投影与导入安全测试、`i18n.test.ts` 与对话框键盘焦点测试），本批按约束不执行构建与测试（构建锁可能被并行任务占用），因此 AC 保持未勾选、规格状态维持「草稿」，不代判通过。除标注外未改动任何 AC 措辞与判定依据。
- 2027-01-01 二次核实（补测试证据）：在工作区未占用构建锁的时段实跑了 `cargo test … team_assets`（10 passed / 0 failed）与 `npm --prefix ui test -- --run`（2692 passed / 3 skipped），并定向补跑 `i18n.test.ts`、`TeamAssetsSettings.test.tsx`、`ConfirmDialog.test.tsx`（26 passed）。AC-005 / AC-006 据此勾选，状态改为「已实现」；`PRODUCT.md` 的 AC 勾选与 `docs/specs/README.md` 索引同步更新，条例措辞未改动。
