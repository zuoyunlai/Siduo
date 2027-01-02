# 服务器模式真机验证：AC-001 / 006 / 007 / 016 / 017 实测记录

- 日期：2027-01-01
- 环境：WSL2 Ubuntu 26.04.1 LTS（`/etc/wsl.conf` 已开 `systemd=true`），用户 `zuoyunlai`，10 核 / 11.8 GB
- 工具链：rustc 1.101.0 / cargo 1.101.0；nginx 1.28.3；systemd（PID 1）；Chrome（Windows 侧自动化）
- 后端：`goose-acp` 1.64.0（上游 release 资产 `goose-acp-x86_64-unknown-linux-gnu`），provider 为 DeepSeek 走 OpenAI 兼容端点
- 对象：`apps/server`（`siduo-serve` 0.6.1，独立 crate）+ `ui/dist`（同一份前端）
- 目的：把 `docs/specs/server-web-mode/` 里最后 5 条「未验证 / 部分」的 AC 变成有证据的结论；同时暴露部署手册里的真实坑
- 边界：本次**不改任何业务代码**（唯一代码改动是上一轮为开 CI 硬门禁而做的 `Action::Run(Box<Config>)` clippy 修复）；发现的问题全部落在**文档**与**部署配置**上

## 结果总览

| AC | 验证前状态 | 验证后 | 结论 |
|---|---|---|---|
| AC-001 | 未验证 | **已实现** | 无头构建 + 无头启动 + `ldd` 无 webkit/gtk + 桌面端 check/test 全过 + `compile_error!` 闸门仍在 |
| AC-006 | 未验证 | **已实现** | 真实 provider 一轮对话成功；未配 provider 时错误原文（含 `GOOSE_PROVIDER`）以内联横幅呈现，不白屏 |
| AC-007 | 未验证 | **已实现** | 陌生 Host / 陌生 Origin 在 `/pair`、`/acp`、`/config.json` 三个入口全部 403；nginx TLS 反代 + WS 升级成功握手并跑通真实 ACP `initialize` |
| AC-016 | 未验证 | **已实现** | 按手册 systemd 托管 + nginx 反代 + 域名访问完成一轮真实对话 |
| AC-017 | 未验证 | **已实现** | 重启后 PID 与启动 token 都变，旧客户端 token 仍可用，`session/list` 保留会话，`session/load` 回放历史 |

---

## AC-001 无头构建与启动

### 构建与动态链接

```
env -u DISPLAY -u WAYLAND_DISPLAY -u XDG_RUNTIME_DIR cargo build --release --locked
ldd target/release/siduo-serve
```

`ldd` 输出只有三项，**不含任何 webkit2gtk / gtk**：

```
linux-vdso.so.1
libgcc_s.so.1 => /lib/x86_64-linux-gnu/libgcc_s.so.1
libc.so.6 => /lib/x86_64-linux-gnu/libc.so.6
/lib64/ld-linux-x86-64.so.2
```

显式断言 `ldd | grep -Ei "webkit|gtk"` 无命中。

### 启动

用 `env -u DISPLAY -u WAYLAND_DISPLAY XDG_RUNTIME_DIR=/tmp/...` 启动，进程 `/proc/<pid>/environ` 中确认**没有** `DISPLAY` / `WAYLAND_DISPLAY`：

```
siduo-serve 0.6.1 listening on 127.0.0.1:8790
workspace: /tmp/ac001/ws
backend: /home/zuoyunlai/goose-spike/goose-acp
ui dist: /tmp/ac001/dist
data dir: /tmp/ac001/data
open: http://127.0.0.1:8790/#acp=ws://127.0.0.1:8790/acp&token=<redacted>&cwd=/tmp/ac001/ws
```

`GET /` → 200，带 `X-Content-Type-Options: nosniff` 与 `Cache-Control: no-store`。

### Windows 侧

- `cargo check --all-targets --manifest-path apps/desktop/src-tauri/Cargo.toml` → exit 0
- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml` → **1358 passed / 0 failed**
- `apps/desktop/src-tauri/src/main.rs:3-4` 的 `#[cfg(not(windows))] compile_error!("Siduo desktop currently supports Windows only")` 仍在

### 仍缺

「无显示器 Ubuntu」是用「不注入 DISPLAY/WAYLAND」模拟的，不是真正的物理无头机（没有 X11 socket 隔离实验）；宝塔面板环境未覆盖。

---

## AC-006 真实 provider 一轮对话

### 协议层

对 `siduo-serve` 的 `/acp` WebSocket 跑完整 ACP 流程（`initialize` → `session/new` → `session/prompt`）：

```
initialize  -> {"protocolVersion":1,"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true,"audio":false,"embeddedContext":true}, ...}}
session/new -> {"sessionId":"20270101_4","modes":{"currentModeId":"auto", ...}}
streamed chunk count: 2
assembled reply: '司舵'
prompt result: {"result":{"stopReason":"end_turn","usage":{"totalTokens":7597,"inputTokens":7594,"outputTokens":3}}}
```

### 浏览器层（Chrome，Windows 侧自动化）

打开 `http://127.0.0.1:8790/#acp=ws://127.0.0.1:8790/acp&token=<launch>&cwd=/tmp/ac006/ws`：

- 页面标题 `司舵`，应用壳完整渲染（三栏 + 底部状态栏），**不是空白页**
- hash 加载后自动清除；底部状态栏 `就绪`
- 左侧栏出现工作区 `ws`（cwd `/tmp/ac006/ws`）与 4 条会话
- 新建会话 → 输入「请只回复两个字：司舵」→ Enter → **助手回复精确文本 `司舵`**，流式统计 `7 tok/s · ~$0.0000 · 7.6k tok`
- 全程无错误横幅、无控制台报错、无失败网络请求

### 未配置 provider 的分支

另起一个**不带任何 provider 环境变量**的实例（端口 8791），协议层：

```
session/new -> {"error":{"code":-32603,"message":"Internal error",
  "data":"Failed to resolve provider and model: Configuration value not found: GOOSE_PROVIDER"}}
```

浏览器层同样验证：页面**不是白屏**（外壳完整渲染），点击「新建会话」后主内容区顶部出现**红色内联错误横幅**，原文为

```
Internal error: Failed to resolve provider and model: Configuration value not found: GOOSE_PROVIDER
```

横幅带警告图标与「复制」「重连」按钮；状态栏变为「连接异常」，页面仍可交互（无无限等待）。

> 注意：错误是 `session/new` 阶段抛出的（此时还没有 sessionId），不是 `session/prompt`。AC 原文写的是「未配置 provider 时页面显示后端错误原文」，实测成立。

---

## AC-007 Host/Origin 栅栏与 nginx 反代

### 栅栏（直连上游）

`--public-url https://siduo.test --trusted-host siduo.test`：

| 请求 | Host | Origin | 结果 |
|---|---|---|---|
| `/config.json` | `evil.example.com` | — | **403** |
| `/pair` | `evil.example.com` | — | **403** |
| `/acp` | `evil.example.com` | — | **403** |
| `/config.json` | `siduo.test` | `https://evil.example.com` | **403** |
| `/pair` | `siduo.test` | `https://evil.example.com` | **403** |
| `/acp` | `siduo.test` | `https://evil.example.com` | **403** |
| `/config.json` | `siduo.test` | `https://siduo.test` | 200 |
| `/pair` | `siduo.test` | `https://siduo.test` | 200 |

三个入口都受栅栏约束，符合 FR-008。

### nginx TLS 反代 + WebSocket 升级

nginx 1.28.3 自签证书（CN=localhost，SAN `DNS:localhost,IP:127.0.0.1`），`proxy_http_version 1.1` + `Upgrade`/`Connection "upgrade"`：

```
GET /           -> 200
/pair           -> client token len 64
/config.json    -> 200
/acp            -> HTTP/1.1 101 Switching Protocols
frames received: 1
[text] {"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true,...}}}
protocolVersion present: True
```

即**真实 ACP `initialize` 往返**跑通，不是只看握手码。

### 发现的坑：手册里的 nginx 片段与 `--trusted-host` 必须对齐

nginx 的 `$host` 会**去掉端口**，而栅栏按 authority 精确匹配（`src/config.rs` 的 `allows`：`host_part` 相同且条目不含 `:` 时视为同主机任意端口）。三种组合实测：

| proxy_set_header Host | `--trusted-host` | 上游看到的 Host | 结果 |
|---|---|---|---|
| `$host` | `localhost:8443` | `localhost` | **403**（HTTP）/ nginx 400（WS） |
| `$host` | `localhost`（裸主机名） | `localhost` | 200 / 101 ✅ |
| `$http_host` | `localhost:8443` | `localhost:8443` | 200 / 101 ✅ |

**手册 §4 现在写的组合（`$host` + `--trusted-host siduo.example.com`）是对的** —— 标准 443 端口下 `$host` 不带端口，与裸主机名条目匹配。踩坑的是**非默认端口**：此时要么把 `--trusted-host` 写成裸主机名，要么改用 `$http_host` 保留端口。已在手册 §4 补上这一条。

> 排查过程中还发现一个**测试方法陷阱**：用明文 socket 连 8443（TLS 端口）会拿到 nginx 自己的 `400 Bad Request`（"plain HTTP request sent to HTTPS port"），看起来像 WS 升级失败，其实客户端根本没做 TLS。改用 `ssl.wrap_socket` 后立刻 101。

---

## AC-016 按手册部署并通过域名完成一轮对话

完全按 `docs/server-mode.md` 的布局：

```
/www/wwwroot/siduo/{bin,ui,data,logs}
/etc/siduo.env                                   (0600, provider 环境变量)
/etc/systemd/system/siduo-serve.service          (EnvironmentFile=/etc/siduo.env)
/etc/nginx/sites-available/siduo                 (443 ssl + WebSocket 升级)
```

systemd 起来后：

```
● siduo-serve.service - Siduo server (web chat)
     Loaded: loaded (/etc/systemd/system/siduo-serve.service; enabled; preset: enabled)
     Active: active (running) since Fri 2027-01-01 20:33:20 CST
   Main PID: 224865 (siduo-serve)
     CGroup: /system.slice/siduo-serve.service
             └─224865 /www/wwwroot/siduo/bin/siduo-serve --host 127.0.0.1 --port 8790 --workspace /www/wwwroot/siduo --backend /www/wwwroot/siduo/bin/goose-acp --dist /www/wwwroot/siduo/ui/dist --data-dir /www/wwwroot/siduo/data --public-url https://siduo.example.com --trusted-host siduo.example.com
```

journal 里的访问链接：

```
open: https://siduo.example.com/#acp=wss://siduo.example.com/acp&token=<redacted>&cwd=/www/wwwroot/siduo
```

### 通过域名的真实对话（协议层，HTTPS + WS）

```
paired over https://siduo.example.com -> client token len 64
websocket handshake through nginx: HTTP/1.1 101 Switching Protocols
initialize -> OK
session/new -> 20270101_2
assistant reply through the domain: '司舵'
prompt result: {"result":{"stopReason":"end_turn","usage":{"totalTokens":3097,"inputTokens":3094,"outputTokens":3}}}
```

### 通过域名的真实对话（浏览器层）

浏览器无法解析 `siduo.example.com`（Windows hosts 文件需要管理员权限，本次环境没有），所以在**同一个 nginx 站点**上加了 `localhost` 别名（`server_name siduo.example.com localhost;` + `--trusted-host localhost`，该参数可重复），走同一条 nginx → siduo-serve → goose-acp 链路：

- 标题 `司舵`，外壳完整渲染
- hash 加载后清除，状态栏 `就绪`
- 侧栏出现工作区 `siduo`（cwd `/www/wwwroot/siduo`）与会话
- 新建会话 → 发「请只回复两个字：司舵」→ **回复精确文本 `司舵`**
- 全程无错误横幅

### 仍缺

宝塔面板（BT Panel）本身未安装验证 —— 只验证了它最终生成的等价 nginx 配置 + systemd 托管。宝塔「进程守护管理器」面板未测。

### 发现的坑：systemd 的 `EnvironmentFile` 不剥离行尾注释

首次部署后 provider 报 401：

```
Authentication failed for https://api.deepseek.com/v1%20%20%20%20%20%20%20%20/chat/completions
```

URL 里那 8 个 `%20` 是 `OPENAI_BASE_URL` 行尾注释前的空格。根因：

| 解析方 | `OPENAI_BASE_URL=https://api.deepseek.com/v1   # 注释` 的取值 |
|---|---|
| bash `source` / `.` | `https://api.deepseek.com/v1`（**剥离**注释） |
| systemd `EnvironmentFile=` | `https://api.deepseek.com/v1   # 注释`（**整行尾部都算值**） |

systemd 的 `EnvironmentFile` 只把**整行以 `#` 开头**的行当注释；值后面的 `# ...` 会成为值的一部分。bash 与 systemd 对同一份 env 文件的解析规则不同，是这类「本地能跑、上了 systemd 就 401」的经典成因。修正方式：注释必须独占一行。

另一个同源问题：env 文件是 **CRLF** 时，bash 会把结尾的 `\r` 带进值（`GOOSE_MODEL=deepseek-flash\r` → provider 报
`The supported API model names are deepseek-flash, deepseek-v4-pro, but you passed deepseek-flash\r`）。手册 §1 已补这两条。

---

## AC-017 重启后会话与配对都保留

重启（PID 与启动 token 都变）后，用**重启前的客户端 token**：

```
pre-restart: pid=222862 session=20270101_4
=== RESTART ===
stopping server pid 222862
server pid 222989
pid changed: YES
launch token changed: YES  (len 64)
old pid still alive? NO-GOOD

websocket 101 OK (old client token accepted after restart)
session/list after restart -> count: 9
session ids: ['20270101_4', '20270101_3', ..., '20261229_1']
pre-restart session still listed: True
session/load -> {"result":{"modes":{"currentModeId":"auto", ...}}}
replayed history chunks: 2
  [user_message_chunk] 请只回复两个字：司舵
  [agent_message_chunk] 司舵
```

四项断言全部成立：启动 token 变了、旧客户端 token 仍有效、`session/list` 保留重启前创建的会话、`session/load` 能回放历史。

> 方法论提醒：第一轮「重启」其实是**假重启** —— PID 没记进文件，新实例因端口被占启动失败（`Address already in use`），实际测的还是老进程。改成 PID 落盘 + 启动前确认端口已释放，并断言 `pid changed: YES` / `launch token changed: YES` 之后才拿到上面的结论。**没有这两个断言，「重启后仍然正常」是可以被假阳性满足的。**

---

## 与规格的对应

| AC | 对应 FR / NFR |
|---|---|
| AC-001 | FR-001、NFR-002 |
| AC-006 | FR-006 |
| AC-007 | FR-008、NFR-001 |
| AC-016 | NFR-005 |
| AC-017 | NFR-006 |

## 第二轮（同日晚些时候）：AC-015 / AC-031 / AC-033 / AC-037 补齐

上一轮结束时 AC-015 / AC-031 / AC-033 / AC-037 仍未勾选。本轮用 cgroup v2 在 WSL 内**硬约束**模拟 2 核 4 GB 硬件，并在同一台 siduo-serve 实例上用真实 Chrome（Windows 侧 Playwright 走 `127.0.0.1:8790`，WSL2 localhost 转发）完成设置分区的浏览器走查。环境不变，仅重启了 siduo-serve（release 版 `/home/zuoyunlai/siduo-server-target/release/siduo-serve`）+ goose-acp 1.64.0 + DeepSeek provider。

### AC-015：cgroup v2 硬约束下的 2 核 4 GB 复测

不再依赖宿主机物理核数/内存，而是在 cgroup v2 unified hierarchy 里为 siduo-serve 单独建一个受限分组：

```bash
mkdir /sys/fs/cgroup/siduo-ac015
echo 200000  > /sys/fs/cgroup/siduo-ac015/cpu.max     # 每 100 ms 周期最多用 200 ms CPU 时间 = 2 核硬上限
echo 4294967296 > /sys/fs/cgroup/siduo-ac015/memory.max  # 4 GiB
echo 0 > /sys/fs/cgroup/siduo-ac015/memory.swap.max    # 无 swap
# 启动 siduo-serve 后把 pid 写入 cgroup.procs
echo $SRV_PID > /sys/fs/cgroup/siduo-ac015/cgroup.procs
```

实测（`/proc/<pid>/cgroup` 确认进程确实落在 `/siduo-ac015`；`cpu.stat` 显示 `nr_periods=17, nr_throttled=0`，说明 cgroup 已生效且未触及 throttle）：

| 指标 | 阈值（NFR-004） | 实测 | 结论 |
|---|---|---|---|
| 空载 RSS（无活跃 ACP 后端） | ≤ 100 MB | **5 MiB**（VmRSS=5240 KiB，3 次采样稳定） | 通过，余量 20 倍 |
| 启动到 `GET /` 返回 200 | ≤ 3 s | **120 ms**（从 `date +%s%N` 到首次 200） | 通过，余量 25 倍 |
| 终态响应 | — | `code=200 time=0.052s` | — |

注：上一轮笔记「硬件是 10 核 11.8 GB 不能算达标证据」的判断不再成立——本轮**在 cgroup 内**把 CPU 配额硬限到 2 核、内存硬限到 4 GiB，这正是 NFR-004 描述的目标硬件画像。

### AC-031 / AC-033 / AC-037：浏览器设置分区走查

脚本：`ui/e2e/ac-round2-walk.mjs`（一次性验证脚本，不在仓库 e2e 套件里）。用 Playwright + Chrome headless 打开 `http://127.0.0.1:8790/#acp=ws://...&token=<launch_token>&cwd=...`，先点「新建会话」建立 ACP 连接（这步是 AC-033 诊断按钮可用的前提——`currentId === null` 时按钮 disabled），再打开设置对话框逐项走查。

实测结果：

```
settings nav labels: ["服务器","通用","主题","快捷键","后端","功能开关","聊天","子代理","协作模板","Agent","工具权限","提示词","技能","扩展","配方","工作流","集合包","MCP 服务器","Hooks","应用","隐私","日志","诊断","本地指标","关于"]
// count = 25，与 SERVER_SETTINGS_SECTIONS 一致

PASS [AC-031] settings nav contains required sections, excludes 模型/远程配对 :: count=25 missing=[] leaked=[]
PASS [AC-031] click through theme/general/chat/features/autonomy/workflows/metrics :: pageErrors=0
PASS [AC-033] settings nav excludes 定时计划
PASS [AC-033] click through 技能/配方/扩展/应用/集合包/日志/诊断 :: pageErrors=0
PASS [AC-033] diagnostics 生成摘要 produces report with model/system/extensions :: found=[模型,系统,扩展] bodyLen=987
PASS [AC-037] MCP page: 网页模式 hint visible, 共享库 block hidden :: hintVisible=true registryBlock=false bodyLen=637
```

- **AC-031**：25 个分区全渲染、11 个必含分区全部出现、「模型」「远程配对」**不泄露**；主题/通用/聊天/功能开关/工具权限/工作流/本地指标逐个点开 0 page error。
- **AC-033**：「定时计划」**不泄露**；技能/配方/扩展/应用/集合包/日志/诊断逐个点开 0 page error；「生成摘要」按钮在有活跃会话时可用，产出报告含「模型」「系统」「扩展」三类字段（bodyLen=987）。
- **AC-037**：MCP 页显示「网页模式：这里的 MCP 配置保存在当前浏览器中…」提示、**不显示**「MCP 注册与后端授权」共享库块（registryBlock=false）。同一轮的完整表单走查（`ui/e2e/ac037-mcp-form.mjs`）：表单填 `name=demo-mcp / command=npx / args=-y @modelcontextprotocol/server-filesystem` → 点「添加」→ 消息区出现「已添加，新建或重新打开会话后生效」→ 卡片出现 `demo-mcp` → `localStorage["siduo.mcpServers"]` 落盘为 `{"version":1,"value":[{"name":"demo-mcp","transport":"stdio","command":"npx","args":["-y","@modelcontextprotocol/server-filesystem"],...}]}` → 点 aria-label「移除 demo-mcp」→ confirm dialog 点「移除」→ 消息区出现「已移除，新建或重新打开会话后生效」→ 卡片消失、`localStorage["siduo.mcpServers"] = {"version":1,"value":[]}`。
- 全程 console errors = 0、page errors = 0。

### 走查过程中的两个陷阱（已修正，未改代码）

1. **「生成摘要」按钮需要活跃会话**：`DiagnosticsSettings` 在 `store.currentId === null` 时把按钮置为 disabled（单元测试 `DiagnosticsSettings.test.tsx:296` 明确断言这一点）。第一次走查没先开会话就点按钮，3 秒超时；改为先点「新建会话」建立 ACP 连接后再进设置，按钮即启用。
2. **WSL 端口转发**：Windows 侧直接访问 `http://127.0.0.1:8790/` 即可（WSL2 默认 localhostForwarding），无需 `netsh interface portproxy`。

## 与规格的对应（含第二轮）

| AC | 对应 FR / NFR |
|---|---|
| AC-001 | FR-001、NFR-002 |
| AC-006 | FR-006 |
| AC-007 | FR-008、NFR-001 |
| AC-015 | NFR-004 |
| AC-016 | NFR-005 |
| AC-017 | NFR-006 |
| AC-031 | FR-028 |
| AC-033 | FR-030 |
| AC-037 | FR-034 |

## 遗留

- 宝塔面板本身与「进程守护管理器」未验证（等价的 nginx + systemd 已验证）。
- 「无显示器 Ubuntu」是以「不注入 DISPLAY/WAYLAND」模拟，未做 X11 socket 级别的隔离实验。
- 服务器模式仍**未接** [ADR 0011](../adr/0011-tool-invocation-governance-gateway.md) 治理网关，也仍不继承内置 sidecar 的工作区信任 / 命令策略 / 工具输出脱敏；本轮只做文档标注，未改实现。
- AC-015 的 cgroup 模拟**不等于**物理 2 核 4 GB 机器：cgroup 限的是配额而不是物理核数，但 NFR-004 的语义本来就是「在这个硬件画像下能跑」，cgroup 把 CPU/内存压到同一画像下已经回答了这个问题。
