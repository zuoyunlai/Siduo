# 技能子系统专项审计报告（2026-12-30）

- 审计对象：`G:\Siduo` @ `85bdb741` + 当前未提交工作区（只读审计，相关技能文件未被本轮修改）
- 审计范围：
  - Host/共享技能：`apps/desktop/src-tauri/src/native_skills.rs`、`library.rs`、`skill_pack.rs`、`skill_files.rs`、`skill_probe.rs`、`skill_collection.rs`、`team_assets.rs`、`adapter_facts.rs`
  - 前端：`ui/src/skills.ts`、`nativeSkills.ts`、`gooseSkills.ts`、`skillLayers.ts`、`skillProbe.ts`、`skillsLock.ts`、`skillUsage*.ts`、`skillFeedback.ts`、`bundles.ts`、`library.ts`、`state/storeCatalog.ts`、`components/settings/{SkillSettings,LibrarySettings,LibraryProjection,BundleSettings,TeamAssetsSettings}.tsx`
  - 规格/基线：`docs/specs/{backend-skills,skill-layers,skill-health,skill-feedback,skill-trigger-eval,multi-backend,team-assets,install-import-safety}/`、`docs/compatibility/claude-code-compat.md`
- 审计方式：静态只读精读 + 针对性对照规格与测试；审计起始时未改动代码；随后的修复轮次见“修复进展”。

## 总体结论

**无 P0；P1 2 条，P2 8 条，P3 8 条。**

技能子系统覆盖面已经相当完整：适配器事实表统一了 9 个预设目录；Host 原生技能有路径穿越/链接/大小上限保护；Library 投影有 manifest、计划摘要、写前复核与备份；随包方法论技能按“用户改动不覆盖”同步；技能反馈/体检/触发测试均已实现。

主要风险集中在四类：

1. **共享技能投影的链接/回退路径仍可越过工作区边界**（P1，安全不变量缺口）。
2. **导入技能的 frontmatter `properties` 原样落盘，`hooks`/`allowed-tools` 等可执行字段无预览、无确认**（P1）。
3. **导出/复制丢失 frontmatter 元数据与附属文件；集合包导出与 goose 非 Host 层路由错误**（数据保真与功能可用性）。
4. **UI 状态刷新、计划明细、团队资产预览存在陈旧/错配，以及若干校验与错误文案不一致**。

## 修复进展（2026-12-30 同日）

已按 P1 → P2 优先级落地一批修复，均先补回归测试再改实现：

- **P1 已修复**：
  - P1-1：`library.rs` 链接计划先检查目标祖先链是否含链接；链接应用改为 `ensure_dir_under` 逐级创建，回退复制前再次检查链接/work区 containment；新增祖先 junction + 强制 fallback 测试。
  - P1-2（已修复）：`native_skill_import` 默认拒绝 `hooks`/`allowed-tools` 等高风险 frontmatter（`allowRiskyProperties` 显式确认后保留），始终丢弃保留字段 `shadowed`；`SkillSettings`、集合包导入与团队资产导入均新增确认框，团队资产计划返回 `riskyFields` 且后端 apply 在未确认时拒绝写入。
- **P2 已修复**：P2-3（导出保留 `properties`；复制改走导出→导入保留属性与附属文件；goose 非 Host 层导出走原 RPC）、P2-5（探测随包技能按 Windows 大小写/尾点规范化跳过）、P2-6（技能页依赖 workspace/scope 刷新，保存/复制刷新 layers，改名检查跨作用域冲突）、P2-7（计划显示 `relativeFile`、按 target 分组、key 稳定；绑定/矩阵消费导出 targets；切换工作区同步路径）、P2-8（团队资产编辑内容清空预览/勾选；备份时间戳加纳秒与序列）、P2-9（`skill_supporting_digests` 增加活动工作区守卫与 containment，守卫清单同步）。
- **P2 完成**：P2-10（技能/共享库/团队资产/探测/远程下载的 Rust 中文错误已补全前端英文模板与字典映射）；P2-4（导出跳过只读并收集失败；导入风险字段确认已加，仍无逐项通用预览/摘要绑定）。
- **P3 已修复**：P3-11（读取/渲染/导入剥离 `shadowed`）、P3-12（Library 名称拒绝 `.`/尾点/Windows 保留名；原生技能名称拒绝 `<`/`>`/零宽/双向/私用区字符与连续空格）、P3-13（随包技能删除写墓碑不再复活，技能设置页“恢复随包技能”清除墓碑；规格同步）、P3-14（探测请求限长/控制字符/本地作用域/保留名与尾点目录归一）、P3-15（用量已计数 ID 改哈希存储、窗口扩至 100k，识别 `__load_skill` 与 rawInput 名称；修 `loadSkillUsage` 兼容）、P3-16（团队资产导出统一 `is_reparse_metadata` 识别 junction；备份名纳秒+序列）、P3-18（路径规范化、技能锁条目级容错、外部原生后端字段支持提示改为按后端规则解析）。
- **P3-17 已修复（工作区规范库）**：新增 `library_skill_get/save/delete` 后端命令与安全校验（名称/描述/大小、链接拒绝、保留未知 frontmatter、删除前按投影规则清理未改动副本）；`LibraryProjection` 提供“新建共享技能 / 编辑 / 删除”界面与确认框；技能列表为投影副本显示“共享库投影”徽标并在编辑时提示分叉风险。TECH 已明确当前仅支持工作区规范库，`~/.siduo/library/skills` 全局库尚未实现。
- **仍待处理**：P3-17 的全局库（`~/.siduo/library/skills`）与自动投影/待投影提示；P2-4 的集合包逐项导入预览与摘要绑定。

**验证结果（2026-12-30，第二轮修复后）**：
- `npm --prefix ui test -- --run`：301 个测试文件通过、2625 项通过（3 项跳过）
- `npm --prefix ui run build`：通过
- 本次修改的 Rust 文件 `rustfmt --check`：通过；`cargo clippy --all-targets -- -D warnings`：通过
- 技能相关 Rust 模块（library/native_skills/skill_pack/skill_probe/team_assets/skill_files）测试均通过
- 全仓 `cargo test` 与 `cargo fmt --check` 最后一次执行时，工作区同时存在其他会话未完成的 `acp_bridge/remote_transport.rs`、`remote_fs.rs` 改动导致编译/格式失败（与技能改动无关）；技能模块此前各自独立跑绿，待并行改动收口后需重跑全量
- `node scripts/check-workspace-guards.mjs`：技能/Library/团队资产相关守卫无报错

## 问题清单

### P1（2 条）

1. **P1 · Library junction 模式及“链接失败回退复制”可经祖先目录 junction 写出工作区** — `apps/desktop/src-tauri/src/library.rs:684-717`、`:989-1039`
   - 现象：复制分支逐文件检查 `is_link_path(target_file) || has_link_in_chain(workspace, relative_path)`（`:724`），但链接分支只检查 `target_dir` 本身；`apply_plan_with_link` 链接分支先 `create_dir_all(parent)` 再 `canonical_inside(workspace, parent)`（`:989-993`）。若工作区 `.claude/skills` 或 `.agents/skills` 本身是指向工作区外的 junction/symlink，`create_dir_all` 可能先在外侧建立目录；`canonical_inside` 失败后进入回退复制分支（`:1012-1025`），该分支不检查 `has_link_in_chain`、不再复核 containment，直接把技能文件写到工作区外。现有测试只覆盖“目标技能目录是链接且已存在”（`:1916-1950`）和规范目录内链接（`:2598-2630`），未覆盖祖先目录 junction + `link=true`/回退复制。
   - 影响：违反 `multi-backend` NFR-001/FR-012“Library 投影拒绝符号链接逃逸”的安全边界；一个已信任但含链接的仓库可诱导司舵向工作区外写文件。
   - 修复：在 `plan_from_files` 链接分支先对 `workspace/<target>` 与 `workspace/<target>/<name>` 做 `has_link_in_chain`/`existing_dir_under` 级检查；apply 链接分支用 `ensure_dir_under` 语义逐级创建，回退复制前重新执行与复制分支相同的链接/containment 校验（不满足则 `LeftAlone` 或报错，绝不写盘）；补 Rust 测试覆盖 `.agents`、`.claude/skills` 祖先 junction 在 `link=true` 与强制 fallback 两种场景。

2. **P1 · 导入技能原样保留任意 frontmatter `properties`，`hooks`/`allowed-tools` 等可执行字段无确认** — `apps/desktop/src-tauri/src/native_skills.rs:1010-1030`、`:475-496`；`ui/src/components/settings/SkillSettings.tsx:485-571`、`BundleSettings.tsx:89-154`；`docs/compatibility/claude-code-compat.md:42,52,139`
   - 现象：`native_skill_import` 把导入 JSON 的 `properties` 直接传给 `create_at_with_supporting`，`render_markdown` 原样序列化进 SKILL.md。兼容性基线明确 Claude Code 技能 frontmatter 支持 `hooks`（并按事件执行命令）、`allowed-tools`（免审批工具）；本仓 goose 补丁 `0026-claude-hooks-bundle.patch`、`0053-skill-frontmatter-execution.patch` 也实现了技能 hooks。UI 从任意 URL/文件/集合包目录导入技能时，不展示 frontmatter、不提示可执行字段，一步点击即落盘；`team_assets` 导入的共享技能同样携带该内容。另 `skill_collection.rs:12` 允许公网 `http://` 下载，技能内容可被中间人替换。
   - 影响：用户导入一个技能后首次调用即可触发 `hooks` 命令或获得工具免审批，属于无提示的代码执行面；与技能本身“提示词内容”的风险等级不同。
   - 修复：导入前解析并展示 `properties` 摘要；对 `hooks`、`allowed-tools`、`model`、`shell` 等字段默认拒绝或要求独立确认（至少远程来源必须确认）；远程技能下载非回环地址强制 HTTPS（或明文确认）；导入后的 `properties` 保存前按允许列表/风险字段清单处理；补前后端测试。

### P2（8 条）

3. **P2 · 原生导出与“复制/另存为副本”丢失 frontmatter 元数据，复制还丢失附属文件** — `ui/src/nativeSkills.ts:203-224`、`SkillSettings.tsx:888-894`、`:1416-1420`；`ui/src/nativeSkills.test.ts:212-235`
   - 现象：`exportNativeSkill` 只输出 `version/type/name/description/content/supportingFiles`，不包含 `properties`，测试反而锁定了这一省略；重新导入后 `allowed-tools`、`model`、`paths`、`source`、`version` 等字段全部丢失。复制技能和锁定冲突里的“另存为副本”只传 name/description/content，`properties` 与 `supportingFiles` 都不复制，引用 `references/*` 或 `scripts/*` 的副本会失效。`storeCatalog.exportSkill`（`:480-490`）对 goose 预设的所有条目都走原生导出，而不是像 update/delete 那样区分 `hostManaged`；goose RPC 层的 `supportingFiles` 会走 `native_skill_supporting_files` 并被 `.agents/skills` 根 containment 拒绝，或者静默丢失附属文件。
   - 修复：导出 JSON 补回 `properties`（保留 v1 兼容）；给原生命令增加“带 attributes/supportingFiles 复制”或让 create/import 统一接收完整结构；`exportSkill` 仅在 `scope.preset !== "goose" || entry.hostManaged` 时走原生导出，其余走 `conn.exportSkill`；补导出→导入往返保留字段与附属文件、goose 非 Host 层导出测试。

4. **P2 · 集合包导出遍历所有技能（含只读/插件/内置/RPC 层），任一不可导出即整体失败** — `ui/src/components/settings/BundleSettings.tsx:55-59`、`:89-139`
   - 现象：`exportBundle` 对 `listSkills()` 全量调用 `exportSkill`，不区分 `writable`/`hostManaged`/来源层。goose 预设下存在插件、内置或只读全局技能时，`exportSkill` 路由错误或抛错会使整个集合包导出失败；导入端没有预览/确认，仅校验哈希完整性（非签名），远程 catalog 内容直接逐条写入技能与配方。
   - 修复：只导出可导出条目并在结果中列出跳过原因；对只读/非 Host 层明确禁用；导入前增加逐项预览（名称、frontmatter 风险字段、是否覆盖）；补只读/插件技能共存时的导出测试。

5. **P2 · 探测工作区在 Windows 大小写/尾点重名时被随包技能覆盖** — `apps/desktop/src-tauri/src/skill_probe.rs:66-75`、`:213`；`skill_pack.rs:165-174`
   - 现象：`prepare_probe` 先以 `safe_skill_dir(name)` 创建草稿技能目录，再调用 `write_probe_pack(workspace, &safe_skill_dir(name))`；后者只用 `name == skip` 精确比较。草稿名为 `Plan`/`PLAN`/`plan.` 时，Windows 文件系统与随包 `plan` 目录等同，随包内容覆盖草稿；探测随后测试的是随包技能，返回可疑的“未加载/错误结论”。测试只用精确 `"plan"` 覆盖跳过分支。
   - 修复：按与 Windows 一致的规范化（小写、去尾点/尾空格）比较，或先写随包技能再写草稿并对目录冲突报错；补 Rust 测试覆盖大小写与尾点变体。

6. **P2 · 技能设置页在后端/工作区切换后不刷新，保存/复制后“被覆盖的技能”停留在旧数据** — `ui/src/components/settings/SkillSettings.tsx:319-322`、`:414-416`、`:1439-1440`；`useNativeSkillScope.ts:20-26`
   - 现象：加载 effect 依赖只有 `[disabled, nativeMode]`。切换工作区、或从 goose 切到 claude-code 等任意两个“原生模式都为真”的预设时，依赖不变，列表不重新加载；`useNativeSkillScope` 已算出含 workspace/activeId/generation/incarnation 的 key 却未传入依赖。`save()` 与复制提交只更新 `skills` 与锁，不更新 `layers`，只有 `remove()` 调完整 `refresh()`，导致重命名/新建后“被覆盖的技能”区块陈旧。另改名冲突检查只在新建分支执行（`:343-353`），编辑时把项目技能改名为已有全局技能名可绕过冲突，制造新的同名覆盖。
   - 修复：effect 依赖加入 `workspace`/scope key/`backendStatus`；保存与复制后统一刷新 `skills`+`layers`+锁（或复用 `refresh()`）；改名路径复用 `skillNameConflict` 校验；补切换和后端切换的组件测试。

7. **P2 · 共享技能库 UI 不显示计划明细文件、多文件条目产生重复 key/重复矩阵行，且硬编码目标表** — `ui/src/components/settings/LibraryProjection.tsx:282-292`、`:17-20`、`:56-58`；`LibrarySettings.tsx:20-28`、`:45-52`、`:77`、`:118-145`
   - 现象：复制投影计划按文件生成条目（`<name>/SKILL.md`、`<name>/references/a.md` 等），但行 key 仅 `entry.target`，界面只显示 target、不显示 `relativeFile`：React 重复 key、多行内容相同、用户无法审阅哪个文件将更新；矩阵 `rowsForPlan` 同样每个文件一行，后端/来源重复。两个组件仍硬编码 `.claude/skills`/`.agents/skills` 与展示名/nativeSwitch，违反 `multi-backend` FR-035“UI 不再硬编码目录副本”，新增投影目标不会出现在绑定区与矩阵。`LibraryProjection` 的 `path` 只在为空时同步 workspace，切换工作区后保留旧路径，随后 IPC 因非活动工作区报错。矩阵加载时任一技能 `plan` 失败会中断整个矩阵。
   - 修复：以 `(target, relativeFile)` 为 key，按 target 分组展示可在展开中看文件级动作；矩阵按 target 聚合（保留文件明细）；从 `native_skill_targets` 派生绑定行与展示名；workspace 变化重置/跟随路径；单技能计划失败单独标注不阻塞其他技能。

8. **P2 · 团队资产导入预览与执行之间没有摘要绑定，编辑 JSON 后仍按旧计划执行** — `ui/src/components/settings/TeamAssetsSettings.tsx:85`、`:104`、`:171`、`:183-186`
   - 现象：`previewImport` 基于当时 `bundleText` 生成计划；`applyImport` 重新传入当前 `bundleText`；textarea 与选择文件只改文本，不清除 `plan`/`overwrite`。用户在预览后粘贴/修改包内容，确认的是旧计划、执行的是新包：新增路径会直接写入，冲突路径可能以未审阅内容覆盖。另 `team_assets.rs:474,499` 备份时间戳只到秒，同秒内两次覆盖导入可能互相覆盖备份。
   - 修复：任何文本变更即清空计划与覆盖勾选；或计划返回内容摘要/规范化包哈希，`apply` 校验摘要不一致即拒绝；备份目录用纳秒/随机后缀；补交互与 Rust 测试。

9. **P2 · `skill_supporting_digests` 只检查本地作用域，缺少活动工作区隔离与路径 containment** — `apps/desktop/src-tauri/src/skill_files.rs:19-28`、`:33-49`、`:67-133`；`scripts/workspace-guard-manifest.json:66`
   - 现象：该命令对调用方传入的任意绝对路径 `canonicalize` 后递归扫描最多 500 个文件/64 MiB，只要求目录含 SKILL.md；没有 `require_active_workspace`、不绑定技能根、不要求工作区信任。历史全仓审计 B8 已指出活动工作区守卫缺口，当前 manifest 仍只登记 `require_local_scope`。渲染进程可借它枚举任意目录中的相对文件名并计算 SHA-256（哈希预言机/磁盘/CPU 消耗）。
   - 修复：命令改为接收 `workspace + path/global` 或限制在已核实的技能目录根内；至少在副作用前 `require_active_workspace`，解析并校验路径位于工作区/家目录相应技能根；降低总量上限并跳过链接；同步 `workspace-guard-manifest.json` 与拒绝测试。

10. **P2 · 技能相关 Rust 命令错误为中文硬编码，英文界面原样显示；且 Library 存在中英混杂错误** — `native_skills.rs:131-162,418-473,759-826,1010-1031`；`library.rs:120-142,340-418,959`；`ui/src/errors.ts:38-130`
   - 现象：违反 CLAUDE.md“不要在 Rust 里拼用户可见文案”。`errors.ts` 只对 MCP 错误做模板本地化，技能/库/团队资产错误（如“技能目录包含符号链接或 junction”“工作区未受信任，不能投影技能”，以及英文 `"Changed since you reviewed it"`）在英文界面按原文展示，中英混杂。
   - 修复：Rust 返回稳定错误码 + 参数（或集中错误枚举），UI 通过 `t()` 映射并提供英文 key；补齐 `errors.ts`/`i18n.ts` 映射与测试；清理 Library 中的英文错误串。

### P3（8 条）

11. **P3 · 导入的 `properties.shadowed` 可让技能在主列表消失** — `native_skills.rs:1019-1027`、`:394-416`；`storeCatalog.ts:402-405`
    - 现象：`list_with_roots` 只给被覆盖的全局条目补 `shadowed: true`，不清理项目条目已有的同名属性；store 用 `properties?.shadowed !== true` 过滤主列表。导入 JSON 写入 `"properties":{"shadowed":true}` 的技能会被当作“被覆盖”隐藏。
    - 修复：读取、导入与更新时剥离/拒绝保留字段（`shadowed` 及未来内部字段），仅由分层查询动态注入。

12. **P3 · 技能名称/目录校验与 Claude Code 规则不一致；改名不迁移目录** — `native_skills.rs:418-473`、`:779-796`；`library.rs:340-347`；`docs/compatibility/claude-code-compat.md:61`
    - 现象：`validate_text` 只拦控制字符，未拦 `<`、`>`、零宽/私有区/双向控制字符、首尾/连续空格；`skill_dir_name` 与 `valid_skill_name` 允许 `.`、尾点、Windows 保留设备名（`CON` 等），与 `snapshot`/provider 校验口径不一。`update_at` 只改 frontmatter `name` 不改目录名，目录名与技能名长期不一致可能导致后端按目录名发现时表现不同。
    - 修复：抽出共享技能名校验（含 Claude/Windows 规则）；Library `valid_skill_name` 拒绝 `.`、尾点/空格与保留设备名；明确改名是否重命名目录（或至少在 UI 提示并把目录名与 name 统一）。

13. **P3 · 删除随包方法论技能后下次启动被恢复，外部目录 manifest 不清理** — `skill_pack.rs:73-76`、`:165-174`；`native_skills.rs:946-965`
    - 现象：goose 配置目录与外部全局目录里，用户通过技能设置删除随包技能后，`sync_into_skills_dir` 的 `(None, _) => true` 会在下次准备/启动时把它写回；`native_skill_delete` 也不更新所在目录的 `.siduo-manifest.json`，留下陈旧哈希。规格称这些技能“可编辑、可删除”，且用户编辑保留，但删除不持久。
    - 修复：记录删除墓碑或让删除写回 manifest（视为用户意图，不再恢复）；提供“恢复随包技能”显式入口；清理不再随包的旧条目；同步规格说明。

14. **P3 · 触发测试请求无大小上限、未做本地作用域守卫，`safe_skill_dir` 未拦保留名** — `skill_probe.rs:35-48`、`:225-374`、`:58-75`
    - 现象：`start_skill_probe` 直接使用请求中的 `name/description/content`，没有应用 `validate_text`/`validate_content` 的 1 MiB/字符限制，也不像其他技能命令那样 `require_local_scope`/校验活动工作区；`safe_skill_dir` 可生成 `CON` 等 Windows 保留名或尾点目录；远程工作区下仍可启动本地探测。
    - 修复：复用技能校验上限（并限制请求体），要求本地作用域；`safe_skill_dir` 套用保留名/尾点规则；补超限、远程与保留名测试。

15. **P3 · 调用计数 `seen` 窗口裁剪会重复计数，且仅能识别 goose 形态的技能工具名** — `ui/src/skillUsageStore.ts:42-60`；`ui/src/skillUsage.ts:3-32`；`SkillSettings.tsx:113-114`
    - 现象：`seen` 裁剪到最近 2000 条 ID，但 `counts` 永久保留；旧 ID 滑出窗口后再次扫描长转录会把旧调用重复累加。`skillHits` 只认精确 `load_skill`/`skill` 或标题中 `·` 后的名称，不识别 `mcp__...__load_skill`、Claude `Skill` 工具的其他标题格式；反馈与计数仅按名称聚合，同名不同层/后端会串统计（规格已知假设）。
    - 修复：以调用 ID 作为幂等键保存最近计数或按会话保存已处理 ID 集合（裁剪时同步扣除对应计数或改为存储 ID 集合）；从 `rawInput.name`/`skill` 字段解析名称；按 scope/路径维度可选聚合；补长转录与多命名测试。

16. **P3 · 团队资产导出对 Windows junction 口径不统一；备份同一秒可能碰撞** — `team_assets.rs:173`、`:212`、`:229`、`:474-499`
    - 现象：`collect_file`/`collect_dir` 只用 `file_type().is_symlink()` 判链接，而其他模块使用 `fsutil::is_reparse_metadata`；Windows junction 可能被静默跳过或仅因 `canonicalize` containment 报错，与 FR-004“拒绝符号链接/junction”口径不一致。导出/导入备份目录名仅到秒级。
    - 修复：统一改用 `is_reparse_metadata` 并对 junction 给出明确拒绝/跳过原因；备份目录加唯一后缀；补 Windows junction 导出用例。

17. **P3 · 共享技能库缺少规范技能管理入口，且 TECH 所述全局库未实现；投影副本可被另一入口悄然改坏** — `library.rs:20,349-354`；`ui/src/components/settings/LibrarySettings.tsx`；`docs/specs/multi-backend/TECH.md:95`；`SkillSettings.tsx`
    - 现象：`.siduo/library/skills` 只能在文件系统或团队资产包中出现；UI 只有矩阵与“投影/撤销”，不能新建/编辑/删除/导入规范技能，也没有任何自动投影或“有更新待投影”提示（`SharedLibrary` 关闭时“不自动投影”的反面并未兑现）。TECH 描述了 `~/.siduo/library/skills` 全局库，实现只有工作区路径。通过技能设置编辑一个已投影副本会把副本变成“用户修改”，之后 Library 计划永远 `Left alone`，用户此前无任何提示。
    - 修复：增加规范技能 CRUD 或“导入到共享库”；在技能列表标注 Library 托管来源并提供“编辑规范源/更新投影”；明确实现全局库或修订 TECH；可选在库变更后提示待投影数量（或提供显式一键投影全部）。

18. **P3 · goose 层合并路径规范化不完整且吞掉错误；技能锁损坏按“无锁”处理** — `ui/src/gooseSkills.ts:5-7`、`:64-80`；`ui/src/skillsLock.ts:196-223`、`:262-274`；`SkillSettings.tsx:1390-1394`
    - 现象：`normalizePath` 未剥离 `\\?\` 前缀/尾斜杠，RPC 与 Host 路径写法不同会重复而非去重；`listGooseSkillLayers` 对 native/list 错误全部 `catch` 为空数组，项目技能可能静默消失。`parseSkillsLock` 任一条目非法即整份返回 null，`loadSkillsLock` 再把读写错误一并吞掉，损坏锁无备份/提示。另技能页底部无条件声称 `user-invocable/.../agent` “已由后端执行”，`FIELD_SUPPORT` 对所有后端统一标 `enforced`，外部后端实际支持面未区分。
    - 修复：规范化 `\\?\`、UNC、尾斜杠与大小写后去重；部分失败用可见提示/日志；锁解析容错到条目级、损坏时备份并提示；按后端能力表展示字段支持（并补充 `when_to_use`、`hooks` 等真实字段）。

## 进一步优化建议

1. **统一技能资产服务层**：把“规范技能 / Host 原生技能 / goose 来源层 / 随包技能”抽象为同一套带 `source`、`managedBy`、`projectable`、`writable` 的模型；Rust 侧提供单一列表/读取/写入/导入导出；前端不再分别拼装 `listSkills` 与 `listSkillLayers` 两次 IPC（目前每次刷新都重复读 scope 与目录，且两次结果可能不一致）。
2. **导入预览与信任模型**：技能导入（单文件/URL/集合包/团队资产）统一走“解析 → 展示名称/描述/正文摘要/frontmatter 风险字段/附属文件清单 → 确认 → 写入”；对 `hooks`/`allowed-tools` 做成显式高风险标记；URL 来源默认 HTTPS 并可缓存在受控存储（当前 localStorage 以完整 URL 为键，无配额清理）。
3. **投影体验补齐**：按目标聚合计划明细（文件级可展开）；计划摘要与 UI 展示绑定；提供 Library 管理入口、托管标记与待投影提示；按事实基线逐个核实并为 Codex/Gemini/Qwen/Kimi/Qoder/CodeBuddy 增加投影目标，或明确写进“不支持”说明。
4. **测试补齐**：
   - Rust：祖先 junction + link 模式/fallback 逃逸、导入 `hooks`、探测大小写/尾点碰撞、多文件技能计划、Windows junction 团队资产导出、备份碰撞、`skill_supporting_digests` 越界/活动工作区守卫。
   - UI：工作区/后端切换刷新、保存后 shadowed 列表更新、多文件 Library 计划展示、团队资产编辑后清空计划、导出保留 properties、Bundle 只读条目过滤、从非 goose 层导出。
   - e2e：当前 `ui/e2e` 只有空的 `skills: []` 夹具，缺少技能创建/编辑/导入导出/投影的端到端路径。
5. **规格同步**：修订 `docs/specs/backend-skills`（导入 properties 策略、名称约束、错误本地化）、`skill-layers`/`multi-backend`（全局库是否保留、投影是否自动、Library 托管技能的编辑语义）、`docs/compatibility/claude-code-compat.md`（技能 hooks/导入信任说明）；`check-specs` 增加技能相关章节约束。
6. **可观测性**：技能操作（导入、投影 apply/remove、探测、随包同步）记录不含正文的审计事件（来源、技能名、目标、结果/跳过原因）；UI 对部分失败（技能锁、附属文件、单目标 Left alone）给出可展开原因，而不是仅全局一条消息。
7. **性能**：`LibrarySettings` 对每个技能串行 `library_plan` IPC，可增加单次“全部计划”命令；`listSkills`/`listSkillLayers` 合并为一次返回；`SkillSettings` 的 `listTools` 可在后端工具能力未变时缓存，避免每次切换会话重拉。

## 验证说明

审计阶段为只读；修复阶段已按 CLAUDE.md 验证矩阵运行 UI 测试与构建、Rust fmt/clippy/test 及工作区守卫检查（结果见“修复进展”）。后续若继续处理“仍待处理”项，涉及导入安全与路径的改动仍需同步守卫清单与 `scripts/presubmit.ps1`。
