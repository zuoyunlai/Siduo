# 修订执行台账（对应 2026-12-27 全仓审计）

- 依据：[审计报告](2026-12-27-code-audit-report.md)、[修复计划](2026-12-27-remediation-plan.md)
- 开工基线：main `9284657`（工作区干净）
- 规格先行：按宪法 I 先改 `docs/specs/`，再改实现
- 说明：执行期间另一个会话在同一仓库提交了 3 个与本批无关的提交（`df57caf` composer、`9f08131` theme 参数名、`07130fb` theme 契约测试），本台账只记录本批修订；其中 `9f08131` 一度覆盖掉了 `theme_fetch.rs` 的重定向校验草稿，已在本批中重新实现

## 逐条状态

| 报告条目 | 级别 | 状态 | 处置 |
| --- | --- | --- | --- |
| 1 · update.ts 4 处中文错误文案 | P1 | **已修** | 4 条文案入 `ui/src/i18n.ts` EN 表；`ui/src/update.ts` 用 `translate()`（HTTP 状态用 `{status}` 参数）；`ui/src/update.test.ts` 补英文界面断言 |
| 2 · App.tsx 截断标记 `[内容已截断]` | P1 | **已修** | 改走 `t("[内容已截断]")`，EN 条目已补；`truncatedMarker` 随语言变化进入回调依赖 |
| 3 · highlight.ts rejected promise 永久缓存 | P2 | **已修** | 失败时按语言删除缓存条目再 rethrow；新增 `ui/src/highlight.test.ts`（首次失败后重试成功） |
| 4 · MarkdownMessage img 无 scheme 校验 | P2 | **已修（按规格收紧为不渲染远程图）** | 新增 `safeImageSrc` + `safeUrlTransform`：只放行本地与 `data:image/`，http/https 等远程地址不渲染；`MarkdownMessage.test.tsx` 改为「本地图可渲染 / 远程图不渲染 / 内联图可渲染」 |
| 5 · update.ts race 悬挂 invoke 与未清理定时器 | P2 | **已修** | 抽出 `checkNativeUpdate`：`finally` 清定时器；对迟到结果预挂 `.catch` 避免 unhandled rejection；`update.test.ts` 补超时与定时器清零用例 |
| 6 · store.ts closedSignal 时序脆弱 | P2 | **已修（含测试语义修正）** | 在调用 `conn.prompt()` **之前**捕获 closed 信号，存在才加入 race，去掉 `?? Promise.resolve()` 兜底。原同步断线测试固化了「断线被当成成功返回」的旧行为，已改为断言 `status === "error"` + 错误文案，与异步断线路径一致 |
| 7 · companion.ts postMessage `"*"` | P2 | **已记录（按审计建议保留）** | iframe 为 `sandbox="allow-scripts"` 不透明源，读不到父页 origin，`"*"` 是唯一可达目标；接收侧已校验 `event.source === iframe.contentWindow`。在 `ui/src/companion.ts` 增加注释说明，未改行为 |
| 8 · workspace_watch 缺活动工作区校验 | P2 | **已修** | `watch_workspace` 补 `require_active_workspace`；结构测试断言校验先于 `watch(` 调用 |
| 9 · list_hooks / list_claude_agents 缺校验 | P2 | **已修** | 两处补 `require_active_workspace`；同上结构测试覆盖 |
| 10 · open_path / reveal_path 口径 | P2 | **部分已修（实施订正）** | 逐个调用点核对后：`open_path` 加「目标必须落在活动工作区根内」（`require_within_active_workspace` + `path_is_within`，按目录边界比较防 `root` 与 `root-sibling` 误判，含 3 条单测）；`reveal_path` **不加**工作区约束——设置页用它定位 `gooseHome` / `dataDir` / `sidecarLog` 等工作区外目录，加了会打断「后端目录/数据目录/日志」三个按钮。仅修 `/select,` 引号形式与 `\\?\` 前缀处理（`explorer_select_arg` / `explorer_path` + `raw_arg`） |
| 11 · theme_fetch 重定向不校验（SSRF/降级） | P2 | **已修** | 改为 `Policy::none()` + 手动跟随：初始地址仍按 `validate_theme_url`（https 或回环 http 供开发）；每一跳 `redirect_target` 要求 https、无凭据、非回环/内网，`ensure_public_host` 解析并 pin 地址防 DNS rebinding，最多 4 跳。复用 `skill_collection.rs` 的 `is_blocked_host` / `ensure_public_host`（改为 `pub(crate)`）。新增 2 条测试覆盖 http 降级、回环/私网跳转、初始回环 http |
| 12 · sidecar 监控线程锁中毒即退出 | P2 | **已修** | `main.rs` `spawn_sidecar_monitor` 的 `Err(_) => return` 改 `continue`，注释说明后果（端口陈旧、票据转发到被复用端口） |
| 13 · build-goose.ps1 补丁未做行尾归一化 | P2 | **已修** | 新增共享 `scripts/patch-eol.ps1`（`Get-NormalizedPatchFile`，CRLF→LF、UTF-8 无 BOM、只写 `.build` 临时副本）；`build-goose.ps1` 与 `check-patch-compat.ps1` 共用；`.gitattributes` 加 `* text=auto` + `*.patch text eol=lf` |
| 14 · 评测转录默认写入被跟踪目录 | P2 | **已改默认值 + 忽略规则（未动已入库日志）** | `run-provider-matrix.ps1` 默认 `OutDir` 改为 `eval/provider-matrix`；`.gitignore` 加 `docs/evaluation/**/m2-runs/`；已入库的 36 个 `.log` 未删除、未 `git rm --cached`（是否清出索引待维护者决定）。同时去掉了该脚本开头的 BOM |
| 15 · dependabot 只配 actions；npm 无漏洞门禁 | P2 | **已修** | `.github/dependabot.yml` 增加 npm（`/ui`）与 cargo（`/apps/desktop/src-tauri`）weekly；`ci.yml` 在 `npm ci` 后加 `npm audit --omit=dev --registry=https://registry.npmjs.org`（本地镜像不实现 audit 端点） |
| 16 · test-goose-patches 不校验过期树 | P2 | **已修** | 脚本开头校验 `.build/goose` HEAD == `build-goose.ps1` 的 pin commit，并要求 `.build/patch-chain.json`（由 `build-goose.ps1` 在应用补丁后写入 commit/tag/各补丁 SHA256）与当前 `patches/goose/*.patch` 一致，否则报错提示先重建 |
| 17 · main.rs unwrap_or_default 死分支 | INFO | **已修** | 改 `match`：Ok 取值，Err 弹窗后 `exit(1)`，去掉不可达的 `unwrap_or_default` |
| 18 · generate_token OsRng expect panic | INFO | **部分已修** | 新增 `goose::try_generate_token() -> Result<String, String>`，启动路径 `initialize_backend` 改走可失败版本（`?` 进错误通道）；`generate_token()` 保留为 `try_generate_token().expect(...)` 包装，其余约 35 个非启动调用点暂不改签名（避免全仓签名扩散），后续可逐步迁移 |
| 19 · store 错误/通知中文字面量依赖字符串约定 | INFO | **已加守卫（做法 B）** | `ui/src/i18n.test.ts` 新增守卫：扫描 `store.ts` 中 `error:` / `notice:` 的中文字面量，要求每个都有英文条目；补齐了 7 条缺失的 EN 条目（只读连接无法创建会话/发送消息、连接已断开请重连、请先启动终端托管后端等） |
| 20 · 命令面板 i18n 豁免说明 | INFO | **已补文档** | `CLAUDE.md` i18n 约定下增加两类豁免说明（语言切换入口显示目标语言；渲染端统一 `t(command.title)`） |
| 21 · 过时 `#[allow(dead_code)]` | INFO | **已修** | 核实后 `secrets.rs` 4 处与 `platform.rs` 1 处函数均已被调用，删除过时属性与注释；clippy 无新告警 |
| 22 · fork 上游信任模型 | INFO | **已补文档** | `docs/runbook.md` 镜像与离线边界后增加「上游信任模型」：硬编码 fork、tag↔pinned commit 双向校验、升级 pin 的要求 |
| 23 · release.yml `contents: write` 在顶层 | INFO | **已修** | 顶层降为 `contents: read`，`installer` job 单独 `contents: write` 并注释 |
| 24 · check-redaction-parity 补丁侧子串假绿 | INFO | **已修** | 改为从补丁 `r"(?x) ... | ..."` 模式块逐行提取 alternatives，与 rust↔ui 提取结果逐项相等比对；实跑 `redaction patterns consistent: 10` exit 0 |
| 25 · 生产 CSP localhost / unsafe-inline | INFO | **仅记录，未改** | 桌面场景可接受，维持现状 |
| 26 · vitest jsdom 每文件重建 | INFO | **未做（延后）** | 属性能优化，改 pool 有隔离语义风险，本批不动，留作后续独立验证 |
| 27 · 评测目录与「评测只留本地」 | INFO | **同 14** | 默认输出已出库；历史已入库日志未清理 |

## 核证台账（实施过程中被推翻/修正的结论）

1. **reveal_path 是否加活动工作区约束**：审计原建议「open_path/reveal_path 都要求落在活动工作区内」只对一半。`open_path` 调用点都是工作区内文件，可加；`reveal_path` 被 `SettingsDialog` 用来定位 `gooseHome` / `dataDir` / `sidecarLog`（全在工作区外），加约束会破坏诊断目录入口。已在报告 §10 加「实施订正」并仅对 open_path 加约束。
2. **fetch_theme_url 参数名**：工作区一度出现把 Rust 参数名从 `url` 改为 `link` 的改动，被误判为回归；核对 HEAD 后确认 `9f08131` 已把 Rust 侧修为 `url`（与 UI 的 `{ url }` 一致，契约测试动态读取 Rust 签名并要求 payload 键为 `url`）。保持 `url`。
3. **closedSignal 的旧测试**：`chat.test.ts` 两条断线测试原断言 `status === "connecting"`，那是 `?? Promise.resolve()` 让断线被当成成功返回的副产物；修正后统一为 `status === "error"` 并断言错误文案。属于有意修正测试语义，不是放宽断言。
4. **theme_fetch 重定向校验丢失**：子代理实现的 `Policy::none()` 版本被并发提交 `9f08131` 覆盖；本批重新实现并补测试（见条目 11）。
5. **highlight.ts BOM**：子代理写文件时误加 UTF-8 BOM，已剥离（仓库约定 UTF-8 无 BOM）。

## 验证记录

| 命令 | 结果 |
| --- | --- |
| `node scripts/check-specs.mjs` | exit 0，0 findings |
| `node scripts/analyze-specs.mjs --strict` | exit 0，HIGH/MEDIUM/CRITICAL 均 0（仅 5 条既有 LOW 术语不一致） |
| `powershell -File scripts/check-redaction-parity.ps1` | exit 0，`redaction patterns consistent: 10` |
| `node --test scripts/` | exit 0，119 通过 |
| `powershell -File scripts/check-versions.ps1` | exit 0，0.5.0 一致 |
| `npm --prefix ui test -- --run` | exit 0，257 文件 / 2158 通过（原 255 / 2146，新增 12） |
| `npm --prefix ui run build` | exit 0（tsc + vite） |
| `cargo fmt -- --check` | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | exit 0 |
| `cargo test` | exit 0，964 通过 / 0 失败 / 10 忽略（原 955 / 9，新增 9） |
| `powershell -File scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat` | **未能执行**：脚本第 23–26 行检测到 `zoder-desktop` / `zoder-engine` 进程在运行即 throw（Rust 测试要复制 sidecar 需解锁二进制）。未替用户关闭正在使用的 Zoder，改为按该脚本步骤清单逐项单独执行（见下） |
| 逐项替代：`check-model-surface --strict` / `check-capabilities` / `check-backend-contract` / `check-engine-settings` / `check-patch-weight -FailOnRegression` | 全部 exit 0：`no model-visible surfaces changed`；`capabilities in sync`（211/211/211/211）；`7 deep capabilities, 53 patches attributed`；`13 keys`；`result=PASS`（新增私有补丁 0） |

### 门禁运行记录

- 未执行：完整 `presubmit.ps1`（含 e2e 与 patch 兼容）、`build-goose.ps1` 重建、`test-goose-patches.ps1 -Full`、`cargo deny check`（本机未安装 cargo-deny）。原因：`presubmit.ps1` 因 Zoder 进程在运行在第一步即被拒绝；e2e 需本机 Chrome 且耗时；patch 兼容/重建需拉取 goose 上游；cargo-deny 本机未装（CI 有执行）。`presubmit.ps1` 中除 e2e/patch 兼容外的每个步骤已逐项单独执行并通过。这些应在关闭 Zoder 后由完整 presubmit 或 CI 补齐。
- 本机 `npm audit --prefix ui --registry=https://registry.npmjs.org`：0 vulnerabilities。

## 变更文件概览

- 规格：`docs/specs/m0-tauri-acp-skeleton/{PRODUCT,TECH,TASKS}.md`（NFR-004/005/006、AC-017/018/019、T015–T018）、`docs/specs/workspace-trust/{PRODUCT,TECH,TASKS,checklists/requirements}.md`（FR-014、AC-018、T014–T015、CHK018）
- 文档：`CLAUDE.md`、`docs/runbook.md`、本台账
- 前端：`ui/src/update.ts`、`update.test.ts`、`App.tsx`、`i18n.ts`、`i18n.test.ts`、`highlight.ts`、`highlight.test.ts`、`components/MarkdownMessage.tsx`、`MarkdownMessage.test.tsx`、`state/store.ts`、`state/chat.test.ts`、`companion.ts`
- Rust：`apps/desktop/src-tauri/src/{workspace.rs, workspace_watch.rs, hooks_info.rs, claude_agents.rs, theme_fetch.rs, skill_collection.rs, main.rs, goose.rs, secrets.rs, platform.rs}`
- 脚本/CI/配置：`scripts/{build-goose.ps1, check-patch-compat.ps1, check-redaction-parity.ps1, run-provider-matrix.ps1, test-goose-patches.ps1, patch-eol.ps1}`、`.gitattributes`、`.gitignore`、`.github/dependabot.yml`、`.github/workflows/ci.yml`、`.github/workflows/release.yml`

## 追加：设置页多项卡在「加载中」（2026-12-27 20:00–20:35）

- **现象**：应用运行中打开设置，Agent、技能、工具权限、提示词等多项停在「加载中…」或显示空列表；重启后先正常、过一会儿又复现，切换分页卡顿。
- **根因**：不是设置接口失败。用 WebView2 远程调试（`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`）连上运行中的页面，暂停主线程抓到调用栈为 `DiffView → computeLineDiff`，CPU 采样中 React 渲染占满；页面当时有 41 个 DiffView、共 31124 行（单块 1300–1750 行）。`computeLineDiff` 是 O(n×m) 的 LCS 动态规划且每次渲染都重算（未 `useMemo`、组件未 `memo`），聊天区在每次状态更新 / 流式输出时都要重算十几张 2000×2000 的表，主线程被占满，`invoke` / ACP 回调排不上号，设置页的异步加载因此一直「加载中」。
- **影响**：只要当前会话包含较大的文件 diff（例如刚做过批量修订），界面在重渲染时就会卡顿甚至长时间无响应，设置页显示「加载中…」、工具权限/提示词为空。
- **处置**：
  - `ui/src/components/DiffView.tsx`：`DiffView` 包 `memo`，`computeLineDiff` 用 `useMemo([oldText, newText])` 缓存（组件自身状态切换不再重算）。
  - `ui/src/diff/lines.ts`：先跳过公共前缀（与旧回溯的语义一致，含 remove-before-add 的平局取法）再做 DP，DP 表由装箱数组改 `Int32Array`；保留 2000 行截断上限。用 3 万组随机输入比对新旧实现，输出逐字节一致；2000 行后段改动由约 50ms 降到 <1ms。
  - 测试：`ui/src/diff/lines.test.ts` 补长文件后段改动的行号/顺序与重复行平局用例；`ui/src/components/DiffView.test.tsx` 补「同输入重渲染不重算、状态切换不重算、输入变化才重算」用例。
- **验证**：`npm --prefix ui test -- --run` 258 文件 / 2185 通过；`npm --prefix ui run build` exit 0；修复后重启同一 debug 构建实测：页面空闲 CPU 3 秒 0.05s，打开设置约 216ms 出内容，切换「通用/模型/工具权限/提示词/技能/Agent」点击处理 0ms，Agent 页无「加载中…」。
- **状态**：已修复。
- **备注**：20:28 重启的实例在 20:29:14 自动续跑未完成任务（`session/prompt`），「运行中」即任务在流式输出，正是该场景触发频繁重渲染。

### 追加（二）：任务流式输出时仍卡顿 —— ToolCallCard 的 memo 被内联回调击穿（20:40–20:50）

- **现象**：修掉 DiffView 后，任务「生成中」时打开设置仍会短暂显示「未找到工具 / 加载中…」，切换分页有顿挫感。
- **取证**：用 `performance.measure` 打点统计流式期间 React 每次渲染耗时：`ChatPane` 10 次渲染共 2906ms（平均 ≈290ms/次），每次渲染里约 **361 个 `ToolCallCardComponent` 全部重渲染**（3617 次 / 10 次）；`PerformanceObserver('longtask')` 录到连续多个 450–580ms 长任务。
- **根因**：`ToolCallCard` 虽然是 `memo(...)`，但 props 里的回调每次渲染都是新引用——`ChatPane` 给每张卡片传 `onAlwaysAllow={() => onAlwaysAllowTool(item.toolName!)}`（每渲染新建），`App` 又给 ChatPane 传 `onPreviewTool={(port) => void startPreview(port)}`、`onAlwaysAllowTool={(toolName) => …}`、`onUndoFiles={() => …}`（每次 App 渲染新建）。流式输出每个 chunk 触发重渲染时，整个会话几百张工具卡片的浅比较全部失败 → 全部重渲染 → 每轮 ~300ms + 提交 ~150ms。设置页的数据请求只是被这些长任务拖慢（`tools/list` 请求其实已发出并在 1–3s 内返回；`AutonomySettings` 在响应到达前显示「未找到工具」、`ExtensionSettings` 显示「加载中…」）。
- **处置**：
  - `ui/src/components/ChatPane.tsx`：用 ref 保存最新 `onAlwaysAllowTool`，并按 `toolName` 缓存稳定的 `() => void` 处理器，`onAlwaysAllow` 不再每渲染新建闭包。
  - `ui/src/App.tsx`：`onAlwaysAllowTool` 用 `useCallback([setToolPermissions])`；`startPreview` / `undoLastTurnFiles` 通过 ref 转发，`onPreviewTool` / `onUndoFiles` 变成稳定引用（`useCallback` / `useMemo`）。
- **验证**：修复经 Vite HMR 生效后同一会话实测：`ChatPane` 399 次渲染共 3813ms（≈9.5ms/次），`ToolCallCardComponent` 仅随变化的卡片重渲染（3946 次 / 399 次 ChatPane 渲染，修复前 ≈361 次/次）；长任务从 450–580ms 降到 60–180ms；打开「设置 → 扩展」到加载完成 0.6s 内（显示 4 个可用扩展），`npm --prefix ui test -- --run` 258 文件 / 2185 通过，`npm --prefix ui run build` exit 0。
- **状态**：已修复（本地提交，未推送）。

### 追加（三）：同类渲染陷阱排查（20:50–21:00）

- **方法**：① 代码扫描：4 个 `memo(...)` 组件（`DiffView`/`MarkdownMessage`/`MessageBubble`/`ToolCallCard`）的调用点、zustand 选择器是否返回新对象、`useSyncExternalStore` 快照、effect 依赖里的 `on*` 回调 / `t`、每渲染的 `JSON`/`sort`/数组操作、定时器；② 在运行中实例用 CDP 在 React `dispatchSetState` 下断点抓调用者。
- **发现并修**：
  1. `SessionList` 的远程搜索 effect 依赖 `onSearchSessions`，而 `App` 传的是内联箭头 `(query) => searchSessions(query)`——每次 App 渲染都产生新引用，effect 每次都重跑并调用 `setRemote(null)`。已把 App 侧的 `onSearchSessions` 改为 `useCallback([searchSessions])`（`searchSessionsHandler`）。
  2. `TerminalBackendPanel` 每 750ms 轮询一次，无条件 `setProfiles`/`setChatTargets`/`setSelectedProfileId`/`setTerminal`/`setStatus`/`setRawOutput`（全是新数组/新对象）→ 每 tick 重渲染面板。改为先拼 `stamp`（JSON）与 `lastPoll` 比较，数据没变就整个跳过所有 setState；`selectedProfileId` 改为按当前闭包值计算有效 id 后再提交。
- **已核查、判定无害（不改）**：
  - `MessageBubble` / `MarkdownMessage` 的 props：文本/回调引用稳定，memo 有效（流式期间只重渲染变化中的气泡）。
  - 其余 effect 依赖 `t` / `on*` 的 6 处（`useAppEffects.ts:84/101`、`Composer.tsx:220`、`FilePreview.tsx:91`、`RightPanel.tsx:137/193`）：或只调用接口不回写状态，或有 ref 守卫；`updateSessionAttachments` 为 `useCallback([])` 稳定。
  - 其余 zustand 选择器（`useCapability` 的 `JSON.stringify`、`backendCapabilities` 的 registryVersion 等）返回值稳定，不会因每 3 秒的 `delegationAsks/Gates/delegatedSessions` 更新而重渲染。
  - `composerBackend` 等 `useMemo` 依赖 `t`（`useT` 每次返回新函数）会每渲染重算，但只是小数组，无可见影响；未改 `i18n.ts`（该文件正被另一会话修改，避免冲突）。
  - 聊天区 `<details>` 折叠时仍渲染 `output`/DiffView 内容（DOM 大，是内存占用而非循环重渲染），按现有测试与行为未改。
  - 各 `useAppStore` 订阅在 store 每次 `set` 时重算 selector 属正常开销（每次 `set` 2–4 次/3 秒的 delegation 轮询）。
- **验证**：`npm --prefix ui run build` exit 0；`npm --prefix ui test -- --run` 258 文件 / 2185 通过；HMR 后 CDP 断点复查 `dispatchSetState`，原先高频出现的 `SessionList.tsx` effect 调用已消失。
- **状态**：已修复（本地提交，未推送）。
