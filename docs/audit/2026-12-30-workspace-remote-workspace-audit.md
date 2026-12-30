# 司舵工作区与远程工作区审计（2026-12-30）

- 审计对象：`G:\Siduo`，分支 `fix/model-config-audit`（基线 `66934744`，含 31 个未提交改动文件与未跟踪的 `marketing/`）
- 审计范围：本地工作区（`workspace.rs`、`workspace_scope.rs`、`workspace_watch.rs`、`workspace_trust.rs`、Git/预览/终端/信任入口、UI 状态与持久化）、SSH 远程工作区（`remote_ssh.rs`、`remote_fs.rs` + `sftp_protocol.rs`、`bootstrap/remote.rs`、`terminal.rs` SSH 分支、`RemoteWorkspaceSettings` / `WorkspaceTree` / 预览）、服务器模式工作区接口（`apps/server/src/{workspaces,files,git,http,auth}.rs`），以及工作区相关的未提交改动
- 方法：只读深读 + 静态调用链核对 + 对照 `docs/specs/remote-workspace/{PRODUCT,TECH,TASKS}.md`、`docs/specs/server-web-mode/`、`docs/security/workspace-trust-entrypoints.md`、历次审计与修订台账去重
- 约束：除本报告外未修改源码；未跑 Rust 测试/presubmit（避免复制 sidecar 与长构建）。已运行 UI 单测：`npm --prefix ui test -- --run` → 301 个文件通过 / 1 跳过，2545 个用例通过 / 3 跳过

## 0. 结论摘要

远程工作区的安全基线（SSH argv 硬化、环境白名单脱敏、SFTP 只读协议层、REALPATH 二次复核、本地/远程 scope 守卫及大量结构测试）整体扎实；本次发现的问题集中在**入口一致性、生命周期收口与身份命名空间**：同一套远程能力存在多条入口（`remote_connect` 会话、以 SSH 作为活动后端、SSH 终端、SFTP 通道），特性门与作用域守卫没有统一施加；远程会话与工作区切换、后端切换、配置编辑、特性关闭之间缺少统一的收口点。

| 级别 | 数量 | 代表问题 |
|---|---|---|
| P1 | 3 | SSH 终端绕过远程门禁与目录约束；`worktree_diff_stat` 的 `base` 可注入 git 选项；SSH 后端路径可绕过 `RemoteWorkspace` 特性门启动 `ssh.exe` |
| P2 | 8 | 远程会话死亡后退回本地 scope；SFTP 进程/缓存生命周期与编辑已连接配置不一致；符号链接根导致远程浏览全失效；远程最近会话未按 profile 隔离；关闭特性清理不完整；远程错误文案未中英文化；未提交改动中 `regenerate` 后台完成泄漏运行态；服务器模式工作区硬化缺口 |
| P3 | 6 | 远程文件静默截断、请求包上限与路径上限不一致、远程失活无事件监控、文档漂移、根路径 `/` 不可用、连接期间长时间占用运行时门 |

**最该先做的 5 件事**

1. 所有 SSH 入口统一走 `require(REMOTE_WORKSPACE)` + 连接/作用域守卫；`terminal_start_ssh` 限制到已连接 profile 的 `remote_workspace` 内。
2. 为 `git_worktree_diff_stat` 的 `base` 换专用修订校验（拒绝 `-` 开头、控制字符；`rev-parse --verify --end-of-options`）。
3. 把 SFTP 通道纳入与 ACP SSH 子进程相同的 Job Object 与统一收口（`remote_connect`、`backend_save`、`backend_select`/`stop_running`、特性关闭），缓存键加入 profile 指纹。
4. 远程会话使用独立的 active 标记与 `remote:<profileId>` 身份，不再借用活动后端的 `bundled` 命名空间；死亡后不得回退为本地 scope。
5. 修掉未提交改动里 `regenerate` 的后台完成清理路径，并补齐上述回归测试。

---

## 1. P1 问题

### W-01 SSH 终端命令绕过远程门禁、作用域校验与目录约束

- 状态：**已修复（2026-12-30，见 §7）**

- 位置：`apps/desktop/src-tauri/src/terminal.rs:1483-1507`（`terminal_start_ssh`）、`:340-366`（`resolve_ssh_terminal`）、`:273-281`（`validate_ssh_workspace`）、`:1739-1762`（`terminal_restart` SSH 分支）
- 事实：
  - `terminal_start_ssh` 只调用 `features::require(TERMINAL)`（`:1490`），**没有** `features::require(REMOTE_WORKSPACE)`；`backend_state` 被 `let _ = backend_state;`（`:1505`）直接丢弃，没有 `require_remote_scope` / `require_connected_profile`。
  - `resolve_ssh_terminal` 只校验 profile 格式、指纹与 `workspace` 的「POSIX 绝对路径、无 `\n/\r/\0`」，**不校验** `workspace` 是否位于该 profile 的 `remote_workspace` 之内；调用方传入 `/`、`/etc`、`/root` 均可经 `cd -- '<path>' && exec "$SHELL" -l` 打开远端 shell。
  - `terminal_restart` 的 SSH 分支复用同一 `resolve_ssh_terminal`，同样不检查 `REMOTE_WORKSPACE`、远程作用域或连接状态。
- 影响：违反 FR-009 / AC-009「特性关闭时不得启动 `ssh` 进程」、FR-005/NFR-002 的远程边界，以及「终端目录必须是远程工作目录」的意图。UI 目前只在远程 scope 且 `remoteProfileId` 存在时调用（`TerminalPanel.tsx:112-140`），但本仓库的既定威胁模型把渲染端视为不可信（`workspace.rs` 的 S11 active-root 校验即为此而设），直接 IPC 或前端缺陷即可绕过全部 UI 约束；且终端绕过了 SFTP 层对 `remote_workspace` 根目录的严格 containment。
- 修复方案：
  1. `terminal_start_ssh` 开头要求 `features::require(REMOTE_WORKSPACE)`，随后 `require_remote_scope(&backend_state)` 与 `require_connected_profile(&backend_state, &profile_id)`（如产品允许「未连接时也能开终端」，至少必须在同 profile 下显式授权，见下）。
  2. 在 `resolve_ssh_terminal` 中取出 profile 的 `remote_workspace`，对 `workspace` 做 POSIX 词法规范化后校验「等于根或在根内」（拒绝 `..` 越界、NUL、控制字符），不在根内直接拒绝；`terminal_restart` 保存的 `cwd` 来自首次授权，仍应重走同一校验。
  3. 在 `workspace_scope.rs` 的结构测试里把 `terminal_start_ssh` / `terminal_restart` 纳入「路径命令必须在动作前有守卫」清单，并补单测：功能关闭拒绝、未连接拒绝、越界目录拒绝、合法根目录通过。

### W-02 `workspace_git_worktree_diff_stat` 的 `base` 参数可注入 git 选项

- 状态：**已修复（2026-12-30，见 §7）**

- 位置：`apps/desktop/src-tauri/src/workspace.rs:2612-2624`（`valid_git_path`）、`:3223-3234`（`git_worktree_diff_stat`）、`:3303-3317`（`workspace_git_worktree_diff_stat` 命令）
- 事实：
  - `base: Option<String>` 来自渲染端；`valid_git_path(base)` 只拒绝空串、`/` 开头、恰好等于 `-`、以及含 `ParentDir/RootDir/Prefix` 组件，**不拒绝普通 `-` 开头的选项**（如 `--output=...`、`--ext-diff`、`--no-index` 等）。
  - 参数直接拼入 `git diff --numstat --no-ext-diff --no-textconv <base>`，没有 `--end-of-options` 之类的终止符，且 `base` 位于选项位置。
- 影响：
  - `base = "--ext-diff"` 可以在 `--no-ext-diff` 之后重新启用外部 diff 驱动，若不可信工作区在 `.git/config` 配置了 `diff.external`，即实现「只读 Git 面板」路径上的命令执行；这正是 `docs/security/workspace-trust-entrypoints.md:35` 声称已用 `--no-ext-diff --no-textconv` 防住的攻击。
  - `base = "--output=<任意路径>"` 可让 `git diff` 在应用用户权限下写任意文件（文件写 / 覆盖），构成渲染端到本机的任意文件写入原语。
  - 当前 UI 调用点 `FanoutCompareDialog.tsx:129-133` 传 `base: null`，但命令面本身对渲染端开放。
- 修复方案：
  1. 新增独立的 `valid_git_revision`：非空、不得以 `-` 开头、不得包含空白/控制字符/`..`/`@{`（或采用与分支名一致的字符白名单）。
  2. 调用形态改为先 `git rev-parse --verify --quiet --end-of-options "<base>^{commit}"`（或 `^{tree}`）确认是已解析修订，再 `git diff ... --numstat --no-ext-diff --no-textconv --end-of-options <base> --`。
  3. 回归测试：`--output=x`、`--ext-diff`、`-O...`、`--no-index`、含换行/空格的 base 均被拒绝；合法 `HEAD`、`HEAD~1`、分支名、提交哈希通过。

### W-03 SSH 后端路径可绕过 `RemoteWorkspace` 特性门（`backend_save` / `backend_select` / 启动）

- 状态：**已修复（2026-12-30，见 §7）**

- 位置：`apps/desktop/src-tauri/src/features.rs:150-161`、`apps/desktop/src-tauri/src/bootstrap.rs:768-795`、`:2131-2166`、`:1353-1384`、`:1060-1073`，`apps/desktop/src-tauri/src/main.rs:215-320`
- 事实：
  - `require_backend_transport` 仅对 `Terminal` 特判 `TerminalBackend`，`Ssh` 落入 `_ => require_enabled(EXTERNAL_BACKEND)`（默认开启）。因此 `RemoteWorkspace` 关闭时，`backend_save` 仍可保存 SSH profile，`backend_select` 仍可选中 SSH profile 并走 `apply_external_locked` 的 `BackendTransport::Ssh` 分支调用 `try_start_ssh_runtime`，启动 `ssh.exe` 与 ACP 桥；`startup_plan` 也没有任何特性检查，若 `backends.json.active_id` 指向 SSH profile，冷启动直接拉起 `ssh.exe`。
  - 该路径不写 `remote_state`，`remote_scope_declared` 仅因 `ActiveBackend::External { kind: "ssh" }` 返回远端 scope，但 `require_remote_scope` 只认 `Connected`，于是形成「scope 是远程、远程文件浏览却全拒绝、`remote_status` 显示 idle」的半悬空状态。
- 影响：直接违反 FR-009 / AC-009 / NFR-007（特性关闭不得启动 `ssh`、不得改变本地启动路径）；同时与 `remote_connect` 形成两套并存的 SSH 会话模型（`remote_ssh` 槽 vs `remote_session_ssh` 槽，两个 `ssh.exe` 可同时存在，`acp_target` 又优先 `remote_proxy`）。
- 修复方案：
  1. `require_backend_transport` 对 `Ssh` 同时要求 `REMOTE_WORKSPACE`（并在 `startup_plan` / 启动路径应用同一门禁，被阻断时回退 bundled 或明确报错，不启动 ssh）。
  2. 中长期把「SSH 作为活动后端」与 `remote_connect` 合并成单一会话模型：要么禁止对 SSH profile 调用 `backend_select`（返回明确错误，旧数据在启动时迁移为 `remote_connect`），要么让 `apply_external` 的 SSH 分支委托给 `remote_connect` 的统一实现（同一槽、同一状态机、同一 SFTP/终端生命周期）。

---

## 2. P2 问题

### W-04 远程会话死亡后退回本地 scope，UI 却仍停留远程 scope

- 状态：**已修复（2026-12-30，见 §8）**

- 位置：`apps/desktop/src-tauri/src/workspace_scope.rs:31-42`（`remote_scope_declared`）、`apps/desktop/src-tauri/src/bootstrap/remote.rs:164-227`（`reconcile_remote_liveness`）、`ui/src/state/remoteConnection.ts:52-73`
- 事实：`remote_connect` 不会 `set_active`（`workspace_scope.rs:28-30` 注释明确说明），活动后端通常是 `bundled`。当 SSH 子进程退出被 `reconcile_remote_liveness` 发现后，状态被置为 `Error`，但 `remote_profile_id` 保留；此时 `remote_scope_declared` = 「活动后端是 ssh」OR「state == Connected」→ **false**。前端 `applyRemoteStatus` 只在 `connecting` / `connected` / `idle` 处理 scope，`error` 不清 scope，于是 UI 仍是 remote scope、后端却把本地命令视为可用。
- 影响：本地命令的第一道门失守。多数文件命令还有 `require_active_workspace` 兜底（进入远程 scope 时已置 null），但 `validate_workspace`、`create_workspace`、`workspace_trust_*` 等不要求活动工作区或只做 scope 检查的命令在远程路径语义下被放行；同时 `remoteBrowseProfileId` 变 null，文件树回退调用本地 `list_workspace_dir(远程路径)` 并显示「尚未确定活动工作区」之类的误导错误。与 `workspace_scope.rs` 注释中「失败后仍应视为远程」的设计意图相矛盾。
- 修复方案：引入显式的「远程会话已激活」标志（例如 `BackendState.remote_active: AtomicBool`，连接成功置 true，只有 `remote_disconnect`、连接失败/取消且尚未进入已连接态、特性关闭才置 false），`remote_scope_declared` 与 `require_remote_scope` 都读它，而不是从 `Connected`/`Error` 反推；稳定后给 `error` 状态补一次 `remote://changed` 事件（可在现有监控线程里检测子进程退出，见 W-14）。补测试：Connected→Error 后 `require_local_scope` 仍拒绝、UI scope 保持 remote 直到断开。

### W-05 SFTP 通道生命周期与缓存失效不完整（无 Job Object、无指纹键、编辑已连接配置不失效）

- 状态：**已修复（2026-12-30，见 §8）**

- 位置：`apps/desktop/src-tauri/src/remote_fs.rs:194-233`（`SftpChannel::start` 直接 `Command::spawn`）、`:920-923` / `:971-1038`（单槽缓存、仅按 `profile_id` 复用）、`bootstrap/remote.rs:480-653`（`remote_connect` 不关闭 SFTP）、`bootstrap.rs:1171-1215`（`stop_running` 不关闭 SFTP）、`bootstrap.rs:768-795`（`backend_save` 不断开/不失效）
- 事实：
  1. `SshSupervisor::start_command` 会把 `ssh.exe` 放入 Job Object（`remote_ssh.rs:733`），`SftpChannel::start` 只是普通 `Child`；应用被强杀/崩溃、或任何未调用 `close_all` 的退出路径都会留下 `ssh.exe`（及其持有的 `-i` 身份文件句柄），违反 NFR-004。
  2. `remote_disconnect`、`backend_delete`、退出钩子、特性关闭都会 `sftp.close_all()`，但 `remote_connect` 替换旧会话时没有；`stop_running`（`backend_select`/`restart_backend` 的 teardown）也没有；编辑/保存 profile 时也没有。
  3. 缓存复用条件是 `cached.profile_id == profile_id && !is_poisoned()`，不含 transport 指纹。用户编辑一个「已连接」的 SSH profile、保存并重新确认信任后：UI 仍显示「已连接」（`RemoteWorkspaceSettings.tsx:356-357`），ACP 会话仍连着旧目标，而 `trusted_ssh_transport` 已读出新配置——若新配置改了 host/user/port/remoteWorkspace，SFTP 仍复用旧通道与旧 root；若新配置改了 host，则后续文件访问会连接新主机、与旧 ACP 会话错位。
- 修复方案：
  1. `SftpChannel` 启动后走 `platform::keep_child_alive_with_app` 并持有 job，drop/terminate 时关闭 job（与 `SshSupervisor` 同模式）。
  2. 增加统一收口函数（如 `retire_remote_everything`）：`retire_remote_session` + `sftp.close_all` + bump epoch + 状态清零 + emit；在 `remote_connect`、`remote_disconnect`、`backend_save`（编辑已连接 profile 时）、`stop_running`/`switch_runtime`、特性关闭、应用退出全部调用。UI 编辑已连接 profile 时应先断开并提示重新连接（或后端自动断开）。
  3. 缓存键改为 `(profile_id, profile_fingerprint/transport)`，或任何 `backend_save` 命中已连接 profile 时直接 `close_all()`；`close_all` 仍保留 epoch 防已授权读取越权重连。
  4. 回归测试：连接→读文件→切后端/`remote_connect` 另一 profile → 旧 `ssh.exe` 已退出；编辑 profile 指纹变化后旧通道不复用。

### W-06 远程工作区根未规范化，符号链接根导致远程文件浏览整体失效

- 状态：**已修复（2026-12-30，见 §8）**

- 位置：`apps/desktop/src-tauri/src/remote_fs.rs:195-221`（`root: remote_workspace.clone()`）、`:386-390` / `:648-662`（`confine_via_server` 用 `realpath` 结果再与**原始** root 做词法比较）
- 事实：`start` 直接保存用户配置的 `remote_workspace` 字符串。每次 `resolve_via_server` 先词法确认，再向服务器要 `REALPATH`，然后把**服务器规范化后的绝对路径**交给 `resolve_within(root, resolved)` 比较前缀。若配置路径本身经过符号链接（macOS 的 `/tmp`、`/var`、`/etc`，Linux 常见的 `/home` 软链或部署软链 `/var/www -> /srv/app`），`realpath` 返回 `/private/tmp/...` 或 `/srv/app/...`，与 root 段不一致，被判定「resolves outside the remote workspace」，列表、读文件、stat、realpath 全部拒绝。
- 影响：PRODUCT 假设支持 Linux 或 macOS；macOS 上把工作目录设在 `/tmp/...` 即完全不可用。此外 `remote_workspace` 含 `.`/`..` 段（validate 只查以 `/` 开头）也会同样失效。
- 修复方案：`SftpChannel::start` 握手后先对 `remote_workspace` 发一次 `REALPATH`，以它的结果作为 `root` 存储（仍是服务端认可的规范路径），后续 containment 全部基于规范化 root；同时校验 `root` 是目录（`STAT` 或首个 `list` 结果）。`validate_profile` 可额外拒绝含 `.`/`..` 段的路径或在 channel 内归一化。补测试：根为软链时 `list`/`read_text` 正常且根外路径仍拒绝。

### W-07 远程会话的最近会话/运行态命名空间未按 profile 隔离（FR-011 / TECH §5）

- 状态：**已修复（2026-12-30，见 §8）**

- 位置：`ui/src/state/store.ts:1439-1441`（`backendScope()` 取自 `pool.bootstrap.backendId`）、`:2779`（`loadLastSession(..., backendScope(), ...)`）、`:4596`（`saveLastSession`）、`ui/src/workspace.ts:117-122`（`scopedKey` 按 backendId 后缀）、`apps/desktop/src-tauri/src/bootstrap.rs:42-84`（`bootstrap.backendId` = 活动后端 id）
- 事实：`remote_connect` 不切换活动后端，远程会话期间 `bootstrap.backendId` 仍是 `bundled`（或其它本地后端 id）。`saveLastSession` / `loadLastSession` / `threadIdFor` / 运行态 `scopedKey` 都使用 `backendScope()`，即全部落在 `bundled` 命名空间。归档已按 `App.tsx:771-774` 优先使用 `remoteProfileId`，但最近会话与线程/运行态没有。
- 影响：两个 SSH profile 若使用相同 POSIX 路径（`/srv/app`、`/home/user/project` 很常见），`siduo.lastSessions` 中同一个 key 互相覆盖：切到配置 B 连接后可能尝试打开 A 的 session id；线程绑定与运行态缓存同样共享 `bundled:sessionId` 命名空间。违反 FR-011「按配置隔离会话列表和最近工作区」与 TECH §5。
- 修复方案：为远程会话定义独立标识（如 `remote:<profileId>` 或直接使用 remoteProfileId），在进入远程 scope 时让 store 的持久化/命名空间函数使用它（`saveLastSession` / `loadLastSession` / `forgetLastSession` / `threadIdFor` / 运行态 map），或在 `workspace.ts` 增加 `scopeBackendId()` 读取当前 scope/remoteProfileId；`bootstrap` 可增加 `remoteProfileId` 字段避免前端二次推断。补测试：两个 profile 同路径互不串、切回本地仍读本地 key。

### W-08 关闭 `RemoteWorkspace` 的后端清理不完整

- 状态：**已修复（2026-12-30，见 §8）**

- 位置：`apps/desktop/src-tauri/src/features.rs:233-256`（`stop_services_for_turned_off_flags`）
- 事实：`turned_off(REMOTE_WORKSPACE)` 只做 `retire_remote_session` + `bump_reconnect_epoch` + `sftp.close_all()`：
  - 不重置 `remote_state` / `remote_profile_id`，不 emit `remote://changed`；后端仍认为 Connected，`remote_scope_declared` 仍为 true；
  - 不停止「SSH 作为活动后端」的 `remote_ssh` 槽（`stop_running` 的路径）与 `kind == "ssh"` 的终端标签（只有关闭 `TERMINAL` 才会 `stop_all_terminals`）。
  - 目前用户在 UI 切换开关时，`useAppEffects.ts:255-269` 的 effect cleanup 会补一次 `disconnectRemote()`，掩盖了本窗口的问题；多调用方（另一个 WebView、直接 IPC、运行期同步）仍会落入不一致状态，且 SSH 终端不会被该 cleanup 关闭。
- 修复方案：把「停止远程工作区全部服务」提成后端单一函数（与 W-05 的收口共用）：retire 会话、停活动 SSH 后端槽、停 SSH 终端、`sftp.close_all`、清状态与 profile id、emit changed；`features_set` 与 `remote_disconnect` 都调用它。补测试：关闭特性后 `remote_state == Idle`、`require_local_scope` 通过、无 kind=ssh 终端残留。

### W-09 远程工作区错误文案未中英文化（FR-010 / SC-004）

- 状态：**已修复（2026-12-30，见 §8）**

- 位置：`apps/desktop/src-tauri/src/remote_fs.rs`（如 `:533-570`、`:648-662`、`:746-818`、`:1166-1200`）、`workspace_scope.rs:51-57` / `:64-74`、`bootstrap/remote.rs:512-536`；前端展示点 `ui/src/app/useFilePreview.ts:111`、`ui/src/components/WorkspaceTree.tsx:194`、`ui/src/errors.ts:36-40`、`ui/src/backendMessages.ts:1-100`
- 事实：`remote_fs_*`、scope 守卫、`remote_connect` 拒绝等返回中文（或中文夹带 SFTP 服务端英文）；`backendMessages.ts` 的 `EXACT_MESSAGES`/`PATTERN_MESSAGES` 只覆盖后端 profile/终端诊断等，未覆盖「远程文件超过 200 KB」「远程目标不是文件」「远程路径在打开前发生变化，已拒绝读取」「`<path>` resolves outside the remote workspace」「此操作只在远程工作区模式下可用」等；`errorText` 只做 MCP 错误映射，`WorkspaceTree`/预览直接显示原文。英文界面下这些错误保持中文，与 T024「禁止界面直接展示仅中文的 Rust 字符串」及 CLAUDE.md i18n 约定不符。
- 修复方案：优选让 `remote_fs` / scope 守卫返回稳定错误码 + 参数（`{ code, params }`）由前端翻译；若短期保留字符串，则把所有可达错误逐条加入 `backendMessages` 并补英文 i18n 与测试（可加一条测试遍历 `remote_fs.rs` / `workspace_scope.rs` 的字面量错误或至少覆盖命令层错误）。服务端 `SftpStatus.message` 视为外部细节，可保留在原语言并放在固定英文模板之后。

### W-10 未提交改动：`regenerate` 后台完成时未清理 `activeRunBySession`

- 状态：**已修复（2026-12-30，见 §8）**

- 位置：`ui/src/state/store.ts:4877-4883`（成功分支把 `turns.activeRunBySession.delete(activeKey)` 放在 `if (get().currentId === sessionId && backendScope() === turnBackendId)` 内），对照 `send()` 在 `:2153` 是**先**无条件 delete 再按 currentId 更新状态
- 事实：用户点击「重试」后切到其他会话（后台运行是产品支持的路径），`promptWithWatchdog` 成功返回时 `currentId !== sessionId`，成功分支跳过 `activeRunBySession.delete`；`finally` 只清理 `runningSessions` 与 `finishGeneration`，不清理 `activeRunBySession`。该 key 永久保留，重新打开该会话时 `status` 由 `activeRunBySession.has(key)` 推导为 `streaming`（`store.ts:4457/4500/4601`），且 `regenerate` 入口 `:4810` 与发送入口都会因 `has(activeKey)` 直接返回，会话卡死。
- 修复方案：把 `turns.activeRunBySession.delete(activeKey)` 移到与 `currentId` 无关的成功清理位置（对齐 `send()`），或在 `finally` 里当 `turnGeneration` 非 null 且非 stale 时统一清理；补测试：regenerate 启动→切会话→resolve→回切会话状态为 ready 且可再次发送。
- 其余未提交改动（`pairing.rs` 改为按连接取 bridge ticket、drafts 合并、PermissionDialog 防重复提交、markdownSplit/MarkdownMessage、connectionPool 初始化单飞等）静态复核未发现阻断性问题；`MarkdownMessage.tsx` 的 `REFERENCE_DEFINITION` 让含引用定义的全文退化为单块渲染，流式长文下会反复整篇重解析，建议后续按段/缓存优化。

### W-11 服务器模式（`siduo-serve`）工作区接口硬化缺口

- 状态：**已修复（2026-12-30，见 §8）**

- 位置：`apps/server/src/http.rs:424-475`（handle_workspace）、`:520-583`（handle_files）、`:1100` 附近（handle_git）；`apps/server/src/git.rs:9-13`（`Command::output()` 无超时/无上限缓冲）、`:139-150`（`checkout` 无 workspace trust）；`apps/server/src/files.rs:290-360`
- 事实：
  - `RuntimeConfig.read_only` 只下发给 UI 用于隐藏输入，服务器端 `handle_workspace`、`handle_files` 的 write/create/rename/delete、`handle_git` 的 checkout 均未检查 `read_only`；只读模式下持有客户端 token 的请求仍可写文件、切换/创建工作区。
  - 与桌面端 `workspace.rs` 相比，服务器 Git 命令没有 30 秒超时、没有输出上限（`git_text` 先 `output()` 全量读入内存再截断，大 status/log 可放大内存，卡死时阻塞请求线程）；`git checkout` 不要求工作区受信（桌面端 `workspace_git_checkout` 有 `require_trusted_workspace`，因为会执行仓库 hooks）。
  - 文件写入/重命名/删除没有桌面的 `open_dir_guard` / `FILE_FLAG_OPEN_REPARSE_POINT` 等防重解析点竞态措施，`write_text` 还会跟随根内符号链接写到目标文件（桌面端拒绝符号链接目标）。
- 修复方案：若 `read_only` 定位为安全开关，在路由层统一拒绝写路由与工作区变更（并禁止客户端通过 `/api/settings` 自行关闭，或明确文档声明仅为 UI 偏好）；服务器 Git 复用桌面的 `run_command_capped` 思路（超时 + 流量上限 + `-c core.fsmonitor=false` + `GIT_CONFIG_NOSYSTEM`），`checkout` 加入受信门禁或禁止该接口；文件写操作对齐桌面端的 reparse/symlink 防护。中长期把 `files.rs`/`git.rs` 与桌面 `workspace.rs` 的路径与命令安全逻辑抽成共享 crate，避免两套实现漂移。

---

## 3. P3 问题与打磨建议

| 编号 | 位置 | 问题 | 建议 |
|---|---|---|---|
| W-12 | `remote_fs.rs:765-838` | `fetch_text` 忽略 `read_budget` 的第二个布尔返回值（`:794`）：若 STAT 未给 size 或文件在 STAT 后变大，达到预算即静默返回部分内容，与「超限即报错、不返回半截文件」的注释/规格不一致 | 预算耗尽时再尝试读 1 字节确认 EOF；有后续数据则报「远程文件超过 200 KB」；补测试（服务端省略 size / 文件增长） |
| W-13 | `remote_fs.rs:941` vs `remote_fs/sftp_protocol.rs:66` | 请求包上限 3000 字节小于路径上限 4096 字节，约 3 KB 以上的合法路径通过 `resolve_within` 却在 `write` 被拒（「SFTP 请求包过大」） | 统一预算：按 `MAX_PATH_BYTES + 头部余量` 设置包上限并保证小于管道缓冲，或降低路径上限并同步错误文案与测试 |
| W-14 | `bootstrap/remote.rs:164-227`、`ui/src/app/useAppEffects.ts:249-253` | 远程会话无死亡监控/主动事件：`reconcile_remote_liveness` 只在 `remote_status` 或 `emit_remote_changed` 时检查，UI 仅在挂载时读一次 `remote_status`；远端 `ssh.exe` 中途退出后界面可长期显示「已连接」，直到下一次交互失败 | 复用现有运行时监控（或 1–2 秒轻量 `try_wait` 线程）在子进程退出时收敛状态并 `emit_remote_changed`；不新增对外服务 |
| W-15 | `remote_ssh.rs:34-41` vs `docs/specs/remote-workspace/TECH.md:78`；`WorkspaceTree.tsx:276-278`；`TASKS.md:27` | 文档漂移：TECH 列出的环境变量（`PATHEXT`/`ComSpec`/`APPDATA`/`LOCALAPPDATA`/`TEMP`/`TMP`、非 Windows `SSH_AUTH_SOCK`）与实现白名单（PATH/HOME/USERPROFILE/TERM/PROGRAMDATA/SystemRoot）不一致；WorkspaceTree 注释仍称 `unwatch_workspace` 受 local scope 守卫；TASKS T013 称远程终端无 UI 入口已过时 | 改清单或改实现后同步 TECH；修正过时注释与 TASKS 现状注记，纳入 docs 校验或评审清单 |
| W-16 | `backend_profile.rs:650-652`、`remote_fs/sftp_protocol.rs:539-543` | `remote_workspace = "/"` 能通过 `validate_profile`（仅要求以 `/` 开头），但 `resolve_within` 把空段视为「没有远程工作目录」，所有文件命令失败 | 要么在 `validate_profile` 明确拒绝根目录/要求至少一级目录并给出字段错误，要么让 `resolve_within` 支持 `/` 并做真实根 containment |
| W-17 | `bootstrap/remote.rs:496-499`、`try_start_ssh_runtime:270-345` | `remote_connect` 在整个拨号与重试期间（ConnectTimeout × 3 + 退避，可达数十秒）一直持有 `try_enter_restart` 全局命令门，期间 `backend_select`/`restart_backend`/`backend_delete`/另一窗口的 `remote_disconnect` 均被「后端正在切换或重启，请稍候」拒绝 | 若产品允许，改为仅在「退役旧会话 + 安装新会话」两小段持门，拨号与重试放在门外并保留 incarnation/apply_epoch 防止迟到安装；或在 UI 明确禁用这些操作并保留取消 |

> 状态：**W-12 至 W-17 均已修复（2026-12-30，见 §9）**。

---

## 4. 值得保留的强项

- SSH 启动参数硬化完整（`-F none`、`BatchMode=yes`、`StrictHostKeyChecking=yes`、`ClearAllForwardings=yes`、`PermitLocalCommand=no`、`ProxyCommand/ProxyJump=none`、`--` 终止符、单个 argv 元素传递远端命令），并有大量源码顺序/行为测试锁定。
- SFTP 只读协议层边界清晰：无写操作码编码器、OPEN 只用读 pflag、包长/句柄/路径/目录数上限、每操作 5 秒总超时（`op_deadline`）、REALPATH 二次复核、失败即 poison 并回收子进程。
- 本地工作区 `resolve_within` / `open_dir_guard` / `open_file_within` / `require_active_workspace`、workspace trust 注册表、脱敏与错误分类、Git `--no-ext-diff --no-textconv` 基线整体扎实。
- 未提交改动中的 pairing 网关改为逐连接从活动 ACP 桥取一次性票据、只读配对 token 不再读取草稿列表，方向正确；UI 单测全绿。

## 5. 进一步优化改进建议

1. **统一远程工作区模型（最高优先）**：把 `apply_external` 的 SSH 分支、`remote_connect`、SFTP 通道、SSH 终端收拢为一个 `RemoteWorkspaceSession` 对象，由它统一持有 Job Object 下的 ACP `ssh` 子进程、SFTP `ssh` 子进程、状态机、cancel 句柄、进入/退出 scope 与事件；对外只保留 `remote_connect/disconnect/status`，彻底移除双槽（`remote_ssh` / `remote_session_ssh`）与 `backend_select` 启动 SSH 的旁路。
2. **守卫集中化与防漏机制**：在 `workspace_scope.rs` 增加 `require_remote_terminal(state, profile_id, workspace)` 等组合守卫；把本次的人工扫描（所有 `#[tauri::command]` 带 path/workspace 参数必须调用守卫）变成 Rust 结构测试或脚本门禁，防止未来新增命令漏守卫；`require_backend_transport` 对 SSH 绑定 `REMOTE_WORKSPACE`。
3. **远程路径规范化与缓存身份**：SFTP 启动时 REALPATH 规范化并缓存根；缓存键加入 profile 指纹/transport；任何配置变更、后端切换、特性关闭走同一收口函数；远程文件读取支持可选中止/超时分层（UI 现仅放弃结果，后台仍占通道至 5 秒）。
4. **远程会话身份**：`remote:<profileId>` 作为后端/命名空间标识贯穿 `bootstrap.backendId`、`scopedKey`、`lastSessions`、`threadIdFor`、归档与运行态，避免借用 `bundled`；同时让 `remoteStatus` 带回 `profileId` 以便前端统一使用。
5. **错误协议化**：Tauri 命令返回稳定 `code + params`（或 `thiserror` 风格分类），前端 i18n 统一渲染，替代中文自由文本 + `backendMessages` 片段匹配；至少覆盖 `remote_fs`、`workspace_scope`、`terminal_start_ssh`、`backend_profile`。
6. **服务器模式共享与加固**：抽取桌面端的工作区路径/命令安全层供 `siduo-serve` 复用；为服务器 Git 加超时/输出上限/信任门禁；明确 `read_only` 的安全语义并在服务端执行。
7. **性能与体验**：SFTP 通道目前全局单锁串行，树展开与预览会互相等待（每个请求 5 秒上限）；可评估按操作短连接或 SFTP 请求流水线/多通道只读池，满足 NFR-008 的 500 条目 p95 目标，并在真实局域网主机补 T018 数据。`MarkdownMessage` 的引用定义整文单块渲染可在流式场景做段落缓存。UI 测试可考虑 vitest `pool: 'vmThreads'` 降低 62% 的环境创建开销。
8. **测试补强清单**：W-01/W-02/W-03/W-04/W-05/W-06/W-07/W-08/W-10 各补一组单测或结构测试；为远程终端与 SFTP 增加「fake ssh / fake sftp」可执行替身开关（仅在测试构建）以覆盖参数、超时与生命周期，减少对源码形状断言的依赖；`scripts/presubmit.ps1` 前关闭司舵后跑完整 Rust + UI + e2e。

## 6. 本次验证与未验证范围

- 已运行：`npm --prefix ui test -- --run` → 301 passed / 1 skipped（302 files），2545 passed / 3 skipped（2548），耗时约 68s。
- 未运行：Rust `cargo test`/`clippy`/`fmt`、e2e、`presubmit.ps1`、`build-goose.ps1`（本次只读审计，未改代码；未触碰 `patches/goose` 与 sidecar）。
- 未修改任何源码；工作区原有未提交改动与 `marketing/` 保持原样。

## 7. P1 修复记录（2026-12-30）

- **W-01**
  - `terminal.rs` 新增 `require_terminal_features`（同时要求 `TERMINAL` + `REMOTE_WORKSPACE`）与 `require_ssh_terminal_scope`（`require_remote_scope` + `require_connected_profile`）；`terminal_start_ssh` 与 `terminal_restart` 的 SSH 分支在解析 profile 之前调用两者，`terminal_start_ssh` 不再丢弃 `backend_state`。
  - `ssh_terminal_command_line` 先校验 POSIX 绝对路径，再用 `remote_fs::resolve_within(profile.remote_workspace, workspace)` 做词法规范化与根内约束，命令使用规范化后的目录；越界、兄弟前缀、相对路径、Windows 路径均拒绝。
  - 新增测试：`ssh_terminal_command_line_confines_the_workspace_to_the_profile_root`、`ssh_terminal_features_require_terminal_and_remote_workspace`、`ssh_terminal_scope_requires_a_connected_matching_profile`、`ssh_terminal_commands_gate_before_resolving_the_profile`；新错误文案已补 `backendMessages` 与 `i18n.ts` 英文。
- **W-02**
  - `workspace.rs` 新增 `valid_git_revision`：拒绝空串、首尾空白、`-` 开头、空白/控制字符、`..` 范围与 `:` 路径形式；`git_worktree_diff_stat` 先以 `git rev-parse --verify --quiet --end-of-options <base>^{commit}` 解析，再以 `--end-of-options <commit> --` 传给 `git diff`，不再把渲染端字符串放进选项位置。
  - 新增测试 `worktree_diff_stat_rejects_option_like_or_malformed_base_refs`（`--ext-diff`/`--stat`/`-w`/`HEAD..HEAD`/换行/前后空白/空串拒绝，`HEAD~1`/`main`/`HEAD` 通过）。
- **W-03**
  - `features::require_backend_transport` 对 `BackendTransport::Ssh` 同时要求 `EXTERNAL_BACKEND` 与 `REMOTE_WORKSPACE`，覆盖 `backend_save` / `backend_select` / `backend_set_default`；新增 `bootstrap::startup_plan_with_features` 并由 `main.rs` 启动使用，特性关闭时 SSH 选中项回退到 bundled（惰性保留配置），不 spawn `ssh.exe`；`ensure_pooled_runtime` 启动/复用外部运行时前同样调用 `require_backend_transport`。
  - 新增测试：`ssh_transport_requires_both_external_backend_and_remote_workspace`、`startup_plan_with_features_keeps_a_disabled_ssh_backend_inert`。
- **验证（本次修复）**
  - `cargo fmt --check`：通过。
  - `cargo clippy --all-targets -- -D warnings`：通过。
  - `cargo test`：新增/相关测试全部通过；全量首轮 1234 passed / 2 failed，失败项为未改动的 `acp_bridge` 两个时序测试（`the_bridge_stop_ends_a_live_tunnel_and_returns_the_pipes`、`a_watchdog_reap_ends_the_tunnel_without_an_upstream_exit`），单独重跑两者均通过，判断为并发负载下的抖动，与本次改动无关。
  - UI：`src/i18n.test.ts`、`src/backendMessages.test.ts`、`src/components/TerminalPanel.test.tsx` 共 52 项通过；全量 UI 测试与 `ui run build` 运行期间工作区存在另一会话对 `ui/src/state/store.ts` 等文件的在途修改（6 个失败用例与 TS 编译错误均位于这些非本次改动文件），本次未触碰。

## 8. P2 修复记录（2026-12-30）

- **W-04**：`BackendState` 新增 `remote_active` 锁存标志（`set_remote_active` / `is_remote_active`）；`remote_connect` 成功置 true，失败/取消/断开清零；`reconcile_remote_liveness` 死亡后保持 true；`remote_scope_declared` 改为 `ssh_backend || Connected || remote_active`。新增测试 `a_failed_remote_session_stays_remote_until_disconnected`、`retiring_remote_workspace_clears_scope_latches`。
- **W-05**：`SftpChannel` 子进程加入 `platform::keep_child_alive_with_app` Job Object 并在 `terminate` 中 `close_child_job`；缓存 `CachedChannel` 增加 `transport`，`cache_is_reusable` 要求 profile id 与 transport 都一致；`remote_connect`/`remote_disconnect`/`backend_save`（编辑已连接 profile）/`backend_select`/`restart_backend`/`backend_delete`/特性关闭均关闭 SFTP 通道并失效会话。新增测试 `cached_channel_requires_same_profile_and_transport`、`sftp_channel_adopts_its_ssh_child_into_the_app_job`。
- **W-06**：`SftpChannel::start` 握手后用服务器 REALPATH 规范化 `remote_workspace` 作为 root（`canonicalize_sftp_root`），后续 containment 全部基于规范化根；新增测试 `sftp_root_is_canonicalized_before_containment_checks`。
- **W-07**：`workspace.ts` 新增 `sessionBackendIdFor`，远程 scope 下 `lastSession`、线程绑定/确定性 thread id、`ensureThreadBinding` 使用当前连接的 profile id；远程 scope 禁用跨后端 `sessionOwnerBackend` 自动切换。新增测试 `namespaces remote session state by the connected profile`。
- **W-08**：`bootstrap::retire_remote_workspace_services` 统一停止远程会话、SFTP、活动/池化 SSH 后端槽并清理 `remote_profile_id`/`remote_active`/`remote_state`；`features_set` 关闭 `RemoteWorkspace` 时调用该函数、`terminal::stop_ssh_terminals`（保留本地终端）、bump epoch 并 emit `remote://changed`。新增测试 `stop_ssh_terminals_keeps_local_ones`。
- **W-09**：`backendMessages` 补齐远程 scope/SFTP 错误及动态模板，`i18n.ts` 补英文；`errors::errorText` 统一经过 `localizeBackendMessage`，预览错误改用 `errorText`。新增 backendMessages/errors 测试覆盖远程错误。
- **W-10**：`regenerate` 成功返回后无条件删除 `activeRunBySession` 标记（不再受当前会话判断限制），避免后台完成会话永久 streaming；新增测试 `clears the active run when regenerate finishes after a session switch`。
- **W-11**：`siduo-serve` 新增 `runtime_read_only` 并在只读模式拒绝 `/api/files/{write,create,rename,delete}`、`/api/workspace*` 与 `/api/git/checkout`（403，新增集成测试 `read_only_mode_rejects_file_workspace_and_checkout_writes`）；服务器 Git 统一走 `run_git`（30s 读/120s 写超时、输出有界、`GIT_CONFIG_NOSYSTEM=1`、禁用 fsmonitor/log signature/仓库 hooks、`core.hooksPath` 指向临时目录），diff 仍保留 `--no-ext-diff --no-textconv`；文件写入拒绝符号链接目标。新增测试 `read_capped_bounds_output_and_flags_truncation`。
- **验证（本次 P2 修复）**：desktop `cargo fmt --check` 通过；desktop `cargo clippy --all-targets -- -D warnings` 通过；server `cargo fmt --check` 通过，server clippy 仅剩既有 `config.rs` 的 `large_enum_variant` 提示（非本次改动，桌面侧门禁不含 server clippy）；server `cargo test` 48 单测 + 9 集成测试全部通过；desktop `cargo test` 二次全量重跑 **1258 passed / 0 failed / 10 ignored**（首轮曾因并发负载出现一项 `acp_bridge` 时序抖动及一项并发会话在途修改 `skill_files.rs` 引起的源码断言失败，随后均消失）；UI 全量 `npm --prefix ui test -- --run` **2608 passed / 3 skipped**，`npm --prefix ui run build` 通过。

## 9. P3 修复记录（2026-12-30）

- **W-12**：`remote_fs::fetch_text` 在 `read_budget` 用尽预算后追加 1 字节 EOF 探测；探测到后续字节时返回「远程文件超过 200 KB」并仍走 `close()`（不再静默截断）。新增测试 `fetch_text_refuses_a_file_that_exceeds_the_budget_without_a_reported_size`；同步更新原 `read_text_returns_the_whole_file_when_it_fits`（12 字节文件 = 1 次正文 READ + 1 次 EOF 探测）与 `a_missing_size_still_buys_a_bounded_read`（无 size 且超限现在拒绝，读取序列 = 正文 7 次 + 1 字节探测）。
- **W-13**：`sftp_protocol::MAX_PATH_BYTES` 调整为 4000，`resolve_within` 同时校验**解析后**目标长度；`remote_fs::MAX_REQUEST_PACKET_BYTES` 改为 `MAX_PATH_BYTES + 64`（4064 < 4 KiB 管道缓冲），所有合法路径的 OPEN 等请求都不会再被包上限拒绝。新增测试 `the_longest_path_still_fits_one_sftp_request_packet`。
- **W-14**：`runtime_monitor::spawn_external_backend_monitor` 的 1 秒 tick 内调用 `reconcile_remote_liveness`，发现远程会话 `ssh.exe` 退出时主动 `emit_remote_changed`；UI 侧补充注释。新增测试 `external_monitor_converges_and_emits_remote_session_liveness`。
- **W-15**：同步 `docs/specs/remote-workspace/TECH.md` 环境白名单描述为实际 `SSH_ENV_WHITELIST`（`PATH`/`HOME`/`USERPROFILE`/`TERM`/`PROGRAMDATA`/`SystemRoot`，仅 Windows、不转发 `SSH_AUTH_SOCK`）；修正 `WorkspaceTree.tsx` 关于 `unwatch_workspace` 守卫的过时注释；更新 `TASKS.md` T013 的「无用户入口」旧注记。
- **W-16**：`backend_profile::validate_profile` 对 SSH 远程工作目录做词法规范化后拒绝解析为 `/` 的值（`/`、`///`、`/.`、`/srv/..` 等）并返回字段错误「SSH 后端的远程工作目录不能是文件系统根目录」，同步 `backendMessages` 与 `i18n.ts` 英文；新增测试 `rejects_a_remote_workspace_that_resolves_to_the_filesystem_root`。
- **W-17**：`remote_connect` 只在「校验配置 + 退役旧会话」阶段持有运行时门，拨号前 `drop(runtime_guard)`；拨号结束后用 `try_enter_command()` 重新取门并以 `dial_still_owns(apply_epoch, active_id, profile_id, Connecting)` 校验归属，迟到结果丢弃已启动的 SSH/bridge 且不覆盖新状态；取消/失败分支也在持有门并确认归属后才写状态。新增测试 `remote_connect_releases_the_runtime_gate_before_dialling`。
- **验证（本次 P3 修复）**：desktop `cargo fmt --check` 通过；本次新增的 P3 测试（W-12/W-13/W-14/W-16/W-17）及 `remote_fs::tests::*` 全量均通过；desktop 全量 `cargo test` 一轮 1268 passed / 1 failed，唯一失败为未改动的 `acp_bridge` 时序测试在并行负载下的偶发失败（此前同类抖动单独重跑均通过；随后另一会话在途修改 `acp_bridge` 测试导致测试目标暂时不可编译，但 `cargo check` 生产构建通过）；server `cargo test` 48 + 9 仍全部通过；UI 全量 `npm --prefix ui test -- --run` **2625 passed / 3 skipped**，`npm --prefix ui run build` 通过，`node scripts/check-specs.mjs` 返回 `specs ok (0 findings)`。
