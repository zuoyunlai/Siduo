# Tauri + ACP M0 骨架 — Tech

- 关联 `PRODUCT.md`：`docs/specs/m0-tauri-acp-skeleton/PRODUCT.md`

## 现状代码

- `apps/desktop/src-tauri/src/goose.rs`：端口与令牌生成、隔离数据目录、配置落盘、spawn/stop sidecar。
- `apps/desktop/src-tauri/src/main.rs`：退出清理（`run_exit_cleanup`）与退出守夜线程（`start_exit_watchdog`）。
- `apps/desktop/src-tauri/src/process_util.rs`：有界回收 `reap_within`（超时/不可判定/已退出三值）。
- `apps/desktop/src-tauri/src/platform.rs`：`ManagedChild`、job 对象工厂 `job_for`/`close_job`、pid 文件兜底 `kill_stale_sidecar`。
- `apps/desktop/src-tauri/src/secrets.rs`：Windows 凭据管理器读写。
- `apps/desktop/src-tauri/src/bootstrap.rs`：返回 ACP 地址、令牌与工作目录；配对链接。
- `ui/src/acp/stream.ts`、`ui/src/acp/connection.ts`：WebSocket 到 ACP 流的封装、会话方法、权限与关闭回调。
- `ui/src/acp/transcript.ts`：会话更新到消息/工具卡/错误项的归约。
- `ui/src/theme/validate.ts`、`apply.ts`、`storage.ts`：主题校验、应用与持久化。
- `ui/src/components/`：`SessionList`、`ChatPane`、`ToolCallCard`、`PermissionDialog`、`ThemeImportDialog`、`SettingsDialog`、`StatusBar` 等。
- `ui/e2e/fake-agent.mjs`：端到端假 ACP 端点。

## 方案要点

### 2026-12-31 批次 5（FR-010 退出可靠性）

- 失效情形：清理过去只挂在 `RunEvent::Exit` 上。`tauri-runtime-wry` 在关闭路径上于主线程析构 `WindowWrapper`（wry/WebView2）之后才判定窗口集为空并派发 `ExitRequested`/`Exit`；只要那次析构卡住，`Exit` 永不到达，进程就永远不退出（窗口已消失、sidecar 仍存活）。同一线程上任何 `AppHandle::exit` 也不会被事件循环处理，因此接管必须来自独立线程。
- `main.rs` 抽出 `run_exit_cleanup(&AppHandle)`：`skill_probe::stop_all` → `SftpState::close_all` → 置 `exiting` → 有界 kill+回收 sidecar 子进程（2 秒预算）→ `kill_stale_sidecar`/`clear_sidecar_pid` → `take_proxy` drop → `shutdown_all_runtimes` → `close_job(take_sidecar_job)`。每一步都走既有的 `take_*`/幂等入口，重复调用只会看到空槽位，因此 `Exit` 与守夜线程可以各跑一次。
- `main.rs` 的 `RunEvent::WindowEvent{Destroyed}` 回调启动守夜线程（该回调在 wry 移除窗口之前派发，是卡死前唯一可靠的锚点），且只认主窗口标签 `main`：等 1 秒，若这期间没有完成退出（`exiting` 仍为假即「`Exit` 未送达」，为真即「`Exit` 已送达但进程没结束」）就跑同一套清理后结束进程；用 `AtomicBool` 保证只启动一次。守夜线程**不**去读 `Manager::webview_windows`：那会把应用管理器的窗口锁交给可能正卡死的主线程，反而让守夜线程自己阻塞；窗口作用域改由调用点的标签判断承担。
- 预算与 2 秒门禁：1 秒宽限 + 清理（正常路径为毫秒级）+ 进程退出，落在 `integrated-terminal-tabs` FR-008/SC-003 的 2 秒内；只有子进程忽略 `kill` 时才会触及 2 秒的有界回收上限，此时日志点名该步骤，job 对象关闭兜底。
- `process_util::reap_within(budget, try_wait)`：三值结果 `Exited`/`Unverifiable`/`TimedOut`，照 `remote_ssh.rs` 的 2 秒有界回收写法，替换 `main.rs` 与 `skill_probe::stop_probe` 里无界的 `wait()`。`Ok(Some(_))` 是唯一退出证据（NFR-002），其余两值由调用方记日志。
- 未选方案：只在 `Exit` 回调里加超时（拿不到回调，无效）；直接 `std::process::exit` 不清理（违反 FR-010，且 job 句柄未关时会留下孤立进程）；用 `ExitRequested` 提前接管（该事件在主窗口关闭时本来就会到达，无法区分卡死）。

### 2026-12-28 批次 4（FR-013）

- `ui/src/state/store.ts`：新增按 `(backendId, sessionId)` 作用域的 `promptGenerations` Map；`promptNow` 在插入本地用户消息前递增并记录代际，`await promptWithWatchdog` 返回、`catch` 与 `finally` 清理状态前校验代际，过期回合不再写 `status`、不再删除 `activeRunBySession`/`runningSessions`、不再调用 `drainQueue`/`notifyIdle`；`cancel()` 递增值作废旧代。检查点 `finishTurn` 仍按旧回合自身记录收尾。
- 测试：`store.test.ts` 新增“cancel 后立即发新回合、旧 prompt 迟到返回不覆盖新回合”的用例。

- 主题链接导入由桌面端命令 `fetch_theme_url(url: String)` 拉取（页面侧 `fetch` 被发布版 CSP 拦住）：命令参数名与同仓 `fetch_skill_collection` / `fetch_remote_text` 一致取 `url`，界面 `invoke("fetch_theme_url", { url })` 传同名键；参数名错位会让 Tauri 在参数绑定阶段直接失败。
- 界面侧不再吞掉底层失败原因：`fetchThemeFromUrl` 把命令返回的错误原文作为附加条目随本地化条目一起展示。

- 主进程生成令牌与端口，以子进程环境隔离 sidecar 数据目录（FR-001）。
- 传输层用一对流适配 WebSocket 帧；连接关闭与底层关闭汇入同一个只触发一次的通知（FR-006）。
- 会话更新统一经 transcript 归约，工具调用按 id 去重，`session/load` 重放走同一归约（FR-002、FR-004）。
- 权限请求只保留一个未决解析器；取消与关闭都以 cancelled 解析（FR-005）。
- 主题校验按变量前缀白名单与值白名单；递归拒绝任何层级的 `css` / `html` 键；应用前记录并移除旧键（FR-007、NFR-002）。
- 语义状态色与扩展 token：`ui/src/styles.css` 在 `:root` 与 `.dark` 定义 `--success`、`--warning`、`--info`（及 `-foreground`），并在 `@theme inline` 注册为 `--color-success` 等，Tailwind v4 据此生成 `text-warning`/`bg-success`/`border-info` 等工具类。`ui/src/theme/validate.ts` 的 `COLOR_KEYS` 扩展为包含状态色、`--chart-1..5`、`--sidebar-primary`/`--sidebar-primary-foreground`/`--sidebar-ring`；`--border-width`、`--letter-spacing` 按长度校验，`--tracking-*` 额外接受 `calc(var(--tracking-normal) ± N(em|rem))` 这一固定派生形态，`--shadow-color`/`--shadow-opacity`/`--shadow-blur`/`--shadow-spread`/`--shadow-offset-x`/`--shadow-offset-y` 按各自值形态校验；`--letter-spacing` 由 `apply.ts` 写到 `body.style.letterSpacing`（并随主题移除）。所有提示类组件（保障范围、工作区信任、护栏、会话状态等）的警告/成功/信息色改为语义 token（FR-007、FR-012）。
- 更新检查的错误文案集中在 `ui/src/update.ts`：文案键与英文条目放在 `ui/src/i18n.ts`，抛出时用 `translate()` 取当前语言，避免错误信息固定为中文（NFR-004）。附件截断标记同理，改走 `t()`。
- 主题链接抓取的重定向逐跳校验复用 `skill_collection.rs` 的 `redirect_target` 模式：`reqwest` 用 `Policy::none()` 关闭自动跳转，由代码手动跟随并对每一跳校验目标（只允许 https），避免 https 降级到 http 或跳到回环/内网地址（NFR-005）。
- Markdown 图片：`ui/src/components/MarkdownMessage.tsx` 的 `img` 组件只渲染本地与内联资源，远程 http/https 地址不渲染，与 `ui/src/exportHtml.tsx` 导出侧「Markdown 图片不渲染」的既有策略一致（NFR-006）。
- 模式与模型下拉来自服务端返回的配置项，切换后以响应覆盖（NFR-003）。
- 未选方案：让前端直连 sidecar 端口；这会暴露密钥并绕过主进程的生命周期管理。

## 宪法检查

- [x] I. 规格先行：聊天、恢复、工具卡、审批、主题与配对行为已写入 PRODUCT。
- [x] II. 验证门禁：单元测试、组件测试与假端到端用例覆盖主要路径。
- [x] III. 安全边界：sidecar 仅本机绑定；Key 只存凭据管理器；主题变量白名单校验。
- [x] IV. 补丁与依赖：本切片无 goose 补丁；新增依赖为计划列明的 ACP SDK 与 WebSocket 握手摘要用的 `sha1` crate（见复杂度跟踪）。
- [x] V. 许可证与来源：未复制外部源码。
- [x] VI. 界面与文案：新增文案走 `t()`，中英文成对；交互状态含加载、错误与禁用。
- [x] VII. 简单优先与可回滚：复用现有组件与存储模式，关闭主题导入即可回退。

**结论**：无违反。

## 风险

- 权限与取消存在竞态，必须保证未决请求只解析一次。
- sidecar 崩溃或端口占用会留下孤儿进程，需要退出钩子与端口检查。
- 退出事件可能不到达：主线程在 wry/WebView2 析构中阻塞时事件循环不再推进，只能由独立守夜线程接管；守夜线程判据是「主窗口 `main` 已销毁 + 1 秒内没有完成退出」，新增窗口或改成多窗口时必须同步复核该判据。
- 主题白名单收紧可能拒绝合法上游主题；只能整体拒绝，不能部分应用。

## 测试

- `ui/src/acp/stream.test.ts`、`connection.test.ts`：帧解析、权限默认取消、关闭只触发一次（FR-005、FR-006）。
- `ui/src/theme/validate.test.ts`、`apply.test.ts`、`storage.test.ts`：非法输入拒绝、旧变量移除、损坏存储回退（FR-007、NFR-002）。
- `ui/src/state/*.test.ts`：流式、恢复、审批与取消竞态（FR-002、FR-003、FR-005）。
- `ui/e2e/m0.spec.ts`：流式文本、工具卡、权限允许、主题导入（SC-001）。
- `process_util.rs`：`reap_within` 的「子进程正常退出」「永不退出→`TimedOut`」「`try_wait` 报错→`Unverifiable`」三条路径。
- `bootstrap.rs` 的源码钉住测试：`main.rs` 仍在 `WindowEvent::Destroyed` 上启动守夜、`Exit` 与守夜共用 `run_exit_cleanup`，且清理仍含 `shutdown_all_runtimes`/`close_job`（防回归到只靠 `Exit`）。
- 手工验证（AC-010）：启动司舵并确认 sidecar 运行 → 关闭主窗口 → 任务管理器确认无 `Siduo`/`siduo-engine` 残留；再在调试构建里阻塞 `RunEvent::Exit` 分支（或断点停住主线程）后关窗，确认 2 秒内进程消失且日志出现守夜接管记录。

## 回滚

- 移除主题导入入口即可回到无自定义主题；已保存主题在读取时重新校验。
- 关闭 ACP 配对入口即可回到仅桌面模式。
- sidecar 生命周期由主进程管理，回退版本只需替换二进制。
- 退出守夜线程可单独回退：删掉 `WindowEvent::Destroyed` 的启动点即恢复「只靠 `RunEvent::Exit`」，清理与其预算逻辑保持不动。

## 复杂度跟踪

- `sha1`（RustCrypto，MIT OR Apache-2.0，0.11）：仅用于 WebSocket 握手 `Sec-WebSocket-Accept`，替换约 90 行手写 SHA-1。被拒的更简单方案是在 `ws_protocol.rs` 内保留手写实现，但需自维护密码学原语与持续评审；其传递依赖 `cfg-if`、`cpufeatures`、`digest` 均已在锁文件内，锁文件只新增 `sha1` 一项。行为由现有公开向量与 RFC 6455 握手测试锁定，无用户可见行为变化。

2027-01-02 依赖升级批次：桌面 crate 的三个依赖跨大版本上调——`rand` 0.9→0.10、`dirs` 5→7、`rfd` 0.15→0.18。理由是跟随上游修复与避免继续钉在不再维护的大版本上，而不是引入新能力；`rand` 的实际改动只是 trait 改名（`rand_core::RngCore`→`Rng`、`TryRngCore`→`TryRng`、`OsRng`→`SysRng`）并新增 `rand::fill`，因此没有新增依赖项，`Cargo.lock` 只在这三个包及其传递依赖上变动。

被拒的更简单方案是钉住旧大版本（`rand = "0.9"`、`dirs = "5"`、`rfd = "0.15"`）以回避改名：代价是 rand 0.9 的 `WeightedIndex` 加权溢出等缺陷无法通过升级修复，且 `dirs` 5 与 `rfd` 0.15 同属旧 API 世代，后续每次上游修补都要再做一次「回退钉版本」的例外处理。折中方案是把改名适配放进独立抽象层以隔离版本差异，被拒是因为全仓只有 4 处 rand 调用（`goose.rs`、`ws_protocol.rs`、`remote_transport.rs`、`mcp_oauth.rs`），单独包一层反而多出需要维护的间接层。

用户可见行为无变化：令牌生成、OAuth `code_verifier` 随机字节与 WebSocket 握手密钥的取值路径保持不变，仅替换产生随机数的 API；相关 Rust 单测与 `cargo clippy -D warnings` 覆盖这些路径。
