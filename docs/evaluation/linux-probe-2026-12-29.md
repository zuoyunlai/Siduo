# Linux（Ubuntu）编译探针：阶段 0 实测记录

- 日期：2026-12-29
- 环境：WSL2 Ubuntu 26.04.1 LTS，用户 `zuoyunlai`；rustc 1.101.0 / cargo 1.101.0（rustup stable，2026-12-22）
- 对象：`G:\Siduo` 工作区 2026-12-29 快照（当时含未提交改动）；WSL 副本在 `~/siduo-linux-probe`（约 2.9 GB，含 `target`）
- 目的：把「司舵能不能上 Linux」从静态判断变成实测；不改任何 Rust 业务代码。
- CI 侧对应文件：`.github/workflows/linux-probe.yml`（`workflow_dispatch` 手动触发，job 级 `continue-on-error`，不进任何门禁）

## 方法

1. WSL Ubuntu 用 `apt-get` 安装 Tauri v2 Linux 依赖：`build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev patchelf libssl-dev`。
2. rustup 安装 stable（minimal）。
3. 仓库拷贝排除 `apps/desktop/src-tauri/target`、`ui/node_modules`、`.build`、`.git`；`touch apps/desktop/src-tauri/binaries/siduo-engine-x86_64-unknown-linux-gnu`（tauri-build 只要求 externalBin 存在）。
4. 三次 `cargo check --message-format short`：
   - 探针 1：原样；
   - 探针 2：仅删掉 `src/main.rs` 的 `#[cfg(not(windows))] compile_error!("Siduo desktop currently supports Windows only");` 两行后；
   - 探针 3：在探针 2 基础上加 `--all-targets`。
5. 探针结束后 `Cargo.lock` 与仓库逐字节相同（`cmp` 通过）。

## 结果

| 探针 | 退出码 | 错误 | 说明 |
|---|---|---|---|
| 1 原样 | 101 | 20 | 1 条 Windows-only 闸门 + 19 条真实错误 |
| 2 摘闸门 | 101 | 19 + 3 warning | 闸门背后就是这 19 条 |
| 3 摘闸门 + `--all-targets` | 101 | bin 19；test 目标另报 7 条测试代码错误 | 测试代码里的 Windows-only 引用 |

### 非测试目标 19 个错误，全部集中在 5 个文件

| 文件 | 错误数 | 代表性错误 | 根因 | 归类 |
|---|---|---|---|---|
| `terminal.rs` | 11 | `4:14` `std::os::windows`；`13–27` `windows_sys` 未解析；`377/379/387` `encode_wide` | 顶部 Windows-only import 未加 `cfg`；整个实现是 ConPTY | 需 Linux PTY 实现；服务器形态可先 `cfg` 门掉 |
| `save_dialog.rs` | 4 | `2:14` `os::windows`、`4:5` `windows_sys`、`11:10` `encode_wide`、`56:24` `window.hwnd()` | 整个文件是 Win32 `GetSaveFileNameW` | 需 Linux 替代（`rfd`），或服务器形态移除 |
| `remote_fs.rs` | 2 | `464:56`、`557:56` 找不到 `crate::process_util::pipe_available` | `pipe_available` 只有 `#[cfg(windows)]` 定义 | 加非 Windows 回退或改调用点 |
| `mcp_oauth.rs` | 1 | `766:5` 找不到 `open_browser` | `open_browser` 只有 `#[cfg(windows)]` 定义 | 加 `xdg-open` 实现或 `cfg` 门 |
| `library.rs` | 1 | `925:31` 找不到 `create_dir_link` | `create_dir_link` 只有 `#[cfg(windows)]` 定义 | 加 `std::os::unix::fs::symlink` 实现 |

测试目标额外 7 条（只在 `--all-targets` 出现）：`terminal.rs` 测试里的 `as_raw_handle` / `windows_sys` 引用（`1369`、`1383`、`2372` 等），`goose.rs` 测试里 `TcpListener` 在非 Windows 目标下未导入（`1685`、`1704`、`1723`）。

Warnings（3）：`backend.rs:22:65` 未使用 `Command`；`workspace_watch.rs:1:17` 未使用 `Path`；`workspace.rs:3333:9` 未使用变量 `target`。

## 未运行但值得记的静态发现（读 non-Windows fallback 代码得出，**未在 Linux 上执行验证**）

- `logging.rs:129–132`：non-Windows 的 `local_date()` 固定返回 `"1970-01-01"`，Linux 上日志文件当天日期会全错。
- `native_schedules.rs:118–126`：non-Windows 的 `local_now()` 把时钟当 UTC；中国服务器上定时任务会差 8 小时。
- `workspace_watch.rs:81–87`：non-Windows 的 `run_watch` 是空函数，文件变更事件不会触发。
- `snapshots.rs:1025–1030`：non-Windows 的 `create_symlink` 恒返回错误，快照在 Linux 上会失败。
- `platform.rs:766–768`：`ensure_single_instance` 恒返回 `true`（不拦截多实例）；`774–778` `open_dir_guard` 无操作；`836–842` `keep_child_alive_with_app` 返回 `None`（无进程树管理）。
- `workspace.rs:3321–3324`、`3349–3352`：`open_path` / `reveal_path` 在非 Windows 返回「仅支持 Windows」。
- `backend.rs:709–710`：`spawn_where` 仍拼 `%SystemRoot%\System32\where.exe`，未 cfg 门；Linux 上预设依赖探测会 spawn 失败。
- 凭据：`Cargo.toml` 的 keyring 只开 `windows-native`；Linux 运行时需在 `linux-native`（kernel keyutils）或 `sync-secret-service`（D-Bus）里选并实测。

## 对 Ubuntu + 宝塔部署的含义（阶段 3 的事，本阶段不动）

- 宝塔面板没有独立的「Rust 项目」类型。`siduo serve` 落地形态：二进制由宝塔「进程守护管理器」或 systemd 托管（监听 127.0.0.1:PORT），域名与 HTTPS 由宝塔站点反向代理到该端口；WebSocket 反代需带升级头。
- 无桌面会话的 Ubuntu 服务器上 Secret Service 大概率不可用，凭据后端需要显式决策（加密文件 / systemd credential / 常驻 keyring 服务），这是宪法 III 在服务器形态下的实现方式。
- 服务器时区多为 UTC/Asia/Shanghai 由系统决定，`native_schedules` 的 UTC 分支必须修。

## 结论

- 「上 Linux」目前不是架构不可行，而是 **1 道门（`compile_error!`）+ 5 个文件 19 个编译错误**；最重的领域模块（backend、acp_bridge、goose、secrets、platform 等）在 Linux 目标上零编译错误。
- 闸门本身从未被 CI 编译过：五条现存流水线全是 `windows-latest`；新增的 `linux-probe.yml` 是第一次让它可见。
- 下一步（阶段 1）按文件逐个收敛：`terminal.rs` / `save_dialog.rs` 属桌面专属，服务器形态可 cfg 门或替换实现；`remote_fs.rs` / `mcp_oauth.rs` / `library.rs` 是补非 Windows 回退。

## 阶段 1 修复记录（2026-12-29）

原则：只加「非 Windows」分支，`#[cfg(windows)]` 一侧不动；`compile_error!` 闸门暂时保留。

改动：

- `main.rs`：`terminal` / `save_dialog` 改为按平台选模块（Windows 仍编译原文件；非 Windows 走新模块）。
- 新增 `terminal_unix.rs`：提供同签名命令与 `TerminalState`，所有终端操作返回「当前系统暂不支持内置终端」；`terminal_list` 返回空、`terminal_stop*` 返回 Ok。
- 新增 `save_dialog_unix.rs`：`save_file_as` 返回「当前系统暂不支持原生保存对话框」。
- `mcp_oauth.rs`：补 `#[cfg(not(windows))] open_browser`，保留 HTTPS-only 校验，Linux 用 `xdg-open`、macOS 用 `open`。
- `library.rs`：补 `#[cfg(unix)] create_dir_link`，用 `std::os::unix::fs::symlink` 指向 canonical 源目录。
- `process_util.rs`：补 `#[cfg(not(windows))] pipe_available`，明确返回 `Unsupported`（不假装空管道，避免调用方空等到超时）。
- `goose.rs` 测试：`use std::net::TcpListener` 去掉多余的 `#[cfg(windows)]`。

验证：

| 检查 | 环境 | 结果 |
|---|---|---|
| `cargo check --all-targets`（闸门摘掉） | WSL Ubuntu 26.04 | exit 0；15 条 warning（多为未使用 import/死代码） |
| `cargo check --all-targets` | Windows | exit 0 |
| `cargo fmt -- --check` | Windows | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | Windows | exit 0 |
| `cargo test` | Windows | 1145 passed / 0 failed / 10 ignored |

仍然存在的 Linux 功能缺口（不是编译问题）：内置终端不可用（stub）；原生保存对话框不可用（stub）；SFTP/远程工作区读取路径上的 `pipe_available` 返回 `Unsupported`（`RemoteWorkspace` 特性默认关闭）；其余见上文静态发现。`compile_error!` 闸门仍在 `main.rs`，要等这些决定后再摘。

## 第 1 步：Linux 运行时小坑（2026-12-29）

- `Cargo.toml`：`keyring` 增加 `linux-native`（kernel keyutils；keyring 官方 README 明确推荐 headless Linux 使用）；新增 `[target.'cfg(unix)'.dependencies] libc = "0.2"`。
- `Cargo.lock`：由 WSL 的 cargo 解析并更新（新增 `linux-keyutils 0.2.6`）；Windows cargo 缓存里同步了该 crate 的索引与 `.crate` 文件，Windows 检查恢复 offline 通过。
- `logging.rs`：non-Windows 的 `local_date()` 改为 `libc::localtime_r`（原固定返回 `1970-01-01`）。
- `native_schedules.rs`：non-Windows 的 `local_now()` 改为 `libc::localtime_r` 的本地时区（原按 UTC）；UTC 计算抽为 `utc_now` 作为回退。
- `.github/workflows/linux-probe.yml`：触发改为 PR + main push + 手动，仍保持 job 级 `continue-on-error`（非阻塞）。

验证（2026-12-29）：

| 检查 | 环境 | 结果 |
|---|---|---|
| `cargo check --all-targets`（摘门） | WSL Ubuntu | exit 0 |
| `cargo test logging::` | WSL Ubuntu | 8 passed；0 failed |
| `cargo test native_schedules::` | WSL Ubuntu | 18 passed；0 failed |
| `cargo check --all-targets` | Windows | exit 0 |
| `cargo fmt -- --check` | Windows | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | Windows | exit 0 |
| `cargo test` | Windows | 1145 passed / 0 failed / 10 ignored |

已知限制：keyutils 的 kernel keyring **重启后清空**（keyring 官方文档写明「a reboot clears all keyrings」），Ubuntu 服务器重启后需要重新录入 API Key；是否接受或改设持久方案属于阶段 3 规格决策。

## 第 2 步：goose Linux 外部 ACP 后端 spike（2026-12-29）

- 从 `aaif-goose/goose` v1.64.0（与司舵内置 sidecar 同版本）下载 `goose-acp-x86_64-unknown-linux-gnu.tar.gz`（10.8 MB），解压得到 `goose-acp 1.64.0`（在 WSL 的 `~/goose-spike/`）。
- 在 WSL 用 stdio 发 ACP JSON-RPC：
  - `initialize` → `protocolVersion: 1`、`agentInfo {name: goose, version: 1.64.0}`、`agentCapabilities {loadSession, sessionCapabilities: list/delete/close, promptCapabilities: image/embeddedContext}`。
  - `session/list` → `{"sessions":[]}`。
  - `session/new`（cwd=/tmp，未配 provider）→ `-32603 Failed to resolve provider and model: Configuration value not found: GOOSE_PROVIDER`（预期：还没配 provider/API Key）。
- 结论：Linux 上 agent 后端链路成立（协议握手 + 会话枚举可用）；真实模型调用尚未验证（没有 API Key）。

### 服务端最小 HTTP+WS 壳的轮廓（待实现，spike 用，不提交）

按 UI 浏览器模式（`ui/src/bootstrap.ts` + `acp/connection.ts`）反推需要：

1. `GET /` 及其他路径：发 `ui/dist` 静态文件，SPA 回退 `index.html`。
2. `POST /pair`，body `{"token": "<启动 token>"}` → 校验后返回 `{"token": "<客户端 token>"}`。
3. `GET /config.json`（`Authorization: Bearer <客户端 token>`）→ 版本、只读标记、可选 workspace。
4. `GET /acp`：`Upgrade: websocket` + `?token=<客户端 token>` → 101 后，每个 WS 文本帧 ↔ goose-acp stdio 的一行 NDJSON 互相转发。
5. 启动参数：绑定 `127.0.0.1`、随机端口、启动时打印带启动 token 的 URL（`#acp=ws://127.0.0.1:PORT/acp&token=<启动token>&cwd=<workspace>`）。
6. 安全：Host/Origin 栅栏、`/pair` 与 `/acp` 校验 token；公网通过宝塔反代 + HTTPS（需 WebSocket 升级头转发）。

说明：浏览器模式 `platform/policy.ts` 会禁用 workspaceFiles/文件搜索/终端等，所以壳不需要实现那 100+ Tauri 命令；MVP 只覆盖对话。

### 壳 spike 实测（2026-12-29，临时文件不提交）

在 WSL 的 `~/goose-spike/shell.mjs` 用 Node 26 + `ws` 8.23.4 写了一个临时壳（`node:http` + WS 升级），静态目录指向 `~/siduo-linux-probe/ui/dist`，后端为 `~/goose-spike/goose-acp`。

- 静态 `GET /` → 200，470 字节 `index.html`。
- 错误 token 的 `POST /pair` → 403；正确 token → 200 并返回客户端 token。
- `GET /config.json`（`Authorization: Bearer <客户端 token>`）→ 200，含 `branding` 与 `workspace`。
- WebSocket `GET /acp?token=<客户端 token>` 升级成功。
- 真实浏览器（ego 浏览器，Windows 侧）打开 `http://<WSL_IP>:8791/#acp=ws://<WSL_IP>:8791/acp&token=<启动 token>&cwd=...` 后：
  - 页面标题变为配置里的 `司舵 spike`，hash 被清掉；
  - 服务端日志：`[pair] issued client token` → `[ws] connected` → UI 发 `initialize` → goose 回 `protocolVersion: 1` 与能力表 → UI 发 `session/list` → `{"sessions":[]}` → UI 发 `_goose/unstable/config/extensions/list` → 有响应；
  - 页面侧栏显示工作区 `workspace`、尚无会话、就绪。
- 点击「新建会话」：UI 走到 `session/new`，goose 返回 `-32603 Failed to resolve provider and model: Configuration value not found: GOOSE_PROVIDER`，页面显示该 `Internal error` 与「连接异常 / 重连」按钮——证明请求与错误展示链路贯通。
- **未验证真实模型回复**：WSL 里没有任何 provider 环境变量（`env` 无相关名字），也没有 `~/.config/goose` 配置。

环境注记：

- 该 WSL 环境里 Windows → WSL 的 `127.0.0.1` 转发不通，壳改绑 `0.0.0.0` 后用 WSL IP（`172.27.253.236`）访问成功。这是本地环境特性，不代表 Ubuntu 服务器部署；正式 `siduo serve` 默认只绑 `127.0.0.1`，前面放宝塔 nginx 反代 + HTTPS。
- spike 验证完毕已停掉 `shell.mjs` 进程；`~/goose-spike/` 与 `~/siduo-linux-probe/` 保留在 WSL 里供复跑。

## 正式 `siduo-serve` 实现（apps/server，2026-12-29）

按 `docs/specs/server-web-mode/` 实现独立 crate `apps/server`（包名 `siduo-serve`，version 0.6.1）：

- 不依赖 `tauri`/`wry`/`webkit2gtk`/`gtk`；依赖仅 `serde`、`serde_json`、`sha1`、`base64`、`rand`（`[target.'cfg(unix)'.dependencies] libc`）。
- 源码：`src/main.rs`、`config.rs`（参数/环境变量解析与启动校验、`HostFence`）、`logging.rs`（日志文件 + 密钥脱敏）、`auth.rs`（32 字节随机 token、常量时间比较、客户端 token 表）、`runtime_config.rs`（`readOnly`/`branding`/`features` 及非法回退）、`ws.rs`（RFC6455 握手与帧）、`static_files.rs`（SPA 静态服务与路径穿越拒绝）、`signals.rs`（SIGINT/SIGTERM/SIGPIPE）、`bridge.rs`（WS↔`goose-acp` stdin/stdout 行桥）、`http.rs`（路由、鉴权、Host/Origin 栅栏、安全响应头）；集成测试 `tests/server.rs`。
- 功能：`--host/--port/--workspace/--backend/--dist/--data-dir/--public-url/--trusted-host/--read-only/--allow-non-loopback/--max-connections`（同名环境变量兜底）；启动打印 `open:` URL（含启动 token 与 cwd）；`POST /pair`、`GET /config.json`、`GET /acp` WS；默认只绑 `127.0.0.1`，`0.0.0.0`/`::` 通配拒绝，非回环需显式 `--allow-non-loopback`；SIGTERM 时关闭连接并终止子进程。

验证（2026-12-29）：

| 检查 | 环境 | 结果 |
|---|---|---|
| `cargo fmt -- --check` | WSL Ubuntu 26.04 | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | WSL Ubuntu 26.04 | exit 0 |
| `cargo test` | WSL Ubuntu 26.04 | 16 unit + 6 integration 全过（exit 0） |
| `cargo test --offline` | Windows | 16 unit + 4 integration 全过（`websocket` 两个 `cfg(unix)` 测试跳过） |
| `cargo deny --offline check` | Windows，`apps/server` | advisories / bans / licenses / sources 全 ok（exit 0） |
| 真实浏览器 E2E | ego 浏览器（Windows）→ WSL IP:8792 | 页面标题「司舵」、hash 被清、日志 `[pair] issued a client token`、页面显示 `workspace` / 「尚无会话」/「就绪」；点「新建会话」显示后端错误 `GOOSE_PROVIDER` |

浏览器 E2E 细节：因 Windows→WSL 的 localhost 转发不通，本次用 `--host 172.27.253.236 --allow-non-loopback --port 8792 --workspace ... --backend ~/goose-spike/goose-acp --dist ~/siduo-linux-probe/ui/dist --data-dir /tmp/siduo-e2e-data` 启动；浏览器打开 `http://172.27.253.236:8792/#acp=ws://172.27.253.236:8792/acp&token=<启动token>&cwd=...`。这是 WSL 环境权宜，正式部署仍走 `127.0.0.1` + 宝塔 nginx 反代（见 `docs/server-mode.md`）。

未完成（任务清单 `docs/specs/server-web-mode/TASKS.md`）：

- T014 真实 provider 下的对话 e2e 与重启后 `session/list`/`session/load`（WSL 无 API Key/`GOOSE_PROVIDER` 配置）。
- T015 2 核 4 GB Ubuntu 上空载 RSS 与启动到 `GET /` 200 的耗时测量。
- T016 宝塔反代 + HTTPS 环境下的受信任 Host / Origin 栅栏 / WebSocket 升级实测。

部署手册：`docs/server-mode.md`（Ubuntu 构建、provider 环境文件、systemd / 宝塔进程守护管理器、宝塔站点反代 WebSocket 配置、常见问题）。

## T015 资源与启动耗时（2026-12-29，WSL Ubuntu）

环境：WSL2 Ubuntu 26.04.1，10 核 / 11.8 GB（**非** 2 核 4 GB）。`cargo build --release` 产出 `siduo-serve`（918,192 字节）；以 `--host 127.0.0.1 --port 879x --backend goose-acp --dist ui/dist` 空载启动，测 3 次：

| 指标 | 第 1 次 | 第 2 次 | 第 3 次 |
|---|---|---|---|
| 启动 → `GET /` 返回 200 | 111 ms | 109 ms | 109 ms |
| 空载 RSS（VmRSS） | 2908 KB | 2904 KB | 2876 KB |
| SIGTERM 后退出码 | 0 | 0 | 0 |

结论：远低于 NFR-004 阈值（RSS ≤ 100 MB、启动 ≤ 3 s）。目标 2 核 4 GB 机器上建议部署时复测一次；T015 的 2C4G 环境条件在 WSL 上不精确满足，已在 `TASKS.md` 记明。

## T016 反向代理近似验证（本地 nginx + 自签 TLS，2026-12-29）

在 WSL 安装 nginx 1.28.3，自签证书（CN=localhost，SAN localhost/127.0.0.1），在 `127.0.0.1:8443` 做 TLS 终止 + 反向代理到 `127.0.0.1:8794`（配置含 `proxy_http_version 1.1`、`Upgrade`/`Connection "upgrade"`、`Host $http_host`、长 read timeout）。`siduo-serve` 以 `--host 127.0.0.1 --port 8794 --public-url https://localhost:8443 --trusted-host localhost:8443` 启动。结果：

- 经 nginx `GET /` → 200；
- 未鉴权 `GET /config.json` → 返回默认字段，**不含 `workspace`**；
- 伪造 `Host: evil.example` → 403；
- 经 nginx `POST /pair`（启动 token）→ 200 并签发客户端 token；带 Bearer 的 `GET /config.json` → 含 workspace；
- 经 nginx `wss://localhost:8443/acp?token=...` 升级成功；发 `initialize` 收到 `"protocolVersion":1`（`goose-acp` 1.64.0）；
- 恶意 `Origin: https://evil.example` 的 WSS 被拒（未建立）。
- 测试完毕已清理 nginx 与 `siduo-serve` 进程。

说明：这是本地 nginx 等价验证，**尚未在宝塔面板 + 真实域名证书环境实测**，T016 待办保留。

## T014 真实 provider 端到端（2026-12-29，WSL `siduo-serve` + goose-acp 1.64.0）

provider 配置来自本地 env 文件（`~/siduo-server-target/.siduo-live.env`，未入库；本记录不写 Key 值）。遇到并解决的一个坑：

- **`GOOSE_PROVIDER=deepseek` 不被 goose-acp 1.64.0 识别**：`session/new` 可以创建会话，但 `session/prompt` 返回 `-32603 … Unknown provider: deepseek`。
- 改为 OpenAI 兼容端点后成功：`GOOSE_PROVIDER=openai`、`GOOSE_MODEL=deepseek-flash`、`OPENAI_BASE_URL=https://api.deepseek.com`、`OPENAI_API_KEY=<本地 env>`。goose 的 `openai` provider 解析 `OPENAI_BASE_URL`（无 `/v1` 时默认 base path 为 `chat/completions`）。

验证（Node WS 客户端走完整的 `/pair` → `/acp` → goose-acp）：

| 步骤 | 结果 |
|---|---|
| `initialize` | `agent=goose`，protocolVersion 1 |
| `session/new`（cwd=workspace） | `sessionId` 返回 |
| `session/prompt`（“请只回复两个字：好的”） | `stopReason=end_turn`，agent 文本 `好的` |
| 重启 `siduo-serve` 后 `session/list` | 返回 2 个会话（此前多次调试产生的会话仍在） |
| `session/load`（取第一个会话） | 成功返回 result |

另外：env 文件是 Windows CRLF 行尾，启动脚本先 `tr -d '\r'` 规范化为 `/tmp/siduo-live.env.norm` 再 `set -a; . file; set +a`；服务端 `scrub_env_secrets` 会把 env 中敏感变量值登记进日志脱敏表。`GOOSE_PROVIDER` 已同步写回源 env 文件为 `openai`。

## M1 网页端设置入口 + 服务端能力清单（2026-12-29）

规格见 `docs/specs/server-web-mode/`（FR-015–FR-018、AC-018–AC-021）。

### 自动化测试

| 检查 | 结果 |
|---|---|
| `cargo fmt -- --check`（WSL，apps/server） | exit 0 |
| `cargo clippy --all-targets -- -D warnings`（WSL） | exit 0 |
| `cargo test`（WSL） | 19 单元 + 8 集成全过 |
| `cargo test --offline`（Windows） | 19 单元 + 6 集成全过（websocket 2 个 unix-only 跳过） |
| `npm --prefix ui test -- --run` | 288 文件通过 / 1 skipped；2427 用例通过 / 3 skipped |
| `npm --prefix ui run build` | 成功，产出 `ui/dist/assets/index-DeQcFdRC.js` |
| `node scripts/check-specs.mjs` | 0 findings |

### WSL 实时服务验证（`--dist /mnt/g/Siduo/ui/dist`，172.27.253.236:8792）

HTTP（PowerShell `Invoke-RestMethod`，经启动 token `/pair` 换客户端 token）：

- `GET /config.json`（带 Bearer）：`readOnly=false`、`workspace=/home/zuoyunlai/goose-spike/workspace`、`server={backend:"goose-acp",provider:"openai",model:"deepseek-flash"}`、`capabilities={desktop:false, settings:true, workspaceFiles:false, fileSearch:false, notifications:false, openPath:false, pairing:false, localControl:false, preview:false, voice:true}`；
- 无 Bearer：不含 `server`、不含 `workspace`，但含 `capabilities`；
- `POST /api/settings` 无 token → 401；带 token `{"readOnly":true}` → 200 且随后 GET `readOnly=true`；非法补丁 `{"bogus":true}` → 400；`{"readOnly":false}` → 200（已恢复非只读）。

浏览器（ego 浏览器打开新启动 URL，页面标题「司舵」、显示「就绪」）：

- 左下角出现「设置」按钮（M1 前浏览器模式下按钮为 null）；
- 点击后设置对话框导航只有「服务器」一项；内容显示版本 0.6.1、工作区路径、后端 goose-acp、模型服务 openai、模型 deepseek-flash、只读模式开关、服务端能力列表；
- 勾选只读 → 显示「已保存；刷新页面后生效」；刷新（导航到 `?check=m1`，会话存储同一 tab）后 `sessionStorage["siduo.bootstrap"].readOnly` 为 true，重新打开设置开关仍为勾选；
- 取消勾选 → 再次显示保存提示；再次刷新后 `sessionStorage["siduo.bootstrap"].readOnly` 消失（`null`），设置按钮仍在、页面「就绪」。

### 改动文件

- 服务端：`apps/server/src/runtime_config.rs`（`capabilities`、`update_from_json` 与 3 个新单测）、`apps/server/src/http.rs`（`Mutex<RuntimeConfig>`、`data_dir`、`server` 信息、`POST /api/settings`）、`apps/server/src/main.rs`（状态构造）、`apps/server/tests/server.rs`（2 个新集成测试）
- 前端：`ui/src/platform/policy.ts`（`settings`）、`ui/src/runtimeConfig.ts`（解析 `capabilities`/`server` 并应用平台覆盖）、`ui/src/bootstrap.ts`（刷新时以服务端 `readOnly` 为准）、`ui/src/components/settings/ServerSettings.tsx`（新增）、`ui/src/components/SettingsDialog.tsx`（服务器分区与宿主过滤）、`ui/src/App.tsx`（设置入口条件与命令面板过滤）、`ui/src/i18n.ts`（英文条目）、对应测试 4 个文件
- 文档：`PRODUCT.md`（目标改为功能对等 M1–M5、新增 FR-015–FR-018 / AC-018–AC-021 / SC-006）、`TECH.md`（M1 设计、测试、回滚、复杂度跟踪）、`TASKS.md`（M1 的 T017–T020 勾选，附 M2–M5 待办 T021–T024）

### 未完成

- M2–M6（见 `TASKS.md` T021–T028）：**M2 先做多后端**（桌面端 `MultiBackend`/`ExternalBackend` 默认开启，服务器与网页端尚未覆盖：`siduo-serve` 目前单 `--backend`，`useBackendList` 在非 Tauri 下直接返回、`backendAdmin` 全走 invoke），随后是 M3 文件树/读写/搜索/Git、M4 快照/预览/符号索引、M5 终端/技能/MCP/计划、M6 事件推送与保护层对等；对应能力在实现前仍为 false 且入口隐藏。
- 规格已同步修订：`PRODUCT.md` 新增 FR-019/FR-020、AC-022/AC-023、SC-007，把「网页端多后端」列为 M2 目标；`TECH.md` 新增 §5.2 M2 设计草案与共享后端注册表/路由/前端传输方案。

## M3 第一切片：网页端新建与切换工作区（2026-12-29）

规格见 `PRODUCT.md` FR-021 / AC-024 / SC-008。

### 改动

- 服务端 `config.rs`：新增 `--workspaces-root` / `SIDUO_WORKSPACES_ROOT`（默认 `--workspace` 的上级目录），启动校验根目录存在且 `--workspace` 位于根内。
- 服务端 `workspaces.rs`（新增）：`resolve_candidate` / `create_workspace` / `activate_workspace` —— 绝对路径、拒 `..`、字面与规范化后均须在根内、防符号链接逃逸、Windows verbatim `\\?\` 前缀归一化；4 个单元测试（含 Unix 符号链接逃逸）。
- 服务端 `http.rs` / `main.rs`：`ServerState.workspace` 改 `Mutex<PathBuf>` 并新增 `workspace_root`；新增 `POST /api/workspace`（创建并激活）与 `POST /api/workspace/active`（切换已存在目录），Bearer 鉴权、拒越界/非法 JSON（401/400），成功更新当前工作区并返回 `{"path","workspace"}`；`/config.json` 的 `workspace` 取当前值，`server.workspacesRoot` 仅鉴权后返回；`/acp` 新连接以后端当前 `workspace` 为 cwd；`capabilities.workspaceCreate=true`（`workspaceFiles`/`fileSearch` 仍 false）。
- 前端 `platform/policy.ts`、`runtimeConfig.ts`：新增 `workspaceCreate` 能力；`ServerSettings` 能力清单显示「新建工作区」。
- 前端 `workspace.ts`：`createWorkspace(path)` 与浏览器版 `setActiveWorkspace` 走服务端 HTTP 路由（Bearer token），桌面端仍走 `invoke("create_workspace")` / `invoke("workspace_set_active")`；`App.tsx` 的 `submitNewProject` 改用 `createWorkspace`，`canCreateProject={platform.workspaceFiles || platform.workspaceCreate}`；`NewProjectDialog` 在非桌面宿主改显示 Linux 风格占位路径；新增英文条目「服务器返回了无法识别的工作区路径」。
- 测试 `apps/server/tests/server.rs` 新增 `workspace_routes_are_authenticated_and_confined_to_the_root`；前端新增 `ui/src/workspace.remote.test.ts`（4 个用例）。

### 验证结果

| 检查 | 结果 |
|---|---|
| WSL `cargo fmt -- --check` / `cargo clippy --all-targets -- -D warnings` | exit 0 |
| WSL `cargo test`（apps/server） | 23 单元 + 9 集成全过 |
| Windows `cargo test --offline`（apps/server） | 22 单元 + 7 集成全过（websocket 2 个 unix-only 跳过） |
| `npm --prefix ui test -- --run` | 292 文件通过 / 1 skipped；2447 用例通过 / 3 skipped |
| `npm --prefix ui run build` | 成功 |
| `node scripts/check-specs.mjs` | 0 findings |

浏览器实测（ego 浏览器，实时服务 `http://172.27.253.236:8792/`，`--dist /mnt/g/Siduo/ui/dist`）：

1. 左侧出现「新建工作区」按钮（M1 时隐藏）；点击后对话框可输入名称/路径（占位提示为 Linux 风格绝对路径）。
2. 填「网页端工作区」+ `/home/zuoyunlai/goose-spike/web-demo` → 点击「创建工作区」→ 对话框关闭、侧栏出现「网页端工作区 0」，无错误提示。
3. WSL 侧确认 `/home/zuoyunlai/goose-spike/web-demo` 已创建；`GET /config.json`（Bearer）返回 `workspace=/home/zuoyunlai/goose-spike/web-demo`、`server.workspacesRoot=/home/zuoyunlai/goose-spike`、`capabilities.workspaceCreate=true`。
4. 在新工作区点「新建会话」：会话标题显示 `/home/zuoyunlai/goose-spike/web-demo`，输入区可用、无 alert。
5. 发送「请只回复两个字：好的」→ 收到真实模型回复「好的」，页脚显示 `/home/zuoyunlai/goose-spike/web-demo` 与 `OpenAI / deepseek-flash`。

说明：实测时服务重启后 WSL `/tmp/siduo-live.env.norm` 已被清理导致首次启动未加载 provider，已从源 env 文件重新生成并重启，随后对话成功。实测完成后 `/home/zuoyunlai/goose-spike/web-demo` 保留在 WSL 作为演示工作区。

## M2 第一切片：网页端多后端（stdio 外部后端）（2026-12-29）

规格见 `PRODUCT.md` FR-019 / FR-020、AC-022 / AC-023、SC-007；实现细节见 `TECH.md` §5.4。

### 改动

- 服务端 `apps/server/src/backends.rs`（新增）：兼容桌面端 schema 的 `BackendProfile`/`BackendTransport`/`BackendsFile`，`BackendStore` 读写 `<data-dir>/backends.json` 与 `backend-secrets.json`（Unix 0600，加载时把值注册进日志脱敏表）；列表/保存/删除/选择/设为默认/静态测试/env 与 token 的 set/clear/present/状态/启动规格；仅支持内置 goose 与外部 stdio ACP 后端，WebSocket/SSH/终端类型保存与选择返回明确错误。
- 服务端 `bridge.rs`：新增 `run_acp_session_with(stream, &BackendLaunch, log)`（args/cwd/env_clear/envs）；`http.rs` 新增 `/api/backends*` 全套路由（Bearer 鉴权、先读体再鉴权、凭据只写不读）、`/config.json` 鉴权后下发 `backends` 与 `capabilities.backends=true`、`/acp?backend=<id>` 在升级前解析启动规格；`main.rs` 构造 `BackendStore` 注入状态。
- 前端：新增 `serverClient.ts`；`backendAdmin.ts` 后端函数按 `isTauri()` 分派 HTTP/invoke；`useBackendList.ts` 在浏览器等 `capabilities.backends` 且会话 `status=ready` 后拉取；`policy.ts`/`runtimeConfig.ts` 增 `backends` 能力；`SettingsDialog` 服务器宿主放行「后端」分区；`App.tsx` 选择器切换后浏览器整页重载，网页端暂隐藏协作模板/并行扇出/跨后端 handoff；`BackendSettings.tsx` 改用 `testBackend/saveBackend`、浏览器切换后重载、终端托管给出不支持提示；凭据说明改为宿主中性文案并补英文。
- 文档：`PRODUCT.md` 修订 FR-019/FR-020/AC-022/AC-023 与假设；`TECH.md` 新增 §5.4 与复杂度跟踪行；`TASKS.md` T021/T022 勾选，T023 保留并列出收尾项。

### 自动化验证

| 检查 | 结果 |
|---|---|
| WSL `cargo fmt --check` / `cargo clippy --all-targets -- -D warnings`（apps/server） | exit 0 |
| WSL `cargo test`（apps/server） | 27 单元 + 11 集成全过 |
| `npm --prefix ui test -- --run` | 293 文件通过 / 1 skipped；2451 用例通过 / 3 skipped |
| `npm --prefix ui run build` | 成功（`index-WKvx9nq1.js`，之后仅改文案重建仍成功） |
| `node scripts/check-specs.mjs` | 0 findings |

### WSL 实时服务验证（172.27.253.236:8792）

HTTP（Python urllib，经 `/pair` 换客户端 token）：

1. `POST /api/backends/save` 保存 `goose-ext`（`name="goose (外部 stdio)"`，transport `kind=stdio`，`command=/home/zuoyunlai/goose-spike/goose-acp`，`args=[]`，`cwd=""`，`envNames=[GOOSE_PROVIDER,GOOSE_MODEL,OPENAI_API_KEY,OPENAI_BASE_URL]`）→ 200，列表含 `bundled`、`goose-ext`。
2. 对 4 个变量 `POST /api/backends/env/set` → 均 200，`echoed_value=False`（响应不含值）；`env/present` 两个查询返回 `True`；`POST /api/backends/test` → `ok=True`、hash 长度 40；`select goose-ext` → `activeId=goose-ext`；`GET /config.json` 中 `backends.activeId=goose-ext`、`capabilities.backends=True`、响应不含 API Key。

浏览器实测（ego 浏览器加载新 `ui/dist`）：

1. 新建会话后输入框出现「后端」下拉：`value=goose-ext`，选项 `["goose (外部 stdio)", "goose（内置）"]`（首帧曾因 `useBackendList` 在 bootstrap 写入前请求失败而不显示，已改为浏览器等 `status === "ready"` 再拉取并重建 UI）。
2. 在 `goose-ext` 上发送「请只回复两个字：好的」：首次返回 401（原因：演示脚本解析 env 文件时未去掉 `OPENAI_BASE_URL` 行内注释，把注释与空格存成变量值，后端请求 URL 变成 `https://api.deepseek.com/v1        # …/chat/completions`）；改为 `source` 环境文件后用 `os.environ` 重新 `env/set` 4 个值（均不含空白），刷新页面重试 → 回复「好的」，无错误，页脚 `OpenAI/deepseek-flash`，后端下拉仍为 `goose (外部 stdio)`。
3. 通过下拉切到 `bundled`：`/config.json` 的 `backends.activeId` 变为 `bundled`，页面重载后新建会话的下拉 `value=bundled`，选项顺序 `["goose（内置）", "goose (外部 stdio)"]`。
4. 打开设置：导航为 `["服务器", "后端"]`；「后端」分区展示 `goose（内置）`（活动中）与 `goose (外部 stdio)`（stdio、命令路径、id `goose-ext`、启用/设为默认后端/测试连接）。

演示服务最终状态：`--workspace /home/zuoyunlai/goose-spike/workspace`，活动后端 `bundled`，数据目录 `/tmp/siduo-live-data`（保留 `goose-ext` 配置与 0600 凭据文件），`workspace` 与此前新建的 `web-demo` 工作区仍在。

### 剩余（T023 未勾选）

预设解析、发现向导、实时连接测试、WebSocket/SSH/终端托管后端、独立默认后端语义、网页端多后端并行扇出/协作模板/跨后端 handoff、切换后保留工作区与当前会话（当前整页重载）。

## T023 增量：实时连接测试、预设与发现（2026-12-29）

- 服务端 `backends.rs`：新增 9 个预设（goose、claude-code、codex、gemini、kimi、qwen-code、qoder、codebuddy、antigravity，与 UI `backendPresets.ts` 对齐）+ PATH 探测；`probe_presets()`、`discover()`（返回 `DiscoveredBackend` 形态与 `group` 分类）、`resolve_preset(id)`（缺依赖/未知返回 400）；`test(raw, workspace)` 对已确认指纹的 stdio 后端执行真实 `initialize` 握手（5 秒预算，返回 `live{agentName,agentVersion,protocolVersion,capabilities}`、`reason`、`elapsedMs`），未确认指纹仍只做静态检查。HTTP `test/discover/presets/probe/presets/resolve` 已接通。单测新增 `live_test_reads_agent_info_from_a_confirmed_stdio_backend`。
- 自动化：WSL `cargo fmt --check`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` → **28 单元 + 11 集成全过**；Windows `cargo test --offline` 复跑结果见下；UI 本轮未改代码（`npm --prefix ui run build` 仍用上一轮产物）。
- 实时服务（重启后启动 token `8cb5…`，数据目录保留 `goose-ext`）HTTP 验证：
  - `GET /api/backends` → `activeId=bundled`，ids `["bundled","goose-ext"]`；
  - `POST /api/backends/test`（`goose-ext` 带 `trustedHash`）→ `ok=true, confirmed=true, live={agentName:"goose", agentVersion:"1.64.0", protocolVersion:1, capabilities:{…}}, elapsedMs=258, reason=null`；
  - `POST /api/backends/discover` → 9 项；`claude-code`/`codex` 为 `discovered`（服务器 PATH 上 `node`、`npx` 可用），其余 `not-found`；`presets/probe` → `node/npx` available=true，其余 false；`presets/resolve {"id":"goose"}` → 400 `{"error":"缺少依赖：goose"}`（本机未安装 goose CLI，符合预期）。
- 浏览器实测（ego，设置 →「后端」→ 点 `goose (外部 stdio)` 的「测试连接」）：显示 **连接正常 · 耗时 258 毫秒 / 智能体：goose 1.64.0 / 协议版本 1**，无错误提示；凭据说明文案已为宿主中性版本。
- 演示服务最终仍以 `bundled` 为活动后端，`goose-ext` 配置与 0600 凭据文件保留在 `/tmp/siduo-live-data`。

## T023 增量 2：`ws://` WebSocket 外部后端（2026-12-29）

- 代码：`ws.rs` 新增无掩码服务端帧读取 `read_server_frame` 与客户端掩码帧写出 `write_masked_frame`；`bridge.rs` 新增 `run_acp_websocket`（上游握手、`Sec-WebSocket-Accept` 校验、双向帧转发与 ping/pong/close/分片、任一端关闭即清理）；`backends.rs` 的 `WebSocket` transport 可保存并选择 `ws://`（`wss://` 可保存但选择/启动报「当前无 TLS 客户端」），`BackendLaunch.websocket` 携带 URL 与 `backend-secrets.json` 中的 token，握手时以 `Authorization: Bearer` 发送；`http.rs` 的 `/acp` 按 `launch.websocket` 走该桥。
- 验证：WSL `cargo fmt -- --check`、`clippy --all-targets -- -D warnings` exit 0；`cargo test` → **28 单元 + 11 集成全过**；Windows `cargo test --offline` → 26 单元 + 8 集成全过；release 构建成功。端到端手工验证（WSL，临时 Node `ws` 假上游监听 127.0.0.1:8799）：`save ws-demo (ws://127.0.0.1:8799/acp)` → `select ws-demo` → 浏览器侧 WS 连 `/acp` 发 `initialize` → 收到 `{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"ws-upstream"},"tag":"upstream-ws"}}` → 切回 `bundled` 并删除 `ws-demo`，均为 200。上游为明文 `ws://`，未做 `wss://`（无 TLS 客户端）与上游 WS 集成测试（只有手工验证记录）。
- 演示服务重启后的启动 token 为 `4af4…`；`/tmp/siduo-live-data` 中的 `goose-ext` 保留，活动后端 `bundled`。

## M3 第二切片：网页端只读 Git 面板（2026-12-29）

规格见 `PRODUCT.md` FR-022 / AC-025 / SC-009；实现见 `TECH.md` §5.5。

- 服务端 `apps/server/src/git.rs`（新增）：`status`（`rev-parse --abbrev-ref HEAD` + `status --porcelain=v1 -z`，解析 `branch/files[{path,indexStatus,worktreeStatus,untracked,conflicted}]/truncated`，最多 500 文件）、`log`（`--no-show-signature --max-count N --pretty=format:%H%x1f%h%x1f%s%x1f%an%x1f%ar --`，limit 默认 30、范围 1–100）、`diff`（相对路径校验，`--no-ext-diff --no-textconv --unified=3 [--cached] -- <path>`，1 MiB 截断）；git 命令带 `GIT_TERMINAL_PROMPT=0`，cwd 用 `-C` 指定。2 个单元测试（临时 git 仓库；无 git 时跳过）。
- 服务端 `http.rs`：`POST /api/git/{status,log,diff}`，先读体再鉴权（401），只作用于 `current_workspace(state)`；`capabilities` 增补 `git: true`；`main.rs` 注册 `mod git`。
- 前端：新增 `ui/src/gitAdmin.ts`（类型与 `gitStatus/gitLog/gitDiff`，按宿主走 invoke 或 `/api/git/*`）；`GitPanel.tsx` 改用这些函数，能力门由 `desktop` 改为 `git`（无能力时提示不变）；`policy.ts`/`runtimeConfig.ts` 增加 `git` 能力键；`ServerSettings` 能力清单显示「Git 面板」（对应 i18n 英文条目已随并发提交 dcf9fa9a 进入 HEAD）；新增 `gitAdmin.remote.test.ts`。
- 自动化：WSL `cargo fmt --check`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` → **30 单元 + 11 集成全过**；Windows `cargo test --offline` → 28 单元 + 8 集成全过；UI 全量 → **295 文件通过 / 1 skipped，2465 用例通过 / 3 skipped**；`npm --prefix ui run build` 成功；`check-specs` 0 findings。
- HTTP 实测（WSL 实时服务，重启后的启动 token `3e9e…`；在 `--workspace /home/zuoyunlai/goose-spike/workspace` 里 `git init` 并提交 `git-demo.txt` 后追加 `world` 行）：
  - `/config.json` → `capabilities.git=true`；
  - `POST /api/git/status`（Bearer）→ `branch=master`，`files=[{path:"git-demo.txt", indexStatus:" ", worktreeStatus:"M", untracked:false, conflicted:false}]`；
  - `POST /api/git/log {"limit":5}` → 首条 `{shortHash:"d83876b", subject:"初始化演示文件", author:"Demo", …}`；
  - `POST /api/git/diff {"path":"git-demo.txt","staged":false}` → 200 且含 `+world`；
  - `POST /api/git/diff {"path":"../x"}` → 400 `无效的文件路径`；未鉴权 `/api/git/status` → 401。
- 浏览器实测（ego，打开新链接并点右栏「Git」页签）：显示 `master`、`1 个变更`、`未暂存 (1)`、`M git-demo.txt`、`最近提交 d83876b 初始化演示文件`，无「仅在桌面端可用」提示；点击 `git-demo.txt` 后显示 `diff --git … @@ -1 +1,2 @@ hello +world`。
- 说明：演示 workspace 新增了 `.git`（本地演示用，不入仓库）；Git 面板为只读；App 的分支徽标探测仍仅桌面执行。

## M3 第三切片：文件树只读浏览、文本预览与文件名搜索（2026-12-29）

规格见 `PRODUCT.md` FR-023 / AC-026 / SC-010；实现见 `TECH.md` §5.6。

- 服务端 `apps/server/src/files.rs`（新增）：`list`（目录优先排序、最多 500 项、跳过符号链接与 `node_modules`/`target`/`dist`/`build`/`.git` 等忽略目录）、`read_text`（≤200 KB、UTF-8）、`meta`（kind 仅 `text`/`markdown`，带 size/mtimeMs）、`search`（文件名大小写不敏感，访问 ≤5000/结果 ≤100）；`resolve_within` 拒绝绝对路径/`..`/符号链接逃逸；2 个单测。`http.rs` 新增鉴权路由 `/api/files/{list,read,meta,search}`（仅当前工作区）；`capabilities.workspaceFiles=true`、`fileSearch=true`。
- 前端：`fileAdmin.ts`（桌面 invoke / 浏览器 HTTP）；`remoteAdmin.scopedListDir`、`filePreview/registry.ts`（`storedBootstrap() !== null` 判定浏览器并走 HTTP 读文本/元信息）、`useFilePreview`、`App.searchFiles` 接入；`serverClient.ts` 加 `browserHost()`；`WorkspaceTree` 浏览器不启动 Tauri watcher（轮询刷新）、新建/重命名/删除禁用并显示「网页端当前为只读浏览，新建、重命名与删除不可用」；`FilePreview` 的「编辑」在浏览器禁用；`NewProjectDialog` 的「选择目录…」仅桌面启用；i18n 补英文。
- 自动化：WSL `fmt --check` / `clippy -D warnings` exit 0；`cargo test` → **32 单元 + 11 集成全过**；UI 全量 → **295 文件通过 / 1 skipped、2465 用例通过 / 3 skipped**；`npm --prefix ui run build` 成功；`check-specs` 0 findings。
- 浏览器实测（ego，重启后的启动 token `9c28…`，`--workspace /home/zuoyunlai/goose-spike/workspace`）：点右栏「文件」页签 → 文件树出现 `git-demo.txt`（无「仅桌面端可用」提示）→ 点文件显示预览 `3 行 · 12 B`、行号 `1 hello / 2 world / 3`；只读提示「网页端当前为只读浏览，新建、重命名与删除不可用」可见，新建文件/新建文件夹/重命名/删除按钮均 `disabled=true`，预览区「编辑」按钮 `disabled=true`。首轮实测时只读提示与本机判定曾因 `isTauri()` 在 jsdom 测试中为 false 触发 8 个测试失败，改用 `browserHost()`（无配对 bootstrap 时按桌面处理）后恢复，受影响测试文件 98 用例全过。
- 限制：只读；仅文本/Markdown 预览（图片/音视频/HTML 不支持，统一按文本读取，非 UTF-8 会在读取时报错）；附加文件到上下文、符号搜索仍仅桌面；文件树 5 秒轮询。
- 演示服务在 `--workspace` 的 `git-demo.txt` 与 `.git` 仍保留（本地演示用）。

## M3 第四切片：文件写操作（新建/重命名/删除/编辑保存）（2026-12-29）

规格见 `PRODUCT.md` FR-024 / AC-027；实现见 `TECH.md` §5.6 增量。

- 服务端 `files.rs` 新增 `create_entry` / `rename_entry` / `delete_entry` / `write_text`（父目录与已有文件 canonical 校验在工作区内、不得覆盖已存在、不得重命名/删除根、写入 ≤ 8 MiB、目标不得是目录）；`http.rs` 新增 `/api/files/create|write|rename|delete`（Bearer 鉴权、仅当前工作区）；`capabilities.workspaceWrite=true`；单测新增 `creates_renames_writes_and_deletes_inside_the_workspace`。
- 前端：`fileAdmin.ts` 增加 `writeWorkspaceFile/createWorkspaceEntry/renameWorkspaceEntry/deleteWorkspaceEntry`；`WorkspaceTree` 的新建/重命名/删除改用之，写锁条件改为 `isRemote || (browserHost() && !capabilities.workspaceWrite)`；`FilePreview` 的「编辑」同条件；`App.saveFile` 改用 `writeWorkspaceFile`；`policy/runtimeConfig/ServerSettings` 增加 `workspaceWrite` 与「编辑与写入」文案（i18n 英文已补）。
- 自动化：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` → **33 单元 + 11 集成全过**；UI 全量 → **295 文件通过 / 1 skipped、2465 用例通过 / 3 skipped**；`npm --prefix ui run build` 成功；`check-specs` 0 findings；Windows 离线复跑结果见本轮回复。
- HTTP 实测（重启后的启动 token `2bd7…`）：`create web-new.txt` 200 → `write "created from web\n"` 200 → `read` 返回内容 → `rename` 200 → `delete` 200；`create ../escape.txt` 400「路径必须位于工作区内」；未鉴权 `write` 401。
- 浏览器实测（ego，`--workspace /home/zuoyunlai/goose-spike/workspace`）：右栏「文件」打开 `git-demo.txt` → 「编辑」按钮可用（`disabled=false`）→ 进入编辑态文本框显示 `hello\nworld\n` → 改为 `hello\nworld\nedited-from-web\n` → 点「保存」→ WSL 磁盘文件内容为 3 行（28 字节，含 `edited-from-web`）。
- 说明：演示文件 `git-demo.txt` 现为 `hello/world/edited-from-web`；图片/音视频/HTML 预览、mention 附加、内容搜索仍待后续切片。

## 事故与改进：后端启动失败原因透传（2026-12-29）

- 现象：用户截图显示页面红色横幅 `ACP connection closed`，无法新建会话。
- 根因：活动后端被用户在发现向导/后端页切换为预设 `claude-code`（`npx -y @agentclientprotocol/claude-agent-acp@0.116.0`），WSL 中 `~/.npm/_npx/3a1d2eddb26211ba/package.json` 缺失导致 npx 启动即退出 → 子进程死亡 → WS 断开 → 页面仅显示 SDK 的笼统 `ACP connection closed`（同时保存了 `codex` 预设）。处置：把活动后端切回 `bundled`，验证 `initialize` 返回 `protocolVersion: 1`；删除损坏的 npx 缓存目录 `~/.npm/_npx/3a1d2eddb26211ba`（下次使用时会重新下载，是否可下载取决于网络）；`claude-code`/`codex` 两个预设保留但当前不可用，可在「设置 → 后端」删除。
- 改进（本次提交）：
  - `apps/server/src/ws.rs`：新增 `write_close_with_reason(code, reason)`（reason UTF-8 截断到 ≤120 字节）。
  - `apps/server/src/bridge.rs`：子进程启动失败改为发送 close 1011 + `后端启动失败：<error>`；stderr 线程记录最后一行（脱敏）；stdout 结束时若存在 stderr 尾行则发送 `后端已退出：<tail>`（否则维持 1000）；WebSocket 上游桥的拒绝也带 reason。
  - 前端：新增 `ui/src/acp/closeReason.ts`（记录/清除/读取最近 close reason）；`connection.ts` 在**创建 SDK 客户端之前**给 socket 注册 close 监听记录 `CloseEvent.reason`（此顺序是修复关键：SDK 的监听先注册会先 reject，导致先前版本 reason 尚未写入就生成了错误文案），open 时清除；`errors.ts` 的 `errorText/errorMessage` 将 `ACP connection closed` 映射为 `后端连接已断开：{reason}`。
- 验证：WSL `cargo fmt`/`cargo clippy --all-targets -- -D warnings` exit 0、`cargo test` 33 单元 + 11 集成全过；UI `errors.test.ts`/`i18n.test.ts`/`acp/connection.test.ts` 70 用例通过。服务端实测（新建命令不存在的 `bad-cmd` 并设为活动后端）：Node WS 客户端收到 `close code=1011 reason=后端启动失败：No such file or directory (os error 2)`；浏览器打开页面重试耗尽后横幅显示 `后端连接已断开：后端启动失败：No such file or directory (os error 2)`（不再出现笼统的 `ACP connection closed`）。随后切回 `bundled` 并删除 `bad-cmd`，最终 profiles 为 `bundled / claude-code / codex / goose-ext`，activeId=`bundled`。
- 说明：本轮 `npm --prefix ui run build`（tsc -b）被并发会话新增的 `ui/src/components/tmpRulerPreview.test.tsx` 类型错误（`__dirname`/`process` 未声明）阻塞，改用 `npx vite build` 直接生成 `ui/dist`（`index-DfRZ2tUG.js`）用于实测；未改动其他会话文件。启动 token 改为 `10ff…`。

## M3 第五切片：Git 分支查看与切换（2026-12-29）

规格见 `PRODUCT.md` FR-025 / AC-028；实现见 `TECH.md` §5.7。

- 服务端 `git.rs` 新增 `branch()` / `branches()` / `checkout()`：分支名校验（`[A-Za-z0-9._/-]`、≤255、非 `-`/`/` 开头、不以 `/` 或 `.lock` 结尾、无 `..`/`@{`）；`git checkout <branch>` 失败透传 stderr；`http.rs` 新增 `/api/git/branch|branches|checkout`（鉴权、当前工作区）。
- 前端 `gitAdmin.ts` 新增 `gitBranch/gitBranches/gitCheckout`；`BranchChip.tsx` 改用之；`App.tsx` 的分支探测改由 `getPlatformCapabilities().git` 门控并调用 `gitBranch`，网页端打开会话后即可见分支控件；`BranchChip.test.tsx` mock 补 `isTauri: () => true`。
- 验证：WSL `cargo fmt` / `clippy -D warnings` exit 0；`cargo test` → **34 单元 + 11 集成全过**；UI 相关测试（`gitAdmin.remote`/`BranchChip`/`GitPanel`/`i18n`）17 用例通过；`npm --prefix ui run build` 本轮成功（并发会话已移除 `tmpRulerPreview.test.tsx` 的类型问题）。
- HTTP 实测（重启后的启动 token `7eb3…`，演示仓库先在 `master` 上创建了 `web-branch`）：`branch` 200 `master`；`branches` 200 `{branches:["master","web-branch"], current:"master"}`；`checkout web-branch` 200 后 `branch`=`web-branch`；`checkout master` 200；`checkout --force` 400「分支名不合法」；未鉴权 `branches` 401。
- 浏览器实测（ego）：打开会话后出现分支控件（`title="master"`），点击弹出列表 `master`/`web-branch`；选择 `web-branch` 后控件标题变 `web-branch`；再选回 `master` 后控件恢复 `master`（演示仓库最终留在 `master`，`web-branch` 分支保留供演示）。
- 说明：Git 的 stage/commit/fetch/push 仍未在网页端提供（桌面 GitPanel 同样只读）；分支切换会真实执行 `git checkout`（有未提交冲突时会把 git 错误显示出来）。

## M3 第六切片：网页端图片预览（2026-12-29）

规格见 `PRODUCT.md` FR-026 / AC-029；实现见 `TECH.md` §5.8。

- 服务端 `files.rs`：`meta` 对 `png/jpg/jpeg/gif/webp/bmp/svg/ico/avif` 返回 `kind:"image"` 与对应 MIME；新增 `read_image`（`resolve_within`、普通文件、≤20 MB、扩展名白名单、base64 data URL）；`http.rs` 增加 `/api/files/image`（鉴权、仅当前工作区）。单测 `reports_and_reads_image_files_as_data_urls`。
- 前端：`fileAdmin.readWorkspaceImage`；`filePreview/registry.ts` 的 `loadImage` 在浏览器宿主走 HTTP data URL。
- 验证：WSL `cargo fmt` / `clippy -D warnings` exit 0；`cargo test` → **35 单元 + 11 集成全过**；UI 相关 3 个测试文件 68 用例通过；`npm --prefix ui run build` 成功；Windows 离线测试结果见本轮回复。
- 实测（重启后的启动 token `8caa…`，演示 workspace 新增 1×1 红 PNG `demo.png` 70 字节）：浏览器打开 `?img=1` → 右栏「文件」出现 `demo.png` → 点击后页面出现 `<img alt="demo.png" src="data:image/png;base64,iVBOR...">`，无错误提示；文本/Markdown/文件树/Git 未受影响（同一页面底部仍显示 `master` 与旧会话）。
- 限制：原图整张 base64（不做 `maxDimension` 缩放，>20 MB 拒绝）；HTML/音视频预览、mention 附件、内容搜索、符号索引仍待后续。

## M2 收尾：独立默认后端与切换后保留视图（2026-12-29）

- 服务端 `backends.rs`：`BackendsFile.defaultId`；启动时 `activeId=defaultId`（缺省/非法回退为当前 active 并补写默认）；列表/配置返回 `defaultId`；`set-default` 只写 `defaultId`，`select` 只写 `activeId`，删除默认回退；集成测试同步。
- 前端：`BackendListView.defaultId`；`BackendSettings` 显示「默认」徽标、已默认时禁用设默认按钮、网页端设默认不再重载；切换/删除后端用 `reloadPreservingWorkspace(workspace)`（先更新 `sessionStorage["siduo.bootstrap"].cwd` 再重载），`App.tsx` 下拉切换同理。
- 验证：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` → **35 单元 + 11 集成全过**；UI 相关 4 文件 78 用例通过；`npm --prefix ui run build` 成功；演示服务（启动 token `c033…`）`GET /api/backends` → `activeId=bundled, defaultId=bundled`；`set-default goose-ext` → `activeId=bundled, defaultId=goose-ext`；`set-default bundled` → 两者 `bundled`。本轮未做浏览器端切换后会话恢复实测（仅编译/单测与 HTTP 实测）。
- 说明：用户要求「一次全部做完」，但 M4–M6（快照/符号索引、终端/技能/MCP/计划、事件推送与保护层对等）以及 `wss://`/SSH/终端后端/网页并行扇出等仍是大工程，本轮只完成上述可验证的 M2 收尾，不虚构完成。
- T016 宝塔真实环境反代验证仍待做。

## 设置对等第一切片与配对会话跨重启保持（2026-12-29）

对应 `PRODUCT.md` FR-028/FR-029、AC-031/AC-032；实现见 `TECH.md` §5.10/§5.11。

- 现象（用户截图）：网页端设置只有「服务器」「后端」两项，而桌面端有很多设置分区；同时网页端「后端」页显示红色 `后端操作失败：unauthorized`。
- 根因：`SettingsDialog.tsx` 在服务器宿主硬编码只显示 `server`/`backends`（M1/M2 阶段故意为之）；`Auth.client_tokens` 只在内存（`HashSet`），服务每次重启 `siduo-serve` 都会使已配对浏览器的 sessionStorage token 失效，而 `serverRequest` 直接回显服务器 `unauthorized`。
- 改动：
  - `SettingsDialog.tsx` 新增 `SERVER_SETTINGS_SECTIONS`（server/backends/general/theme/keyboard/chat/features/autonomy/workflows/metrics/collaboration）；服务器宿主按白名单显示，`collaboration` 统一按 `multiBackend` 门控；`App.tsx` 命令面板使用同一集合。
  - `auth.rs`：客户端 token 改为持久化 `clients.json`（`{version:1, tokens:[...]}`，Unix 0600），`Auth::with_store` 启动恢复，超 `max_clients`（128）淘汰最旧；`main.rs` 传 `config.data_dir.join("clients.json")`；新增单测覆盖重启保持、淘汰最旧、损坏文件回退。
  - `serverClient.ts`：401 改为可操作提示「访问令牌已失效，请重新打开服务器启动时打印的访问链接」并补 i18n。
- 验证：
  - WSL `cargo fmt` / `clippy --all-targets -- -D warnings` exit 0；`cargo test` **36 单元 + 11 集成全过**；release 构建成功。
  - UI 相关 6 文件 44 用例通过、`npm --prefix ui run build` 成功。
  - HTTP：配对 L1→C1；重启（L1→L2）后 C1 调 `GET /api/backends` 仍 200（active/default 均为 bundled，profiles bundled/claude-code/codex/goose-ext）；伪造 token 401；`clients.json` 权限 `-rw-------`（180 字节、3 个 token）。
  - 浏览器（ego）：新链接打开后设置导航出现 11 项；逐个点击 后端/主题/通用/聊天/功能开关/工具权限/工作流/本地指标/服务器 均正常显示、无「操作失败/unauthorized/TypeError」；再重启服务后用**不带 token 的地址** `?again=1` 在同一标签页重新打开，页面自动连上、设置 11 项仍在、后端页无报错。
- 说明：依赖桌面宿主命令的设置分区（模型、技能、MCP、提示词、配方、快照、定时计划、远程配对、远程工作区、日志、诊断等）仍未在网页端开放；网页端功能开关只影响当前浏览器本地，不写服务器 config。启动 token 仍每次重启变化并打印在启动 URL；已配对客户端 token 跨重启有效（0600 存储），直到被淘汰或删除。
## 设置对等第二切片：日志接口与 ACP 扩展型设置分区（2026-12-29）

对应 `PRODUCT.md` FR-030 / AC-033；实现见 `TECH.md` §5.12。

- 服务端新增 `apps/server/src/logs.rs`：`list/read/clear`（`.log` 文件、纯文件名校验、尾部读取 ≤1 MB、截断清空保持 LogSink 句柄有效）；`main.rs` 加 `mod logs;`；`http.rs` 新增鉴权路由 `/api/logs/{list,read,clear}`（`handle_logs`）。
- 前端：`logs.ts` 按 `isTauri()` 在桌面命令与 `serverRequest("/api/logs/*")` 间分流；`LogSettings.tsx` 去掉「仅桌面」门控；`SERVER_SETTINGS_SECTIONS` 追加 `recipes/skills/extensions/apps/bundles/diagnostics/logs`（共 18 项）。
- 网页端守卫：`SkillSettings` 的 `LibrarySettings`（技能投影矩阵）与「测试触发」只在桌面渲染；`BundleSettings` 的「从 catalog 导入」只在桌面渲染；`DiagnosticsSettings.exportPackage` 在网页端用 Blob `<a download>` 下载 JSON。
- 定时计划：实测报「当前后端不支持定时计划」——goose-acp 1.64.0 未实现 `_goose/unstable/schedules/list`，`schedules` 保留隐藏并在规格/TECH 中记录原因。
- 验证：
  - WSL `cargo fmt` / `clippy --all-targets -- -D warnings` exit 0；`cargo test` **38 单元 + 11 集成全过**；`cargo build --release` 成功。
  - Windows 服务端 `cargo test --offline` 36 单元 + 8 集成通过；`node scripts/check-specs.mjs` 0 findings。
  - UI：相关测试多轮通过（含 LogSettings 改为服务端用例、SettingsDialog.server 断言 18 分区）；全量 **297 文件 2479 用例通过（3 skipped）**；`npm --prefix ui run build` 成功。
  - HTTP（启动 token `7cf5…`）：`/api/logs/list` 200 `[{day:20816,name:"siduo-serve.log",size:57469}]`；`/api/logs/read` 200（310 字符尾部，含 `[INFO] [pair] issued a client token`）；未鉴权 401；`../etc/passwd.log` 400「无效的日志文件名」。
  - 浏览器（ego）：设置导航 18 项：服务器、通用、主题、快捷键、后端、功能开关、聊天、协作模板、工具权限、技能、扩展、配方、工作流、集合包、应用、日志、诊断、本地指标；不显示 定时计划。逐个打开 技能（错误消失，只剩正文里正常的「不支持」字样）、配方（还没有配方）、扩展（默认扩展 4 个）、应用（clock 可预览/导出）、集合包（导出/导入，无 catalog 块）、日志（siduo-serve.log 56.5 KB 与内容）、诊断（「生成摘要」成功：`模型：openai / deepseek-flash linux · x86_64 · 扩展：tom, summon, Extension Manager, developer · CLI 0 · LLM 0 错误 没有错误`）均正常。
- 仍未开放（14）：模型、工作区信任、定时计划、子代理、Agent、提示词、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对、关于——依赖桌面宿主命令/凭据存储/SSH/updater 或服务端尚未实现对应路由；团队资产模块桌面实现约 900 行，本轮未移植。
## 设置对等第三切片：提示词与关于（2026-12-29）

对应 `PRODUCT.md` FR-031 / AC-034；实现见 `TECH.md` §5.13。

- 服务端新增 `apps/server/src/prompts.rs`：10 个内置提示词通过 `include_str!` 复用桌面 `apps/desktop/src-tauri/prompts/*.md`；覆盖目录为 `$XDG_CONFIG_HOME/goose/prompts` 或 `$HOME/.config/goose/prompts`（goose `Paths::config_dir()/prompts` 约定）；`list/save/reset`（名称白名单、≤1 MiB、幂等 reset）。`http.rs` 新增鉴权路由 `/api/prompts/{list,save,reset}`；`main.rs` 加 `mod prompts;`。
- 前端新增 `ui/src/promptAdmin.ts`，`PromptSettings` 按宿主分流并去掉「浏览器模式无法编辑提示词」限制；关于页在网页端从 `/config.json` 读服务端版本、隐藏桌面专属路径诊断块；白名单追加 `prompts`、`about`，网页端设置共 20 个分区。
- 验证：
  - WSL `cargo fmt` / `clippy --all-targets -- -D warnings` exit 0；`cargo test` **40 单元 + 11 集成全过**；release 构建成功。
  - UI 相关（SettingsDialog.server、SettingsDialog、PromptSettings、i18n）42 用例通过；`npm --prefix ui run build` 成功。
  - HTTP（启动 token `3b44…`）：`/api/prompts/list` 未鉴权 401；带 token 200 返回 10 个模板；`evil.md` 400「不支持的提示词」；保存 `session_name.md` 后 customized=true，reset 后 customized=false 且恢复内置内容；`~/.config/goose/prompts/` 恢复为空目录。
  - 浏览器（ego）：设置导航 20 项（新增 提示词、关于）；提示词页显示「10 个模板」并可打开编辑框（值为内置 system.md 内容）；关于页显示 `司舵 0.6.1`、运行环境 0.6.1、后端契约版本 1.0.0，无「数据目录」行、无报错。
- 仍未开放（12）：模型、工作区信任、定时计划、子代理、Agent、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对。
## 设置对等第四切片：子代理定义（2026-12-29）

对应 `PRODUCT.md` FR-032 / AC-035；实现见 `TECH.md` §5.14。

- 服务端新增 `apps/server/src/claude_agents.rs`（Cargo.toml 新增 `serde_yaml = "0.9"`，WSL 缓存已有 0.9.34）：`.claude/agents/*.md` 的 frontmatter 解析与保留式写入、项目覆盖同名全局、slug 文件名、重名校验、目录/普通文件/越界校验；`http.rs` 新增鉴权路由 `/api/agents/{list,create,update,delete}`。
- 前端新增 `ui/src/claudeAgents.ts`（桌面 `invoke` / 浏览器 `serverRequest`）；`ClaudeAgentSettings.tsx` 去掉桌面门控；白名单追加 `subagents`，网页端设置共 21 个分区。
- 验证：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` **42 单元 + 11 集成全过**；release 构建成功；Windows 服务端离线 40 单元 + 8 集成通过；UI 相关 15 用例通过 + `npm --prefix ui run build` 成功。HTTP：未鉴权 401、初始空列表、创建 `Demo Reviewer`、重名 400、更新、删除后文件清理。浏览器：子代理页新建 `Browser Test Agent` 成功、删除确认后卡片消失并显示「已删除代理“Browser Test Agent”」。
- 仍未开放（11）：模型、工作区信任、定时计划、Agent、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对。
## 设置对等第五切片：Agent 引擎设置（2026-12-29）

对应 `PRODUCT.md` FR-033 / AC-036；实现见 `TECH.md` §5.15。

- 服务端新增 `apps/server/src/engine_settings.rs`（`include_str!` 复用 `ui/src/settings/engine.json`）：`read`/`save`（goose 配置目录 `~/.config/goose/config.yaml`、类型与枚举校验、顶层键替换/空值删除、缺失文件按空配置）；`http.rs` 新增 `/api/engine/{read,save}`（鉴权）。
- 前端新增 `ui/src/engineSettings.ts` 按宿主分流；`AgentSettings.tsx` 去掉桌面门控；`has_typesafe_key` 在网页端不调用，TypeSafe API 密钥区块仅桌面渲染；白名单追加 `agent`，网页端设置共 22 个分区。
- 验证：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` **44 单元 + 11 集成全过**；release 构建成功；UI 相关（SettingsDialog.server、AgentSettings、i18n）20 用例通过 + `npm --prefix ui run build` 成功；Windows 服务端离线测试与 UI 全量结果见本轮回复。HTTP（启动 token `b1e5…`）：未鉴权 401；带 token read 返回 13 字段；非法键/值 400；保存 `GOOSE_MAX_TURNS=25`、`GOOSE_AUTO_COMPACT_THRESHOLD=0.35` 后读回一致；清空后 `config.yaml` 恢复为 `extensions: {}`。浏览器（ego）：设置 22 个分区；Agent 页显示「Agent 循环」与全部设置项、可保存、无报错。
- 仍未开放（10）：模型、工作区信任、定时计划、团队资产、MCP、Hooks、隐私、快照、远程工作区、远程配对。
## 设置对等第六切片：MCP 本地配置（2026-12-29）

对应 `PRODUCT.md` FR-034 / AC-037；实现见 `TECH.md` §5.16。本轮为纯前端改动（服务端无变更，无需重启服务）。

- `McpSettings.tsx`：`desktopHost = getPlatformCapabilities().desktop`；网页端隐藏桌面专属的 `McpRegistrySettings`（共享库），共享库提示文案按 `desktopHost && sharedLibrary` 门控；网页端追加说明「网页模式：这里的 MCP 配置保存在当前浏览器中，仅对内置 goose 后端生效。」（`i18n.ts` 补 EN）。白名单追加 `mcp`，网页端设置共 23 个分区。
- 测试：`McpSettings.test.tsx` 补 `isTauri: () => true` 桌面宿主 mock；新增 `McpSettings.web.test.tsx`（网页宿主断言）。
- 验证：UI 相关（SettingsDialog.server、McpSettings、McpSettings.web、i18n）24 用例通过；`npm --prefix ui run build` 成功；全量与 Windows 服务端结果见本轮回复。浏览器（ego）：设置 23 项（含 MCP 服务器）；MCP 页显示本地列表、无共享库块、有网页模式说明、无报错；页面内添加 `demo-mcp` 后提示「已添加，新建或重新打开会话后生效」并写入 `localStorage["siduo.mcpServers"]`；移除确认后列表为空、存储恢复 `[]`。
- 仍未开放（9）：模型、工作区信任、定时计划、团队资产、Hooks、隐私、快照、远程工作区、远程配对。
## 设置对等第七切片：隐私脱敏规则（2026-12-29）

对应 `PRODUCT.md` FR-035 / AC-038；实现见 `TECH.md` §5.17。

- 服务端新增 `apps/server/src/redaction.rs`（10 条内置规则同桌面、`~/.config/goose/redaction.yaml`、规则校验、预览、带缓存的内置+自定义规则）；`http.rs` 新增 `/api/redaction/{get,save,preview}`；`logging.rs` 的 `LogSink::redact` 接入规则脱敏。
- 顺带修复：`main.rs` 的 `signals::install()` 提前到打印 `open:` URL 之前——集成测试 `sigterm_closes_the_listener_and_exits` 在看到该行后立刻发 SIGTERM，原先信号处理器未装会造成直接被杀（signal 15）或超时；修复后 3 次连续全过。
- 前端新增 `ui/src/redactionAdmin.ts`；`PrivacySettings.tsx` 按宿主分流、隐藏桌面重启按钮、补网页端说明与提示文案（i18n 补 EN）；白名单追加 `privacy`（网页端 24 分区）。
- 验证：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` **46 单元 + 11 集成连续 3 次全过**；release 构建成功。UI 相关（SettingsDialog.server、PrivacySettings、i18n）15 用例通过 + `npm --prefix ui run build` 成功。HTTP（启动 token `ae8b…`）：未鉴权 401；get 返回 `patterns:[]`、`builtin` 10 条；非法规则 400；保存/预览掩码正确；恢复空规则后 `redaction.yaml` 为 `patterns: []`。浏览器（ego）：设置 24 分区；隐私页显示规则路径、内置规则（10）、网页端说明，无重启按钮、无报错。
- 仍未开放（8）：模型、工作区信任、定时计划、团队资产、Hooks、快照、远程工作区、远程配对。
## 设置对等第八切片：Hooks（2026-12-29）

对应 `PRODUCT.md` FR-036 / AC-039；实现见 `TECH.md` §5.18。

- 服务端新增 `apps/server/src/hooks.rs`：读取项目/本地/用户三处 `settings.json` 的 `hooks`，事件校验、合并式增删项目 Hook、`.claude` 符号链接/越界与 1 MB 校验；`http.rs` 新增 `/api/hooks/{list,add,delete}`（鉴权）。
- 前端新增 `ui/src/hooksAdmin.ts` 按宿主分流；`HooksSettings.tsx` 去掉桌面门控；白名单追加 `hooks`（网页端 25 分区）。
- 验证：WSL `cargo fmt`/`clippy --all-targets -- -D warnings` exit 0；`cargo test` **49 单元 + 11 集成全过**；release 构建成功；UI 相关 15 用例通过 + `npm --prefix ui run build` 成功；Windows 服务端与 UI 全量结果见本轮回复。HTTP：未鉴权 401；初始 `[]`；非法事件/空命令 400；添加 `PreToolUse/Bash/echo siduo-demo` 后列出；删除返回 true 后为空。浏览器（ego）：设置 25 分区；Hooks 页显示「添加项目 Hook」与 36 事件/32 触发统计，无桌面提示、无报错。
- 限制：插件 `hooks/hooks.json` 未在网页端扫描；Hooks 仅对 Claude Code 这类会触发 Claude hooks 的后端有意义（内置 goose 不执行 .claude hooks）。
- 仍未开放（7）：模型、工作区信任、定时计划、团队资产、快照、远程工作区、远程配对。
## 剩余设置分区的评估结论（2026-12-29）

本轮完成隐私（FR-035，提交 eee237bb）与 Hooks（FR-036，提交 eb06e803）。网页端设置现开放 25 个分区。剩余 7 个分区经评估暂不开放，原因见 `TECH.md` §5.19：

- 模型：与 `PRODUCT.md` FR-013（provider/model/API Key 只来自服务器本机环境或后端配置）冲突，保持隐藏。
- 工作区信任：桌面宿主本地信任门语义，服务端无对应机制。
- 定时计划：goose-acp 1.64.0 未实现调度扩展方法，打开会报「当前后端不支持定时计划」。
- 团队资产：依赖桌面宿主 MCP 注册表，服务端无对应物。
- 快照：服务端不产生/保存文件快照，桌面快照模块 1732 行，入口在非 Tauri 时 no-op。
- 远程工作区：依赖 SSH 远程执行（桌面 remote_ssh.rs 2203 行），服务端只支持本机工作区。
- 远程配对：桌面配对/本地控制（pairing.rs 1915 行），服务端使用独立 token 配对模型，语义不适用。