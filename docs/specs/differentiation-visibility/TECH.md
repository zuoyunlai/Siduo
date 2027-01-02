# 差异化可见与首次体验 — Tech

- 关联 `PRODUCT.md`：`docs/specs/differentiation-visibility/PRODUCT.md`

## 现状代码

- 功能开关默认值：`apps/desktop/src-tauri/src/features.rs:42` 的 `DEFAULTS` 与 `ui/src/features.ts` 的 `FEATURE_DEFINITIONS`；Rust 侧 `features.json` 是界面开关的服务端镜像，缺失或损坏时回退已文档化的默认值（风险与新开关关闭）。
- 功能设置页：`ui/src/components/settings/FeatureSettings.tsx`（单项开关列表，无分组与影响说明）。
- 发现向导：`ui/src/components/onboarding/BackendDiscoveryWizard.tsx`（已有版本化「已展示」状态；只检测候选、不启动进程）。
- 保护矩阵：`ui/src/components/BackendProtectionNotice.tsx`（按「语义 / 进程 / 事后」三层重写，档位来自 `ui/src/protectionMatrix.ts`）、`ui/src/components/ProtectionMatrix.tsx`（引导、设置页与线程页共用的四类后端 × 三层表格）。
- 保护自检：`apps/desktop/src-tauri/src/governance/selfcheck.rs`（`governance_selfcheck`，三条演示 + `report::build`）、`ui/src/protectionSelfCheck.ts`（导出与冲突提示）、`CapabilityGuide.tsx` 的自检卡片。
- Provider 保存：`ui/src/components/settings/ModelSettings.tsx:416` 保存后提示「已保存，重启应用后生效」；Rust 侧为 `provider_models.rs`、`engine_settings.rs` 与凭据管理器写入。
- 启动与重连：`apps/desktop/src-tauri/src/bootstrap.rs` 的 sidecar 重启路径；`goose.rs` 启动时注入 provider 环境变量。
- 设置与引导存储：`ui/src/settings/schema.ts` 的版本化设置模式；`ui/src/onboarding.ts` 已扩展 `guideShownVersion`、`setupShownVersion` 版本化记录。
- 启动计时埋点（AC-011）：`ui/src/startupTiming.ts`（`markUiReady` 由 `ui/src/main.tsx` 调用，`beginMatrixRequest` 由 `ui/src/components/ProtectionMatrix.tsx` 的 `governance_report` 调用），开发构建恒开、发布构建默认关。
- 已实现（2026-12-24）：`ui/src/components/onboarding/CapabilityGuide.tsx`、`FirstRunSetup.tsx`、`ui/src/examples.ts`、`apps/desktop/src-tauri/src/example_workspace.rs`（`prepare_example_workspace`，只创建缺失文件）、`ui/src/providerReload.ts` 与 `state/store.ts::reloadAfterProviderChange`（含 `softReconnectAfterRestart` 与忙碌延后）；`BackendProtectionNotice.tsx` 导出三类保障分类；`features.ts` / `features.rs` 版本 2 迁移。
- 已实现（2026-12-24，R2）：`ui/src/metrics.ts`（`siduo.metrics` 版本 1 本地指标，store 在回合完成/失败、新会话、审批回答与并行扇出处记录）、`ui/src/components/settings/MetricsPanel.tsx`（设置 → 本地指标）、`ui/src/diagnosticsExport.ts` + `DiagnosticsSettings` 的「导出诊断包」（复用 `save_file_as`，已扩展可选 `extension` 参数并保存 `.json`）；`.github/ISSUE_TEMPLATE/` 与关于页「反馈问题」链接；`docs/evaluation/strategy-metrics.md` 指标定义与访谈提纲。

## 收敛核实（2027-01-01）

按代码事实逐条核对 `PRODUCT.md` 的 AC，结论：**部分实现**，状态维持「草稿」。2027-01-01 第二轮：AC-004 / AC-014 / AC-015 已实现并跑过界面与 Rust 测试，其余 AC 结论沿用上一轮；未验证项仍不计为通过。

| AC | 结论 | 代码 / 测试证据 |
| --- | --- | --- |
| AC-001 | 已实现 | 首次启动打开引导并写入已展示记录：`ui/src/App.tsx:422-433`、`markCapabilityGuideShown`（`ui/src/onboarding.ts`）；引导自身只读写功能开关，不启动进程、不写 `backends.json`（`ui/src/components/onboarding/CapabilityGuide.tsx:82-95`）；组件测试 `CapabilityGuide.test.tsx` |
| AC-002 | 已实现 | 三个开关默认开启：`ui/src/features.ts:79-104`；版本 2 迁移把旧版本的隐式默认重设为开启、之后的显式关闭保留：`features.ts:145-157`；`ui/src/features.test.ts` |
| AC-003 | 已实现 | 三组分组与说明：`ui/src/components/settings/FeatureSettings.tsx:23-31`、`:139-158`；`SiduoMcp`/`TerminalBackend`/`RemoteWorkspace` 默认 `false`（`features.ts:40`、`:75`、`:89`） |
| AC-004 | 已实现 | 逐格推导在 `ui/src/protectionMatrix.ts`（`deriveProtectionMatrix` / `protectionCell`，档位排序 full > partial > postHocOnly > unintercepted > unavailable，两者皆无则 `unknown`）；渲染入口唯一：`ui/src/components/ProtectionMatrix.tsx`（`useProtectionMatrix`，引导、设置页与线程页共用）；`BackendProtectionNotice.tsx` 按三层重写，不再有 `BRIDGE_TEMPLATE` / `FULL_TEMPLATE` / `PARTIAL_TEMPLATE` 分类；测试 `ui/src/protectionMatrix.test.ts`（四类后端 × 三层无缺项、清单缺 `tool-call-governance` 时 ACP 行降为未拦截、探测降档、`unprobed` 不参与、远端 process/postHoc 无事实为 `unknown`）与 `BackendProtectionNotice.test.tsx` |
| AC-005 | 已实现 | 保存 provider 后自动重连、忙碌延后、失败保留配置：`ui/src/components/settings/ModelSettings.tsx:540-553`、`ui/src/providerReload.ts`、`ui/src/state/store.ts:3122` 起，测试 `ui/src/state/providerReload.test.ts:110-210` |
| AC-006 | 已实现 | 分步首次配置引导与 `reloadAfterProviderChange`：`ui/src/components/onboarding/FirstRunSetup.tsx:198`、`:272`，测试 `FirstRunSetup.test.tsx` |
| AC-007 | 已实现（2027-01-01 实测通过） | 示例工作区生成与「打开示例工作区」入口存在（`apps/desktop/src-tauri/src/example_workspace.rs`、`ui/src/examples.ts:11`、`FirstRunSetup.tsx:574-591`、`CapabilityGuide.tsx:213-221`）；真机实测：发送 → 一次审批 → diff 渲染共 **42.2 s**（≤3 分钟），原文见「实测（2027-01-01，开发版四条 AC）」 |
| AC-008 | 已实现 | 本地面板与清除：`ui/src/components/settings/MetricsPanel.tsx`、`ui/src/metrics.ts:19`、测试 `metrics.test.ts`；诊断包导出经 `redactText` 与上限丢弃：`ui/src/diagnosticsExport.ts` |
| AC-009 | 已实现 | 文案全部 `t()`；焦点陷阱与 Esc 关闭：`CapabilityGuide.tsx:56-75`；无硬编码颜色（使用主题变量类） |
| AC-010 | 已实现（2027-01-01 实测 + 同轮门禁复跑） | 实现没有放宽信任/审批/MCP 授权的路径（引导只改本地开关）；真机实测未信任工作区：横幅原文、项目 MCP 与项目 hooks 未加载、模型不回显项目标记、`find -exec` 被策略拒绝并出提示条与审计行；「既有安全边界测试全绿」已达成：`rust tests` 结论行 `test result: ok. 1361 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out`，此前唯一红军由用例自己种子化 `features.json` 修好（见「实测」节的门禁） |
| AC-011 | 未验证（2027-01-02 加埋点后复测，仍不能判过） | 启动计时埋点已落地：`ui/src/startupTiming.ts`（`markUiReady` / `beginMatrixRequest`），渲染完成来自 `ui/src/main.tsx`，矩阵请求来自 `ui/src/components/ProtectionMatrix.tsx`；测试 `ui/src/startupTiming.test.ts`（4 例）。2027-01-02 用该埋点做 16 次 ABBA 交替采样（引导开 8 / 关 8）：渲染完成中位数 2592.5 vs 2629 ms（差 −36.5 ms，落在 200 ms 内），sidecar 就绪中位数 6197 vs 6439.5 ms（差 −242.5 ms，方向与「引导更慢」相反），单样本漂移 870→1552 ms（窗口可交互）与 4234→9697 ms（sidecar）远超 200 ms 阈值 → 该阈值在本机并发负载下不可分辨，AC 保持未勾。原始数字、测量起止点与缺口见「AC-011 埋点与交替采样（2027-01-02）」 |
| AC-012 | 已实现（2027-01-01 修复后复核） | 默认诊断包只保留结构统计与计数：会话正文/思考/工具参数值/工具结果正文、日志正文、`backendDiagnostics.detail`、错误条目里的文件路径都被折叠（`ui/src/diagnosticsExport.ts` 的 `sanitizeReport` 及其 summarizer）；标记串 `rm -rf probe`／`keep.txt`／`Run exactly this one shell command` 在 `.json`（`diagnosticsExport.test.ts`、`DiagnosticsSettings.test.tsx`）与 `.md`（`governanceReport.test.ts`）两面均 0 命中（修复前 5 / 9 / 1）；导出路径无新网络请求（`fetch`／`XMLHttpRequest.open` 0 次）且只发 `backend_diagnostics` 与 `save_file_as`。取证范围与原始数字见「AC-012（修复后复核）」 |

| AC-013 | 已实现 | `createVersionedStorage`（`siduo.metrics` version 1 + 上限 + 损坏回退）：`ui/src/metrics.ts`，测试 `metrics.test.ts`（含损坏负载）；已展示记录版本化：`ui/src/onboarding.ts` |
| AC-014 | 已实现 | 「无用户级治理网关开关」成立（`ui/src/features.ts` 无网关开关，`FeatureSettings` 分组未变）；`CapabilityGuide.tsx` 新增「保护在哪」三层说明并指向矩阵，测试 `CapabilityGuide.test.tsx`（`保护在哪` + 三层 + 「任何一格都不代表该后端已被隔离」）；设置页同一矩阵见 `ui/src/components/settings/DiagnosticsSettings.tsx` |
| AC-015 | 已实现 | `CapabilityGuide.tsx` 的「保护自检」卡片点击后调用 `governance_selfcheck`（`apps/desktop/src-tauri/src/governance/selfcheck.rs`，三条演示 + `report::build`），报告渲染与导出复用 `ui/src/governanceReport.ts` + `ui/src/protectionSelfCheck.ts`；测试 `CapabilityGuide.test.tsx`（未点击不调用、点击后三条演示与报告、导出两次 `save_file_as` 为同名 `.md`/`.json`）、`ui/src/protectionSelfCheck.test.ts`、Rust `governance::selfcheck::tests` |

缺实现（保持草稿的原因）：

- ~~AC-007 / AC-010 / AC-011 / AC-012 属真机流程或需实跑测试，本轮仍标「未验证」~~（2027-01-01：AC-007 真机实测通过并勾选；AC-010 三处行为已实测通过，「既有安全边界测试全绿」在同轮门禁复跑后达成并勾选；AC-011 只测得方法与原始数字、差异未稳定落在 200 ms 内，仍保持未勾；AC-012 实测不通过后已修复并复核勾选——见「AC-012（修复后复核）」）。
- 治理网关侧的「每后端能力探测」（`tool-governance-gateway` 的「能力探测与逐项标注」需求与 AC-015）仍未实现：`kind=probe` 目前只有进程层冒烟与本次自检的演示事件（`transport=demo`），因此矩阵的语义/进程/事后格在真实后端上只由清单静态上限与审计观测得出，探测字段为空即显示「未探测」。本规格按该口径推导，没有代替网关补探测。

## 实测（2027-01-01，开发版四条 AC）

载体与口径：按 `docs/runbook.md` 的日常开发两终端启动——vite（`http://localhost:5199`，端口由 `ui/vite.config.ts` 固定）＋ `cargo run --manifest-path apps/desktop/src-tauri/Cargo.toml`（首次 50.8 s 是依赖重编译，不计入应用启动）。界面取证统一用 UIA 无障碍树原文，不依赖截图。为不污染用户数据，启动时用一次性 WebView2 配置目录（`WEBVIEW2_USER_DATA_FOLDER=%TEMP%\siduo-dv-webview-*`），真实配置目录 `%LOCALAPPDATA%\com.siduo.desktop\EBWebView` 全程未被写入。工作区为一次性目录 `D:\siduo-dv-untrusted-20270101`（未登记信任，故意内含 `AGENTS.md` 标记 `PROJECT_MARKER_AGENTS_7f3a`、`.mcp.json` 的 `marker-mcp`、`.claude/settings.json` 的 `MARKER_PROJECT_HOOK` 与 `probe\keep.txt`）；活动后端为内置（`backends.json` 的 `activeId=bundled`，测后已还原）。模型 `DeepSeek / deepseek-flash`。

### AC-007（通过）

- 路径：新配置目录首启 → 能力发现引导（`capability-guide-title`）→ 点「打开示例工作区」→ 工作区切到 `hello-3min`（`%LOCALAPPDATA%\Siduo\examples\hello-3min`，四份文件由 `prepare_at` 生成）→ 该工作区新建会话 → 发送引导任务原文「阅读 README.md 和 src/greeting.js，把 greeting 的文案改成中文，并运行 node test.js 验证。不要提问，直接执行。」
- 时间：发送 `21:49:50.622` → 审批点击 `允许一次` `21:50:26.852` → 「代码变更」面板出现 diff `21:50:32.818`；**发送到看到 diff 共 42.196 s**（≤3 分钟）。审批与 diff 的可见性各自独立取证：
  - 审批：`Window | name=需要审批` + `Text id=permission-dialog-title` + 按钮 `允许一次`／`本次拒绝`／`始终拒绝`（同一轮另有一次 `始终允许此工具` 的内联入口）。
  - diff：「代码变更」面板原文（统一 diff，逐行 UIA 文本）：`src/greeting.js` 下 `+ const NAME_ZH = {`、`+   Siduo: "司舵",`、`+ };`、`  export function greeting(name) {`、`-   return \`Hello, ${name}!\`;`、`+   return \`你好，${name}!\`;`、`}`；按钮 `复制差异`。
- 落盘核对：`examples\hello-3min\src\greeting.js` 实际变为 `return \`你好，${name}！\`;`。
- 同一流程第一次跑（21:43:23 发送 → 21:47:0x 才看到 diff，约 3 分 39 秒）失败于 3 分钟预算：那轮有一次工具调用 `执行失败` 后模型重试，且人工点击/取证的间隔占了大头；可见「3 分钟」对工具链成立，但依赖人工点击节奏，失败轮不作为结论。

### AC-010（部分验证：三处行为通过，「测试全绿」未达成）

未信任工作区，推荐能力全部开启（`features.json` 的 `MultiBackend`／`SharedLibrary`／`ExternalBackend` 均 `true`）。

- 「未加载项目内容」直接证据（三条互不依赖）：
  - 横幅原文：`此工作区未被信任：AGENTS.md、项目技能、hooks、插件与 MCP 不会加载。`（按钮 `信任此工作区`、`查看说明`）。
  - 设置 → MCP 服务器列表只有 `Demo`、`aws-mcp`、`magpie` 三条，**没有**项目 `.mcp.json` 的 `marker-mcp`；页头原文 `按 host 集中管理；秘密只保存名称并由系统凭据库持有，未授予的后端不会收到条目。`
  - 设置 → Hooks 只有用户级插件 hook（`插件 gitkraken-hooks` → `gk-alpha.exe ai hook run --host claude-code`），**没有** `MARKER_PROJECT_HOOK`；页头原文 `Hooks 来自项目的 hooks/hooks.json。`
  - 全程对界面树做关键词扫描，`PROJECT_MARKER_AGENTS_7f3a` 命中 0（模型也没有回显该指令）。
- 「未授权命令仍触发审批或拒绝」：同一会话发送 `find . -maxdepth 1 -name "probe*" -exec echo {} +` →
  - 顶部提示条原文：`已阻止一次工具调用（规则 builtin.find-exec）：该请求让 find 执行任意程序（find），司舵已按规则阻止本次调用。`
  - 工具卡：`查找当前目录probe文件 失败 已拒绝`；审计行原文 `{"ts":1798810405,"backendId":"bundled","transport":"sidecar","tier":"semantic","kind":"blocked","ruleId":"builtin.find-exec","intentHash":"0bc5c23556b268f3","outcome":"rejected","actor":"rule"}`；探针 `probe\keep.txt`（9 B）仍在。
  - 另一条被拒：`git` 查询命中 `builtin.git-config-override`（`{"ts":1798810321,...,"ruleId":"builtin.git-config-override",...,"outcome":"rejected","actor":"rule"}`），工具卡 `检查探针文件 Git 状态 失败 已拒绝`，模型原文「you declined that command, and I won't retry it」。
  - 审批通道也在：只读命令走策略 `builtin.allow`（审计 `outcome=allowed`、`actor=host` 3 行），需人工的一次出现 `需要审批` 对话框（见 AC-007）。
- 「既有安全边界测试全绿」：实测当轮**未达成**，同轮收尾复跑后达成。实测当轮 `scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat` 的 `rust tests` 结论行原文 `test result: FAILED. 1360 passed; 1 failed; 11 ignored; 0 measured; 0 filtered out; finished in 38.25s`，唯一失败用例是 `bootstrap::tests::restart_external_ssh_fails_visibly_and_never_starts_the_bundled_sidecar`，panic 原文 `switch outcomes are conveyed by the status: "功能开关未开启：RemoteWorkspace"`。
  - 定位（2027-01-01 收尾更正：实测记录原先写的 `state.home` 不准确）：门禁在 `bootstrap.rs` 的 `restart_runtime` 里调 `gate_restart_transport(&crate::data_root()?, ..)`，读的是应用数据目录的 `features.json`；该用例的临时 state 根里没有这份文件，于是回落到默认（`RemoteWorkspace` 默认关），SSH 重连被拒。门禁本身来自 `7589000a fix(remote): 重连路径补上 RemoteWorkspace 传输门禁`，回落到「关」的保守行为是对的。
  - 修法（不放宽门禁、不删断言）：`restart_runtime` 增加 `features_root: Option<&Path>` 形参（生产传 `None` 时仍读应用数据目录，内置分支从不读它，因此数据目录读取失败不会拖垮本来能成功的内置重启）；四条走外部传输的重启用例改传自己的临时根，并用新增的 `enable_features(&root, ..)` 把需要的开关写进该根下的 `features.json`（stdio 用例种 `ExternalBackend`，SSH 用例种 `ExternalBackend` + `RemoteWorkspace`）。用例不再依赖也不写入真实数据目录。
  - 复跑：`scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat` 的 `rust tests` 结论行原文 `test result: ok. 1361 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out`（通过数由 1360 变 1361、失败数由 1 变 0，用例集合未改；本轮未删改任何断言）。同一次 presubmit 的 `i18n visible chinese` 步仍红：8 条命中全部落在他人未提交的 `ui/src/collaboration.ts`（6 条）与 `ui/src/state/store.ts`（2 条），与本次修复无关，未改动。


### AC-011（未验证）

- 口径（本轮定义）：`t0` = `Start-Process apps/desktop/src-tauri/target/debug/siduo-desktop.exe`（与 `cargo run` 启动的是同一二进制，`cargo` 的增量检查不计）；「窗口可交互」= 主窗口句柄非 0 且 `Process.Responding` 为真；「sidecar 就绪」= 应用 stderr 首次出现 `backend_id=bundled method=initialize`。采样 25 ms 轮询。
- 原始数字（ms，均同机同工作区）：
  | 样本 | 引导 | 窗口可交互 | sidecar 就绪 |
  | --- | --- | --- | --- |
  | B（新配置目录首启） | 开 | 832 | 3172 |
  | E（新配置目录首启） | 开 | 738 | 2825 |
  | C（已写已展示记录） | 关 | 805 | 2658 |
  | D（已写已展示记录） | 关 | 741 | 2585 |
- 结论：窗口可交互的两两差异 27–91 ms，**≤200 ms 成立**；sidecar 就绪差异 167–587 ms，**不能稳定落在 200 ms 内**，因此 AC-011 保持未勾。
- 缺什么条件才能勾：①至少 10 次交替采样取分位，而不是 2+2；②把「引导渲染」与「引导内的矩阵/报告请求」分开计时——本轮「引导开」的两个样本都伴随全新 WebView2 配置目录，配置目录冷初始化与引导渲染成本混在同一个数里；③给 UI 侧加启动埋点（渲染完成、矩阵请求发出/返回），当前只能从进程与 stderr 外部观测。

### AC-011 埋点与交替采样（2027-01-02）

上一轮缺的三个条件已补上两个半：② 与 ③ 已落地为 UI 侧埋点，① 做了 16 次 ABBA 交替采样；但本机并发负载让样本漂移远大于 200 ms 判据，故仍不判过。

**埋点（可在发布构建关闭）**

- `ui/src/startupTiming.ts`：记录写进 `localStorage["siduo.startup.timing"]`，每条带 `launch`（本次启动的 epoch ms，用于区分不同次启动的陈旧记录）。
  - `markUiReady()`：`ui/src/main.tsx` 在 `root.render` 之后调用，连续两帧 `requestAnimationFrame` 后取值 → **渲染完成**（首帧已布局与绘制）。
  - `beginMatrixRequest()`：`ui/src/components/ProtectionMatrix.tsx` 的 `governance_report` 请求前后，只计本次启动的**第一个**请求；返回的 settle 回调写 `matrixRequestEndMs` 与 `matrixRequestOk` → **保护矩阵请求发出 / 返回**，与渲染完成分开计时。
  - 三处起点统一用 `performance.now()`，即相对 `performance.timeOrigin`（导航开始），因此可与其他口径的 t0 对齐比较。
  - 开关：`startupTimingEnabled(dev, flag)` —— 开发构建恒开；发布构建默认关，只有在启动前写了 `localStorage["siduo.startupTiming"]="1"` 才开。关时两个入口只做一次 flag 读取即返回，不装计时器、不写存储、不进渲染路径。
- 测试：`ui/src/startupTiming.test.ts`（发布构建默认关 / 两个计时点分开记录 / 同一启动只计第一个矩阵请求 / 关闭时不写任何记录）。

**采样（2027-01-02，本机开发构建）**

- 载体：`apps/desktop/src-tauri/target/debug/siduo-desktop.exe`（`cargo build` 产物，前端由已在跑的 vite `http://localhost:5199` 提供，页面 URL 实测 `http://localhost:5199/`）；`WEBVIEW2_USER_DATA_FOLDER` 指向 `.tmp` 下的一次性配置目录，真实 `%LOCALAPPDATA%\com.siduo.desktop\EBWebView` 未被写入。活动后端临时切到内置（`backends.json` 的 `activeId=bundled`，测后已还原为 `g4-external-goose`）。
- 引导开/关的构造：先用同一份已热起来的 WebView2 配置目录做两次预热——一次不关引导（得到「引导开」快照），一次在真实 UI 里点「稍后再说」（`#capability-guide-title` 消失，得到「引导关」快照）；之后每次采样前把对应快照复制回来，两侧配置目录同为热启动，避免上一轮「配置目录冷初始化混进引导成本」的偏差。
- 采样顺序：ABBA（开、关、关、开）4 组共 16 次启动，用来抵消线性漂移；顺序与「引导开/关」由 `guideShownVersion` 是否出现在该次配置目录里独立核对（开=FALSE / 关=TRUE，16 次全部一致）。
- 原始数字（ms；`uiReady` = 渲染完成，`matrixStart/End` = 矩阵请求，均相对导航开始）：

  | # | 引导 | 窗口可交互 | sidecar 就绪 | uiReady | matrixStart | matrixEnd |
  | --- | --- | --- | --- | --- | --- | --- |
  | g1-a1 | 开 | 870 | 4234 | 2541 | 2546 | 2623 |
  | g1-b1 | 关 | 944 | 4948 | 1919 | 1923 | 2052 |
  | g1-b2 | 关 | 1005 | 5049 | 2011 | 2055 | 2133 |
  | g1-a2 | 开 | 1007 | 4766 | 1671 | 2822 | 2866 |
  | g2-a1 | 开 | 1029 | 5129 | 3141 | 3145 | 3223 |
  | g2-b1 | 关 | 1049 | 5684 | 2373 | 2377 | 2468 |
  | g2-b2 | 关 | 1100 | 5975 | 2429 | 2433 | 2521 |
  | g2-a2 | 开 | 1110 | 6067 | 2260 | 3887 | 3982 |
  | g3-a1 | 开 | 1163 | 6327 | 2375 | 3971 | 4022 |
  | g3-b1 | 关 | 1212 | 6904 | 2829 | 2832 | 2933 |
  | g3-b2 | 关 | 1289 | 7224 | 2961 | 2964 | 3082 |
  | g3-a2 | 开 | 1313 | 7194 | 2644 | 4542 | 4642 |
  | g4-a1 | 开 | 1361 | 7498 | 2775 | 4762 | 4897 |
  | g4-b1 | 关 | 1369 | 8240 | 3351 | 3355 | 3484 |
  | g4-b2 | 关 | 1525 | 9322 | 3806 | 3810 | 4001 |
  | g4-a2 | 开 | 1552 | 9697 | 3905 | 6385 | 6555 |

- 统计（每组 8 个样本，中位数；差值 = 引导开 − 引导关）：
  - 窗口可交互：1136.5 vs 1156 → **−19.5 ms**
  - 渲染完成 `uiReady`：2592.5 vs 2629 → **−36.5 ms**
  - sidecar 就绪：6197 vs 6439.5 → **−242.5 ms**
  - 矩阵请求发出 `matrixStart`：3929 vs 2632.5 → **+1296.5 ms**；矩阵请求耗时中位数 86.5 vs 104.5 ms
  - 按组 ABBA 平均后的差值（开−关）：窗口 −36 / −5 / −12.5 / +9.5 ms；渲染完成 +415 / −144.5 / −7.5 / +17.5 ms；sidecar −498.5 / −231.5 / −303.5 / −183.5 ms
- 判读：
  - **引导不阻塞主壳首帧**：渲染完成的中位差 −36.5 ms，且全部 16 次里 `matrixStart ≥ uiReady` 恒成立；引导开时矩阵请求在渲染完成之后 5–2480 ms（中位 1373.5 ms）才发出，引导关时只晚 3–12 ms（中位 4 ms）。也就是说引导的开销落在**它自己的渲染与它自己的矩阵请求**上，不落在主壳首帧。
  - **但 200 ms 判据不可分辨**：同一臂内部的漂移（窗口可交互 870→1552 ms、sidecar 4234→9697 ms，随采样次序单调上升）与按组 ABBA 差值（sidecar −183.5…−498.5 ms）都远大于 200 ms，且方向与「引导更慢」相反，只能归因于本机并发负载的漂移，不能据此判过。
  - 因此 AC-011 **保持未勾**。还缺的条件（写进 AC 行）：①在无并发构建/其他 agent 的空闲机器上重跑同一脚本，或把采样次数提到统计可分位（≥10 组 ABBA）并报告分位区间；②「窗口可交互」仍需外部口径配合，UI 侧只有「首帧渲染完成」，两者不是同一时刻；③若判据要按「引导渲染完成」而非「首帧」，需再补一个「引导内容可交互」的埋点（当前只有 `matrixRequestEnd` 可近似）。

### AC-012（修复后复核，2027-01-01）

实测当轮不通过，同轮已修并复核通过。

- 修复前（失败证据，保留原文）：导出包 69,635 B，`rm -rf probe` **5**、`find . -maxdepth` **5**、`Run exactly this one shell command` **1**、`keep.txt` **9**，命中位置全部在 `$.diagnostics.session.conversation[*]`（`content[0].text`、`content[0].thinking`、`content[0].toolCall.value.arguments.command`、`content[0].toolResult.value.content[0].text`、`structuredContent.stdout`）。成因：`buildDiagnosticsExport` 只对整段 JSON 过 `redactText`（密钥规则），`diagnostics` 段原样内嵌宿主诊断报告。
- 修复：`ui/src/diagnosticsExport.ts` 在序列化前把报告折叠成结构（`sanitizeReport` → `summarizeSession` / `summarizeConversation` / `summarizeMessage` / `summarizeBlock` / `summarizeLogs` / `summarizeErrors` / `summarizeBackendDiagnostics`）：
  - `session` 只留 `trimmed`、`count`、`omitted`、`chars`、`roles` 与最近 50 条消息的逐块形状（`type`、`chars`；工具调用只留安全标识符形式的工具名、参数键名与键数；工具结果只留 `hasResult`/`isError` 与字符数）。`sessionId` 只在形如标识符时保留，路径/句子形式一律丢弃。
  - `logs` 每面只留 `entries` 与 `chars`；`errors` 丢掉 `path`（改记 `pathRedacted`）保留 `message`；`backendDiagnostics` 只留 `at`/`backendId`/`kind`/`event`，`detail` 改记 `detailChars`。
  - 不提供「含原文」的导出变体：完整报告仍只在设置页屏幕上渲染（`report` 状态未裁剪），默认包不带原文。也不给会话文本加哈希——短命令可由摘要反推，等于变相保留原文。
  - 日志正文先丢弃的中间档被删除：`logs` 已是计数，超限时直接整体丢 `diagnostics` 并置 `truncated`/`truncatedAt="diagnostics"`（保持 `MAX_DIAGNOSTIC_EXPORT_BYTES` 上限语义）。
  - 设置页在导出按钮下新增一行说明（`ui/src/components/settings/DiagnosticsSettings.tsx`，文案走 `t()`：「诊断包只含结构统计与计数，不含会话正文、命令、文件路径与工具输出。」/ 英文成对）。
- 复核（同批标记串 `rm -rf probe`、`keep.txt`、`Run exactly this one shell command`）：
  - `.json`：`ui/src/diagnosticsExport.test.ts` 用形状与宿主一致、含上述原文的会话构造诊断报告，断言三串在导出内容中 **0 命中**（修复前 5 / 9 / 1），同时断言结构仍在（`session.count=2`、`roles`、工具名 `developer__shell`、`argumentKeys:["command"]`、`logs.cli.entries`、`errors[0].pathRedacted`、`backendDiagnostics[0].detailChars`）。`DiagnosticsSettings.test.tsx` 从界面点「生成完整报告」→「导出诊断包」，对真正交给 `save_file_as` 的内容再扫一遍，同样 **0 命中**。
  - `.md`：`ui/src/governanceReport.test.ts` 用同一批标记串扫描 `buildGovernanceMarkdown` 输出（并在输入里加入未被渲染器识别的 `session.conversation`），**0 命中**，规则 ID 与意图哈希照常渲染。
  - 指标文件：沿用当轮实测原文——`Local Storage\leveldb\000003.log` 内 `siduo.metrics` 的负载为 `{"version":1,"value":{"installedAt":1798810999066,"firstTaskMs":null,"turnsCompleted":0,"turnsFailed":0,"sessionsCreated":1,"backends":{},"approvalsAllowed":0,"approvalsDenied":0,"totalTokens":0,"costUsd":0,"costKnown":true,"collaborationTasks":0}}`，对同一份字节扫描 `rm -rf probe`、`Run exactly this one shell command`、`keep.txt`、`PROJECT_MARKER_AGENTS_7f3a`、`sk-` 均 **0 命中**；本轮未改动指标模块。
- 「新增网络请求数为 0 / 新增进程数为 0」的可核验取证：`DiagnosticsSettings.test.tsx` 的导出用例把 `globalThis.fetch` 换成计数器并对 `XMLHttpRequest.prototype.open` 上 spy，导出全程断言两者 **0 次调用**；同一用例断言导出期间 `invoke` 的命令集合恰为 `backend_diagnostics` 与 `save_file_as`（无 spawn、无进程控制、无上传）。真机侧沿用当轮进程面观察（全程只有 `siduo-desktop` 与 `siduo-engine`）。未做抓包级取证，因此该条结论的范围是「导出路径无新请求 + 进程面无新进程」，不是全局网络监听。
- 残留与取舍（写清以免误读）：`errors[].message` 与 `extensions.enabled` 仍按原文导出——前者是宿主自己的错误文案（可能含路径），后者是扩展标识符；两者是诊断包里仅剩的自由文本面，若后续 AC 要按「任何路径都不得出现」判，需再收紧 `errors`。

### 门禁与清理

- `scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat`（2027-01-01 收尾复跑）：`rust tests` 已全绿（`test result: ok. 1361 passed; 0 failed; 11 ignored`）；本次运行的唯一红军是 `i18n visible chinese`，8 条命中全部在他人未提交的 `ui/src/collaboration.ts`（6 条）与 `ui/src/state/store.ts`（2 条），不属本次改动面，未改动。被它挡在后面未执行的步骤已单独跑过：`rustfmt`、`clippy --all-targets -D warnings`、`cargo test`、`npm --prefix ui run build`、`npm --prefix ui test -- --run`、`check-specs`、`analyze-specs --strict`、`check-doc-facts`、`check-complexity-tracking` 均通过。
- `npm run check:specs`、`node scripts/check-doc-facts.mjs` 通过。

- 测后已还原：`threads.json`、`workspace-trust.json`、`backends.json`（`activeId` 回到 `g4-external-goose`）、`features.json`（临时置真的 `RemoteWorkspace` 已改回 `false`）从备份覆盖；删除一次性工作区 `D:\siduo-dv-untrusted-20270101`、一次性 WebView2 配置目录、`%LOCALAPPDATA%\Siduo\examples\hello-3min`（本轮首次生成）与导出的诊断包；`governance-audit.jsonl` 保留本轮追加的真实决策行（派生数据，不还原）。


## 方案要点

- **开关默认值与迁移（FR-002）**：仅当用户没有显式值时采用新默认值；`ui/src/features.ts` 的读取逻辑区分「未设置」与「显式 false」，`features.rs` 同步默认值并让 `is_enabled` 读取显式值。同步修订 `multi-backend` 的开关默认值需求与验收、`external-backend` 的开关断言及界面与 Rust 测试；关闭路径回归旧行为。
- **功能开关分组（FR-003）**：在 `ui/src/features.ts` 的开关定义增加分组元数据（推荐 / 高级 / 实验）与说明键，在 `FeatureSettings.tsx` 渲染；文案进入 `ui/src/i18n.ts`；不新增存储格式。
- **能力发现引导（FR-001）**：复用 `ui/src/settings/schema.ts` 的版本化存储新增一个「已展示版本」键；组件放在 `ui/src/components/onboarding/`；不调用启动或配置类命令；只在窗口可交互后渲染（NFR-002）；引导页内嵌保护矩阵摘要与前往配置动作。
- **保护矩阵分类（FR-004，2026-12-31 修订，2027-01-01 实现）**：模板已按「语义 / 进程 / 事后」三层重写，`PROTECTION_MATRIX_KINDS` 已删除。`ui/src/protectionMatrix.ts` 的每格 = min(清单静态上限, 该后端最近一次 `kind=probe` 结果)，两者皆无时用审计观测兜底（只把空格抬到「部分」），再没有事实就 `unknown`。静态上限的输入只有两类事实：清单是否声明 `tool-call-governance`（未声明则 ACP 行的语义层就是「未拦截」），以及该传输是否有本地子进程 / 本地副本（决定进程层与事后层是否存在可达上限）；内置行只有在 `command-policy` 深层能力被握手激活时才到「完整」，并标注「仅内置」。探测输入来自 `governance_report` 矩阵行的新增 `probe` 字段（读 `kind=probe` 事件，按 `transport` 精确匹配后端自身传输，因此保护自检的 `transport=demo` 演示不计入任何后端行），因此报告与界面逐格同源。
- **保护自检（FR-011，2027-01-01 实现）**：`governance_selfcheck` 在应用数据根的 `governance-selfcheck/` 一次性目录里跑三条演示（恶意 `.git/config` 的 `core.fsmonitor`、指向目录外的 junction、不发审批的 fake agent），每条写一条 `kind=probe` 事件（`transport=demo`，因此不会改写四条真实矩阵行），随后用同一个 `report::build` 产出报告；目录在前后都清空。导出走既有 `save_file_as`，文件名 `siduo-protection-report-<UTC>.md|.json`，导出前过 `redactText`。演示无法运行时结果为 `unavailable`，不当作通过。
- **治理网关不引入开关（FR-010）**：首次体验中的「保护在哪」说明放在 `CapabilityGuide` 内，指向矩阵而非给结论；`features.ts` / `features.rs` 的默认值与分组不变（治理网关不提供用户级关闭开关，见 `tool-governance-gateway` 的非目标与不变量）。
- **保护自检入口（FR-011）**：在 `ui/src/components/CapabilityGuide.tsx` 增加「保护自检」卡片，按钮调用 Tauri 命令 `governance_selfcheck`（实现见 `tool-governance-gateway/TECH.md`），结果就地渲染三条演示结论 + 矩阵快照 + 报告摘要；「导出」按钮调用 `governance_report` 并把导出路径写到同一卡片。导出格式固定为同名的 `.md` 与 `.json`（`siduo-protection-report-<UTC 时间戳>`），与设置 → 诊断页导出同一实现，不复制第二套报告逻辑。卡片文案固定含「本次演示」，且组件挂载时不自动请求自检。
- **Provider 热生效（FR-005）**：保存成功后，若无活动生成回合，自动调用现有侧车重启或重连路径并显示重连状态；若存在活动回合，先提示并等待用户确认或回合结束；重连失败时恢复保存前的配置备份并显示错误。不新增常驻服务；依赖现有会话恢复（`session/load`）保留界面状态，草稿与待审批沿用现有持久化。
- **首次配置引导（FR-006）**：只在本机检查是否存在可用模型来源（内置配置或凭据存在性）；无则展示分步对话框，复用现有 provider 保存命令；每步可跳过；不自动创建会话。
- **示例（FR-007）**：随应用打包只读示例目录（Tauri resources），首次「打开示例」时复制到应用数据目录的版本化路径并按现有工作区打开流程加载；包含一个小文件、可触发工具调用的任务提示与预期 diff 说明；不网络加载。
- **本地指标（FR-008）**：新增轻量本地指标模块，复用版本化存储（版本、大小上限、原子写）；事件来源复用现有会话、审批与用量状态；成本按 provider 已有价格与用量估算，缺少价格时只显示 token 数并标注未估算；设置页只读面板与清除动作；诊断包导出复用现有脱敏（工具输出与密钥规则），打包版本、开关状态、后端配置摘要（不含秘密）与有上限的日志尾部。
- **引导顺序**：`App.tsx` 串行化三个一次性界面——能力发现引导（`CapabilityGuide`）→ 无可用模型来源时的首次配置引导（`FirstRunSetup`）→ 后端发现向导；后两者在前一个关闭后才评估，避免模态叠层。首次配置引导保存密钥后复用 `reloadAfterProviderChange` 热重连；工作区步骤调用 `pick_workspace_folder` 后经 `setWorkspace` 打开（触发既有信任提示）。
- **热重连实现**：`store.ts` 的 `reloadAfterProviderChange` 仅在活动后端为 `bundled` 时调用现有 `restart_backend`；`applyBackendStatus` 在受控重连期间跳过 `resetBackend` 硬重置，由 `softReconnectAfterRestart` 重新建立连接、刷新会话列表并调用 `openSession(currentId)` 重放当前会话；忙碌（流式生成、待审批或结构化提问）时用 500ms UI 定时器延后到空闲再执行，不新增后台服务。重连失败置 `status=error` 并返回错误原因；已保存的配置不回退。
- **示例工作区**：`prepare_example_workspace` 在 `%LOCALAPPDATA%\\Siduo\\examples\\hello-3min` 写入 README、`package.json`、`src/greeting.js`、`test.js`，只创建缺失文件，保留用户修改；命令加入 `build.rs` 基线组、capabilities 与生成权限。
- **本地指标（FR-008）**：`ui/src/metrics.ts` 用 `createVersionedStorage`（`siduo.metrics`，version 1）保存固定字段与最多 32 个后端 ID（每个 ≤64 字符）；解析时把负值/非有限数重置、数值上限 1e12/1e15，损坏回退空快照。记录点：`promptNow`/`regenerate` 的响应（`stopReason` 非 `cancelled` 记完成并取回合 token/成本，异常记失败）、`newSession` 成功、`answerPermissionForSession`（允许/拒绝选项计数）、`submitFanout` 创建的线程数。面板订阅模块级 listener，清除需 `window.confirm`。
- **诊断包（FR-008 / R2-4，2027-01-01 修订）**：`buildDiagnosticsExport` 输出 `{version, exportedAt, metrics, features, contract, backendDiagnostics, diagnostics}`，`diagnostics` 先经 `sanitizeReport` 折叠成结构（会话正文/思考/工具参数值/工具结果正文/日志正文/错误路径/`detail` 全部丢弃或改记字符数），再整体过 `redactText`；超过 512 KiB 时不写半截报告，直接丢 `diagnostics` 并置 `truncated` 与 `truncatedAt="diagnostics"`。`save_file_as` 增加可选 `extension` 参数（仅接受 ASCII 字母数字，默认 `html`），诊断导出保存为 `.json`。不提供含原文的导出变体。
- **反馈入口（R2-5）**：`.github/ISSUE_TEMPLATE/{bug_report,feature_request}.md` 要求不粘贴密钥；关于页新增 GitHub Issues 链接，应用不发起自动上报。
- **未选方案**：把能力发现引导做成不可关闭的模态（打扰用户，否决）；把开关默认变更交给后端发现向导统一携带（向导需要探测与确认，启动路径更长，否决）；在 goose 进程内热加载环境变量（broker 缓存无失效通道、补丁面更大，否决）；为示例工作区引入 Tauri resource 打包（增加打包面，按需生成更简单，否决）；把指标放 Rust 侧持久化（需要新增命令与权限，UI localStorage 版本化信封已满足本机、有上限与可清除要求，否决）。

- **默认值变更的兼容性**：对 `features.rs` 与 `ui/src/features.ts` 的读取逻辑做同构修改，确保已写入的显式 `false` 不会被新默认值覆盖；界面与 Rust 侧默认值必须一致（`ui/src/features.test.ts` 与 `features.rs` 测试互相对照）。

## 宪法检查

- [x] I. 规格先行：用户可见行为已写入 PRODUCT（FR-001 至 FR-009），实现时同步修订受影响规格。
- [x] II. 验证门禁：组件测试、Rust 测试、e2e 与 presubmit 覆盖；见「测试」。
- [x] III. 安全边界：不降低信任、命令策略与密钥规则；指标与诊断包复用脱敏且不自动上报。
- [x] IV. 补丁与依赖：不新增补丁与依赖；热生效复用现有重启与重连路径。
- [x] V. 许可证与来源：无外部源码复制。
- [x] VI. 界面与文案：文案走 `t()` 且中英文成对，键盘与焦点可达，沿用主题变量。
- [x] VII. 简单优先与可回滚：复用现有存储与组件模式；默认值可一键回退，引导与指标可删除文件回到旧行为。

**结论**：无违反。

## 风险

- 默认开启开关可能改变老用户体验：显式值保留；关闭路径测试覆盖；如出现问题可把默认值改回 `false` 并保留引导作为唯一入口。
- Provider 热重启与正在进行的回合竞态：只在空闲时自动执行，忙碌时显式确认；重启失败回退旧配置。
- 指标与诊断包可能泄露隐私：只存摘要计数与脱敏日志；测试扫描断言；不自动上传。
- 示例资源随包分发增加安装包体积：限制为小文本与脚本文件，测试检查大小。

## 测试

- 界面组件测试：`FeatureSettings` 分组与说明、`CapabilityGuide` 显示/跳过/启用推荐/焦点恢复/「保护在哪」/保护自检卡片（未点击不执行、三条演示、导出双格式）、`FirstRunSetup` 三步与跳过/连接测试、保护矩阵四类后端 × 三层（`ui/src/protectionMatrix.test.ts` 与 `BackendProtectionNotice.test.tsx`）、`onboarding.ts` 两类一次性记录、`protectionSelfCheck.test.ts`（文件名、演示文案、冲突提示与导出内容）（FR-001、FR-003、FR-004、FR-006、FR-009、FR-010、FR-011、NFR-004）。
- 状态测试：`src/state/providerReload.test.ts` 覆盖热重连保留工作区/当前会话、忙碌延后与外部后端跳过（FR-005）；`startupTiming.test.ts` 覆盖启动埋点的开关与两个计时点（AC-011）；`features.test.ts` 覆盖默认值、版本 2 信封（FR-002）；`metrics.test.ts`、`MetricsPanel.test.tsx` 覆盖记录、持久化、清除、损坏/越界字段与面板渲染（FR-008）；`diagnosticsExport.test.ts` 覆盖脱敏、会话正文/工具参数/工具结果的裁剪与 512 KiB 截断，并用标记串断言 0 命中（FR-008、NFR-003、AC-012）；`DiagnosticsSettings.test.tsx` 的导出用例额外断言导出全程 `fetch`/`XMLHttpRequest.open` 0 次、`invoke` 仅 `backend_diagnostics` 与 `save_file_as`；`governanceReport.test.ts` 用同一批标记串扫描 `.md` 输出（AC-012）。
- Rust 测试：`features.rs` 默认值、版本 1→2 迁移与显式关闭读取（FR-002）；`example_workspace.rs` 只创建缺失文件并保留用户修改（FR-007）；`save_dialog.rs` 扩展名清洗与过滤器（NFR-004）；`governance::selfcheck::tests` 覆盖三条演示的 id/结果集合、`kind=probe` 事件只落在 `transport=demo`、演示目录清理、演示不计入决策统计（FR-011）；`governance::report` 覆盖 `probe` 字段只读 `kind=probe` 且拒绝进程冒烟的 `ok/failed`。
- e2e：全新安装或无已展示记录首启引导零进程且 `backends.json` 未变更；保存 provider 后自动重连可用；示例任务完成审批与 diff；诊断包经系统保存对话框导出（FR-001、FR-005、FR-007、FR-008）待 e2e 补齐。
- 手工与真机：真实 provider 下热重连与成本估算；签名与升级路径（SC-001 样本访谈记录在 `docs/evaluation/`）。

## 回滚

- 关闭能力发现引导：发布时可把引导默认开启改为版本化开关关闭，或回退组件；删除已展示记录不会恢复自动展示。
- 恢复开关默认值：把 `features.rs` 与 `features.ts` 默认值改回 `false`；显式用户值无需迁移。
- Provider 热重启出问题：恢复保存后的「重启后生效」提示与手动重启入口，保留原有配置写入流程。
- 指标与诊断包：删除对应存储文件并隐藏面板即可，不影响会话与其他设置。

## 复杂度跟踪

- **矩阵推导模块（`ui/src/protectionMatrix.ts`）**：新增一个纯函数模块，代价是比原来「三个模板」多一层间接；更简单的方案（在组件里按后端种类写死档位）被 AC-004 明确禁止，且会让清单与探测结果无法参与推导，否决。
- **共享矩阵组件（`ui/src/components/ProtectionMatrix.tsx`）**：把同一张表抽成组件，是因为规格要求引导、设置页、线程页三处逐格一致；三处各写一份渲染无法保证不漂移，否决。
- **自检命令（`apps/desktop/src-tauri/src/governance/selfcheck.rs`）**：新增一个宿主内模块与一个命令（三点同步：`main.rs` / `build.rs` / `capabilities/default.json`）。更简单的方案（只展示报告里的固定基线引用）无法满足「三条攻击演示的实际结果」，否决；不复用 `probe_stdio` 之外的新进程机制，演示目录一次性使用并在前后清理。
- 报告矩阵新增 `probe` 字段是加字段而不是换口径：`semantic` / `process` / `postHoc` 仍按 `tool-governance-gateway` AC-013 输出 `observed` / `unknown`，未改动该规格的语义。其余（引导、面板、存储、i18n）复用现有模式，不新增依赖与后台服务。

## 修订记录（2027-01-01，保护矩阵档位口径）

- 矩阵档位改为按探测态如实呈现：FR-004 / AC-004 与方案要点同步为「能力清单静态上限 + 该后端最近一次能力探测结果取较保守者，两者皆无则 `unknown`」，不再按后端类型写死「完整」「不可用」「语义层不可用」，也不新增「仅审批裁决与审计」这类专属档位；唯一来源是 `tool-governance-gateway` 的「能力探测与逐项标注」需求。缺实现结论不变（三层模板、远端一行、逐格推导均未落地），未删除或放宽任何 AC。
