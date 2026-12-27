# Zoder 全仓审计报告（2026-12-27）

- 审计对象：`G:\Zoder` @ main `9284657`（工作区干净，无未提交改动）
- 审计范围：`ui/`（React 前端）、`apps/desktop/src-tauri/`（Tauri 2 Rust 后端）、`scripts/`、`.github/`、`patches/goose/`（静态）、依赖与配置、敏感信息面
- 审计方式：三个只读子代理分维度精读 + 主会话命令验证 + 关键发现行号抽查核验（全部与 HEAD 一致）

## 总体结论

**无 P0、无安全类 P1。** 工程质量很高：前端 XSS 面封闭（无 dangerouslySetInnerHTML / eval / raw HTML，链接有 safeHref 白名单），Rust 后端路径遍历有三层防线、密钥全程走 Windows 凭据管理器且日志统一脱敏、进程有 Job Object 防孤儿；CI 权限最小化、actions 全 SHA pin、deny.toml 依赖治理面完整。全仓密钥扫描命中的均为测试假值或参考代码，无真实泄露。

主要问题集中在三类：**i18n 漏译（2 个 P1）**、**本地命令的活动工作区校验口径不齐（Rust 3 条 P2）**、**脚本与依赖治理的小缺口（4 条 P2）**。

## 已执行的命令与结果

| 命令 | 结果 |
| --- | --- |
| `node scripts/check-specs.mjs` | exit 0（0 findings） |
| `node scripts/check-engine-settings.mjs` | exit 0（13 keys） |
| `node scripts/check-backend-contract.mjs` | exit 0（7 deep capabilities, 53 patches） |
| `node scripts/check-model-surface.mjs` | exit 0（沙箱内首次因 spawnSync git EPERM 失败，提权后通过——为 DSH 沙箱限制，非代码问题） |
| `npm --prefix ui test -- --run` | exit 0，**255 文件 / 2146 用例全过**（附带提示：jsdom 每 file 新建，可用 vmThreads 提速，属优化项） |
| `npm --prefix ui run build` | exit 0 |
| `cargo fmt -- --check` | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | exit 0 |
| `cargo test` | exit 0，**955 通过 / 0 失败 / 9 忽略** |
| `node --test scripts/` | exit 0，**119 用例全过** |
| `npm audit --prefix ui --registry=https://registry.npmjs.org` | **0 漏洞**（本地 registry 为 npmmirror，不实现 audit 端点，需指定官方 registry） |
| `cargo deny check` | **无法执行**：本机未安装 cargo-deny；CI（ci.yml）中有执行，依赖策略在 CI 兜底 |
| 硬编码密钥 grep（8 类模式全仓） | 命中均为测试 fixture（`ghp_1234…`、`AKIAIOSFODNN7EXAMPLE` 等）、node_modules、`参考/`（外部源码镜像），无真实密钥 |
| `.gitignore` 覆盖核验 | `.remember/`、`.video_agent/`、`参考/`、`eval/`、`.build/`、`.worktrees/` 均被忽略且未被 git 跟踪 |

无法完成的检查：① patch 与上游 v1.64.0 的真实可应用性（需跑 `build-goose.ps1` 完整构建，本任务限定只读+不动源码）；② actions SHA 与注释版本一致性（需联网逐个核对）；③ node_modules 深层 secret 扫描（排除项）。

## 问题清单（按严重度）

### P1（2 条）

1. **P1 · `ui/src/update.ts:60,87,92,116`** — 4 处用户可见错误文案硬编码中文且不在 i18n 表：`"更新检查超时"`、`` `检查更新失败（HTTP ${status}）` ``、`"无效的版本信息"`、`"仅桌面端支持自动安装更新"`。`SettingsDialog.tsx:596/609` 经 `errorText()`（`errors.ts:39-41`，原样返回）直接展示，英文界面用户会看到中文；违反 CLAUDE.md「用户可见字符串走 i18n.ts 中英成对」。修复：移入 i18n.ts 并走 `translate()`。
2. **P1 · `ui/src/App.tsx:880`** — 附件截断标记 `"[内容已截断]"` 硬编码，未走 `t()`，i18n 无该键；该字符串既进发给模型的 prompt 也在附件中用户可见。修复：改 `t("内容已截断")` 并补双语条目。

### P2（13 条）

**前端**

3. **P2 · `ui/src/highlight.ts:133-168`** — `highlighters` Map 缓存 promise；某语言 `createHighlighterCore` 首次 reject 后 rejected promise 永久留在缓存，该语言高亮此后全部失败直到重启。修复：`.catch` 时删除缓存条目再 rethrow。
4. **P2 · `ui/src/components/MarkdownMessage.tsx:143-152`** — `img({ src })` 无 scheme 校验（链接侧 `:65-70` 有 `safeHref` 白名单，图片侧没有）；模型输出中的 `data:`/任意远程图片 URL 可被直接加载，泄露 IP 与阅读行为；与 `exportHtml.tsx:36-45`（导出侧已禁远程图片）不对齐。修复：对 `src` 加 scheme 白名单。
5. **P2 · `ui/src/update.ts:53-62`** — `Promise.race` 超时后 invoke 仍在后台运行且结果被静默丢弃；成功路径不清理 10s 定时器（`finally` 只清 HTTP 分支，`:107-109`）。修复：成功后 `clearTimeout`，超时对 invoke 结果加忽略标记。
6. **P2 · `ui/src/state/store.ts:747-751`** — `promptWithWatchdog` 的 race 含 `closedSignal ?? Promise.resolve()`；`closedSignal` 初始为 null（`:584`），若在连接设置前被调用（`:2023` 之前）race 立即以 undefined "成功"返回，prompt 被当作已完成。当前调用路径恰好安全，属脆弱时序约定。修复：显式传参或入口断言。
7. **P2 · `ui/src/companion.ts:17-21`** — 桥接脚本 `window.parent.postMessage(..., "*")` 无 targetOrigin；接收侧（`CompanionPanel.tsx:81-88`）已校验 `event.source` 且有长度截断，风险可控。修复：加具体 origin 或注释记录理由。

**Rust 后端**

8. **P2 · `apps/desktop/src-tauri/src/workspace_watch.rs:40-52`** — `watch_workspace` 只有 `require_local_scope`（:46 实测），缺 `require_active_workspace`；同批 S11 收口的其余本地路径命令均已加。被注入的 renderer 可对任意本机目录启动监听并经 `workspace-changed` 事件回传目录结构。修复：与 S11 同口径补齐。
9. **P2 · `hooks_info.rs:367-376` / `claude_agents.rs:211-221`** — `list_hooks` / `list_claude_agents` 同样缺活动工作区比对，可读任意路径下 `.claude` hooks/agents 元数据并回显。修复：补 `require_active_workspace`。
10. **P2 · `workspace.rs:2616-2677`** — `open_path`/`reveal_path` 只验证绝对本地路径即可对任意路径 spawn explorer；`reveal_path` 的 `format!("/select,{}", path)`（:2669）把参数拼进单 arg，含空格路径在部分 Windows 版本会被 explorer 误解析。危害有限但口径不一致。修复：要求路径落在活动工作区内，`/select,` 参数拆分处理。
    > **实施订正（2026-12-27 落地时修正）**：逐个调用点核对后原建议只对一半成立。`open_path` 的调用点（`FilePreview.tsx:278`、`RightPanel.tsx:527`、`WorkspaceTree.tsx:818`）传入的都是工作区内文件，可加活动工作区根约束；但 `reveal_path` 承担了另一类职责——`SettingsDialog.tsx:538` 的 `revealPath` 被 :762/:788/:797 三处调用，路径是 `app_diagnostics` 返回的 `gooseHome` / `dataDir` / `sidecarLog`，全部在工作区之外。加活动根约束会直接打断设置页的「后端目录 / 数据目录 / 日志」三个按钮。故最终口径是：`open_path` 要求目标落在活动工作区根内，`reveal_path` 保持只挡 UNC，只修 `/select,` 的引号形式。
11. **P2 · `theme_fetch.rs:29-33`**（:31 实测 `Policy::limited(4)`）— 重定向未校验跳转目标：https→http 降级、跳内网/loopback 均放行（对比 `skill_collection.rs:107` 逐跳校验且禁降级）；"主题导入"可被 302 指到内网，形成受限 SSRF。修复：改 `Policy::custom` 逐跳 validate + 拒绝 scheme 降级。
12. **P2 · `main.rs:410-426`** — `spawn_sidecar_monitor` 在 `child.lock()` 中毒时（:415-418）`return` 永久退出监控线程，而另两个监控线程（`:313-339/:346-399`）同类错误是 `continue`。一旦其他线程 panic 且曾持锁，sidecar 死亡不再被发现，`state.port` 残留旧值，票据代理会把 UI 的 secret 继续转发到可能被复用的端口。修复：改为 continue（或 log_error 后继续）。

**脚本 / CI / 依赖**

13. **P2 · `scripts/build-goose.ps1:91-93`** — 补丁应用（`git apply --ignore-whitespace`）未做行尾归一化，而 `check-patch-compat.ps1:162-167` 专门做了 CRLF→LF 归一化并注释承认 CRLF 风险（`patches/goose/README.md:10` 明确 CRLF 补丁会被拒）。`core.autocrlf=true` 的检出上真正产出 sidecar 的路径反而可能失败。修复：应用前复用同款归一化；`.gitattributes` 加 `*.patch text eol=lf` 根治（当前 .gitattributes 仅 1 条规则，无 `* text=auto`）。
14. **P2 · `scripts/run-provider-matrix.ps1:3` + `docs/evaluation/m2-runs/*.log`** — 评测脚本默认把真实模型会话转录写入**被 git 跟踪**的 `docs/evaluation/m2-runs/`（.gitignore 只忽略顶层 `eval/`）。抽样未发现真实密钥，但属敏感面扩大的习惯性风险。修复：默认输出改到被忽略目录，或加 ignore 并移除已入库日志。
15. **P2 · `.github/dependabot.yml:1-8`** — 只配了 github-actions 生态；npm 与 cargo 无自动安全提醒，npm 侧 CI 也无任何漏洞门禁。修复：dependabot 增加 npm（`directory: ui`）与 cargo（`directory: apps/desktop/src-tauri`），或 CI 加 `npm audit --omit=dev` / osv-scanner。
16. **P2 · `scripts/test-goose-patches.ps1:21-23`** — 只检查 `.build/goose` 存在 Cargo.toml 即开始跑，不校验 HEAD 是否为 pin commit（360f14ee）或补丁链是否为当前 patches/ 状态；过期树会给出假绿。修复：开头用 build-goose.ps1 同款 rev-parse 校验。

### INFO（择要）

17. `main.rs:115-120` — `resolve_goose_binary().map_err(... exit(1)).unwrap_or_default()`：Err 分支 exit 使 `unwrap_or_default` 形同虚设，可读性陷阱。
18. `goose.rs:371-377` — `generate_token` 在 OS RNG 失败时 `expect` panic，属启动路径 panic 点（概率极低）。
19. `ui/src/state/store.ts:1138,876,1233` — store 内 `set({error/notice})` 写中文字面量，依赖「字面量 == i18n 键」的字符串约定，拼写漂移即静默失去翻译；建议抽共享常量（参照 `REMOTE_UNAVAILABLE_TEXT` 模式）。
20. `App.tsx:1989-2004` — 命令面板语言切换条目不经 `t()` 属有意设计，建议在 CLAUDE.md 注明这两类豁免，避免后续被误判漏译。
21. `secrets.rs:220/242/247/257` — 4 个 `#[allow(dead_code)]` 的 MCP secret 函数；`platform.rs:145` `parse_pid_file` 的 `#[allow(dead_code)]` 实际已被 `kill_stale_sidecar`（:661）使用，allow 可去掉。
22. `scripts/build-goose.ps1:56` — 上游硬编码为 fork `aaif-goose/goose`；有 tag→pinned commit 双向校验兜底，建议在 runbook 标注信任模型。
23. `.github/workflows/release.yml:19-20` — `contents:write` 挂 workflow 顶层，可下沉 job 级收紧。
24. `scripts/check-redaction-parity.ps1:30-31` — 第三处（补丁）用全文子串 `$patch.Contains($_)` 匹配，理论上可能假绿；rust↔ui 两处是逐模式提取比对，较强。
25. `tauri.conf.json:21-22` — 生产 CSP `connect-src` 含 `http(s)://localhost:*`、`style-src 'unsafe-inline'`，桌面场景可接受，仅记录。
26. vitest 提示 jsdom 每 file 新建（838s 环境开销），可用 `pool: 'vmThreads'` 提速。
27. 评测脚本 `docs/evaluation/m2-runs` 与「研究/评测只保留本地」的约定（CLAUDE.md）精神不完全一致，见第 14 条。

## 核实为「无问题」的重点面

- **XSS/注入**：前端无 `dangerouslySetInnerHTML`、无 `innerHTML` 赋值、无 `eval`/`new Function`/`window.open`；react-markdown 未启用 `rehype-raw`；链接白名单 + `rel="noreferrer noopener"`。
- **Rust 路径安全**：三层防线（`resolve_within` 组件校验 + canonicalize + starts_with 复核，`workspace.rs:157-195`）+ Windows 句柄级 FINAL_PATH/REPARSE_POINT 检查（`platform.rs:293-376`）；git 命令有 fsmonitor/driver 加固（`platform.rs:136-142`、`workspace.rs:2225`）；测试覆盖 junction/符号链接/竞态回滚等攻击面（955 用例可见）。
- **密钥**：全程 Windows 凭据管理器 + 恒时比较 loopback broker（`secret_broker.rs:123-135`）；日志统一 redact（`logging.rs:59-61`）；错误信息不含值；脱敏三处一致有 `check-redaction-parity.ps1` 把守。
- **CI**：所有 workflow permissions 最小化、无 `pull_request_target`、actions 全 SHA pin；release fork/PR 不可触发；缓存投毒面小。
- **依赖治理**：ui 有 package-lock 且 CI 用 `npm ci`；Cargo.lock 存在且被 check-versions 校验；deny.toml 有 yanked=deny / unknown-registry=deny / 许可白名单；npm audit 0 漏洞。
- **泄漏清理**：前端所有 addEventListener/setInterval/setTimeout 抽查均有对应清理；store 有 actionEpoch/connectEpoch/generation 三层竞态防护。
- **补丁目录**：53 个 patch 编号连续（空洞有 LEDGER 记录）、capability-map.json 全覆盖、README/LEDGER 三处计数一致。
