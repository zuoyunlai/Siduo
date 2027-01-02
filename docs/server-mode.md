# 服务器模式（`siduo-serve`）部署手册

> 状态：功能已交付并持续维护（2026-01-01 起 CI 有硬门禁）。规格见 `docs/specs/server-web-mode/`。
> 桌面端仍然只支持 Windows；服务器模式是**独立的 crate**（`apps/server/`），不是桌面端的子命令，
> 也不是「装个桌面版」。网页端与桌面端加载**同一份** `ui/dist`（同一套 React 界面）。
>
> ⚠️ **保护能力不对等**：服务器模式跑的是上游未打补丁的 `goose-acp`，**不继承**内置 sidecar 的
> 工作区信任、命令策略（`forbidden`/`prompt`/`allow`）与工具输出脱敏；也**未接入**
> [ADR 0011](adr/0011-tool-invocation-governance-gateway.md) 的治理网关。
> 服务器侧只有**日志**脱敏（内置 10 条规则 + 自定义规则）。详见 §7。

## 组成

| 组件 | 说明 |
|---|---|
| `siduo-serve` | 无头 HTTP + WebSocket 服务器（`apps/server/`，不依赖 Tauri/WebKit/GTK） |
| `ui/dist` | 现有前端构建产物（Vite 构建 `ui/` 得到） |
| `goose-acp` | 上游 `aaif-goose/goose` v1.64.0 的 Linux x86_64 ACP 后端（`goose-acp-x86_64-unknown-linux-gnu.tar.gz`） |
| provider 环境变量 | `GOOSE_PROVIDER` / `GOOSE_MODEL` / 对应 API Key（只在服务器本机配置，不经过网页） |

## 1. 构建与准备（Ubuntu 22.04/24.04 x86_64）

```bash
# Rust 工具链（rustup）
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"

# 构建服务器（独立 crate，不依赖 Tauri 的系统库）
cd /path/to/Siduo
cargo build --release --manifest-path apps/server/Cargo.toml

# 前端产物：ui/dist 需与服务器版本同源（在开发机或服务器上构建 ui 均可）
ls ui/dist/index.html

# 获取 ACP 后端（校验 sha256 后解压）
curl -L -o goose-acp.tar.gz \
  https://github.com/aaif-goose/goose/releases/download/v1.64.0/goose-acp-x86_64-unknown-linux-gnu.tar.gz
sha256sum goose-acp.tar.gz   # 把实测值记入部署记录/第三方声明
tar xzf goose-acp.tar.gz     # 得到 goose-acp
chmod +x goose-acp
./goose-acp --version        # 期望：goose-acp 1.64.0

# 部署目录示例
sudo mkdir -p /www/wwwroot/siduo/{bin,ui,data,logs}
sudo cp apps/server/target/release/siduo-serve /www/wwwroot/siduo/bin/
sudo cp -r ui/dist /www/wwwroot/siduo/ui/dist
sudo cp goose-acp /www/wwwroot/siduo/bin/
```

建一个只有运行用户可读的 provider 环境文件（不要把 Key 写进命令行或脚本参数）：

```bash
sudo install -m 600 /dev/null /etc/siduo.env
sudo tee /etc/siduo.env >/dev/null <<'EOF'
# 例：DeepSeek（OpenAI 兼容端点；goose-acp 1.64 没有 deepseek provider 名，需用 openai）
GOOSE_PROVIDER=openai
GOOSE_MODEL=deepseek-flash
OPENAI_API_KEY=在这里填你的key
OPENAI_BASE_URL=https://api.deepseek.com
EOF
sudo chown siduo:siduo /etc/siduo.env   # 如使用 siduo 用户
```

> ⚠️ **env 文件的两个坑（实测踩过）**
>
> 1. **systemd 的 `EnvironmentFile` 不剥离值后面的行尾注释。** 它只把**整行以 `#` 开头**的行当注释；
>    `OPENAI_BASE_URL=https://api.deepseek.com/v1   # 兼容网关` 会被解析成
>    `https://api.deepseek.com/v1   # 兼容网关`（连注释一起进值），provider 会拿到一个带空格的 URL 而报
>    `401 Unauthorized`（URL 里出现 `%20%20...`）。
>    **bash 的 `source`/`.` 会剥离它，systemd 不会** —— 同一份文件两种解析规则，
>    于是「手工 `source` 好好的、上了 systemd 就 401」。
>    **注释必须独占一行。**
> 2. **env 文件要是 LF 而不是 CRLF。** Windows 上编辑过的文件带 `\r`，`GOOSE_MODEL=deepseek-flash\r`
>    会让 provider 报 `The supported API model names are deepseek-flash, ..., but you passed deepseek-flash\r`。
>    写完执行一次 `sed -i 's/\r$//' /etc/siduo.env`（或用 `dos2unix`）。
>
> 校验 systemd 真正读到的值（只看非密字段，Key 只报长度）：
>
> ```bash
> sudo systemd-run --wait --pipe -p EnvironmentFile=/etc/siduo.env /bin/sh -c \
>   'echo "PROVIDER=[$GOOSE_PROVIDER] MODEL=[$GOOSE_MODEL] BASE=[$OPENAI_BASE_URL] KEYLEN=${#OPENAI_API_KEY}"'
> ```

> **provider 名称注意**：`goose-acp 1.64.0` 不识别 `GOOSE_PROVIDER=deepseek`（`session/prompt` 会报 `Unknown provider: deepseek`）。
> DeepSeek 请走 OpenAI 兼容 provider：`GOOSE_PROVIDER=openai` + `OPENAI_BASE_URL=https://api.deepseek.com` + `GOOSE_MODEL=deepseek-flash`。
> 其他 OpenAI 兼容网关同理（`OPENAI_BASE_URL` 带 `/v1` 时 goose 使用 `v1/chat/completions`，不带时用 `chat/completions`）。
> 本地实测（2026-12-29）：该配置下 `session/prompt` 收到真实回复 `好的`，重启后 `session/list`/`session/load` 正常。
> 2027-01-01 在 WSL Ubuntu 上按本手册完整部署后复测：`stopReason: end_turn`，回复 `司舵`（usage 7597 tok）。

> 服务器**不使用**司舵桌面端的 Windows 凭据管理器。`GOOSE_*` 与 API Key 由 goose 自己读取环境变量或它的配置文件。
> 网页端可管理的只有**后端注册表里的凭据**（环境变量名与 token），它们存在服务器数据目录的
> `backend-secrets.json`（Unix 权限 0600），接口只返回「是否已设置」，不回读明文。
> Linux keyring 的 kernel keyring 重启会清空，所以模型供应商 Key 仍需在本机配置，不经过网页。

## 2. 启动

```bash
siduo-serve \
  --host 127.0.0.1 --port 8790 \
  --workspace /www/wwwroot/siduo \
  --backend /www/wwwroot/siduo/bin/goose-acp \
  --dist /www/wwwroot/siduo/ui/dist \
  --data-dir /www/wwwroot/siduo/data \
  --public-url https://siduo.example.com \
  --trusted-host siduo.example.com
```

- 启动后 stdout 打印 `open: https://siduo.example.com/#acp=wss://siduo.example.com/acp&token=<启动token>&cwd=<工作区>`。
- **默认只绑 `127.0.0.1`**；`--host 0.0.0.0` 通配地址会被拒绝；非回环地址需要显式 `--allow-non-loopback`，且应只在前方有 TLS 反代时使用。
- 启动 token 每次进程启动重新生成，只出现在 stdout 的 `open:` 链接里；客户端 token 由浏览器用启动 token 向 `POST /pair` 换取，持久化到数据目录的 `clients.json`（Unix 权限 0600），服务重启后仍然有效。
- 数据目录：`data/logs/siduo-serve.log`（日志，已脱敏）；可选 `data/config.json` 覆盖 `readOnly`/`branding`/`features`（非法会回退默认并告警）。
- 停止：`SIGINT`/`SIGTERM`（会关闭监听与 WebSocket、终止 `goose-acp` 子进程后退出）。

## 3. 托管

### 方式 A：systemd（推荐）

```ini
# /etc/systemd/system/siduo-serve.service
[Unit]
Description=Siduo server (web chat)
After=network.target

[Service]
User=siduo
WorkingDirectory=/www/wwwroot/siduo
EnvironmentFile=/etc/siduo.env
ExecStart=/www/wwwroot/siduo/bin/siduo-serve \
  --host 127.0.0.1 --port 8790 \
  --workspace /www/wwwroot/siduo \
  --backend /www/wwwroot/siduo/bin/goose-acp \
  --dist /www/wwwroot/siduo/ui/dist \
  --data-dir /www/wwwroot/siduo/data \
  --public-url https://siduo.example.com \
  --trusted-host siduo.example.com
Restart=on-failure
RestartSec=2

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now siduo-serve
journalctl -u siduo-serve -f          # 看启动日志与 open URL
```

> 2027-01-01 在 WSL Ubuntu（systemd 为 PID 1）上按本节实测：unit `Loaded: loaded (...; enabled; preset: enabled)`、
> `Active: active (running)`，journal 打印出 `open: https://siduo.example.com/#acp=wss://siduo.example.com/acp&token=...&cwd=/www/wwwroot/siduo`，
> 经 nginx 反代可用。
>
> 改过 unit 文件后要 `systemctl daemon-reload` —— 否则 systemd 仍用旧命令行（本次就踩到：
> 改完 `--trusted-host` 但没 reload，行为没变）。
>
> `--trusted-host` **可以重复**，多个域名/别名时写多次即可。

### 方式 B：宝塔面板「进程守护管理器」（Supervisor）

1. 在宝塔「软件商店」安装「进程守护管理器」；
2. 添加守护进程：名称 `siduo-serve`，运行用户 `siduo`，运行目录 `/www/wwwroot/siduo`，
   启动命令为上表的 `siduo-serve ... --public-url ... --trusted-host ...`；
3. 环境变量：把 `/etc/siduo.env` 内容填进守护进程的环境变量（或通过 `Environment` 方式给进程加载）；
4. 启动后在面板日志查看 `open:` 链接与 `[INFO] [server] listening ...`。

## 4. 宝塔站点反向代理（HTTPS + WebSocket）

1. 宝塔「网站 → 添加站点」，填域名 `siduo.example.com`（纯静态即可），并在站点 SSL 里申请/上传证书、开启强制 HTTPS；
2. 在站点「反向代理」中新增：目标 URL `http://127.0.0.1:8790`，开启「发送域名」为 `$host`（即把原始 Host 传给上游）；
3. 确认反向代理配置包含 WebSocket 升级头（宝塔反代模板通常带，没有则手工补）：

```nginx
location / {
    proxy_pass http://127.0.0.1:8790;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_read_timeout 3600s;
    proxy_send_timeout 3600s;
}
```

4. `--trusted-host` / `--public-url` 必须与外部访问的域名一致（否则 Host/Origin 栅栏会 403）。
5. 浏览器打开启动日志打印的 `open:` 链接（把 `#...token=...` 部分原样带上）。**启动 token 是访问凭据，不要发到公开渠道**；浏览器加载后 URL 的 hash 会被清除。

> ⚠️ **`--trusted-host` 必须与代理传给上游的 Host 对齐**（2027-01-01 实测）
>
> 栅栏按 **authority** 精确匹配上游收到的 `Host` 头（`apps/server/src/config.rs` 的 `allows`）：
> 条目里**不带端口**时，该主机的**任意端口**都算同一主机；条目**带端口**时必须逐字相等。
> 而 nginx 的 `$host` 会**去掉端口**，`$http_host` 才保留端口。三种组合实测（上游端口 8443）：
>
> | `proxy_set_header Host` | `--trusted-host` | 上游看到的 Host | 结果 |
> |---|---|---|---|
> | `$host` | `siduo.example.com:8443` | `siduo.example.com` | **403**（HTTP）/ WS 升级失败 |
> | `$host` | `siduo.example.com`（裸主机名） | `siduo.example.com` | 200 / 101 ✅ |
> | `$http_host` | `siduo.example.com:8443` | `siduo.example.com:8443` | 200 / 101 ✅ |
>
> 标准 443 端口下 `$host` 不带端口，与裸主机名条目匹配 —— 上面的写法可以直接用。
> **非默认端口**（如 `https://siduo.example.com:8443`）时二选一：
> 把 `--trusted-host` 写成**裸主机名** `siduo.example.com`，或把反代头改成 `$http_host` 并让
> `--trusted-host` 带上端口。两者不匹配就是 403「Host 不受信任」。

> 不要直接把 8790 端口暴露到公网；防火墙只放行 80/443（或你的反代端口）。

## 5. 验收自检

```bash
# 1) 静态页 200 且带安全头
curl -sI -H 'Host: siduo.example.com' https://127.0.0.1:8790/ || true
# 2) 未鉴权 /config.json 不得返回 workspace
curl -s https://siduo.example.com/config.json
# 3) 错误 token 的 /pair 必须 403；错误 token 的 /acp 必须 403
# 4) 浏览器打开 open 链接 → 标题显示司舵 → 侧栏出现工作区 → 新建会话并发送消息
# 5) 陌生 Host / Origin 必须 403（三个入口都要）
for path in /config.json /pair; do
  curl -s -o /dev/null -w "$path -> %{http_code}\n" -H 'Host: evil.example.com' "http://127.0.0.1:8790$path"
done
```

### 5.0 真机实测基线（2027-01-01）

在 WSL Ubuntu + 真实 `goose-acp` 1.64.0 + DeepSeek provider 上按本手册完整部署后实测，
可用于对照自己的环境：

| 检查项 | 实测结果 |
|---|---|
| 无头启动 | 无 DISPLAY/WAYLAND 下构建并启动成功；`ldd` 仅 `linux-vdso`/`libgcc_s`/`libc`/`ld-linux` |
| 反代握手 | `/acp` → `101 Switching Protocols`，随后真实 ACP `initialize` 返回 `protocolVersion: 1` |
| 一轮对话 | `session/prompt` → `stopReason: end_turn`，回复 `司舵`（usage 7597 tok） |
| 浏览器 | 标题 `司舵`，外壳完整渲染，hash 自动清除，状态栏 `就绪`，回复精确文本 `司舵` |
| 未配 provider | 主内容区顶部红色内联横幅：`Internal error: Failed to resolve provider and model: Configuration value not found: GOOSE_PROVIDER`；不白屏 |
| 陌生 Host / Origin | `/config.json`、`/pair`、`/acp` 三个入口全部 **403** |
| 重启 | 启动 token 变化，**旧客户端 token 仍有效**；`session/list` 保留会话，`session/load` 回放历史 |
| 退出 | SIGTERM 后 89 ms 内干净退出，已打开的 WS 关闭，无残留 `goose-acp` 子进程 |

完整记录见 [docs/evaluation/server-mode-real-host-2027-01-01.md](evaluation/server-mode-real-host-2027-01-01.md)。

### 5.1 自动化门禁

`apps/server` 是独立 workspace（自己的 `Cargo.lock` 与 `target/`），桌面 crate 的构建与测试**不覆盖**它。
服务器模式的质量门禁是：

| 门禁 | 位置 | 覆盖范围 |
|---|---|---|
| `server` job | `.github/workflows/ci.yml` | `ubuntu-latest` 上跑 rustfmt、clippy（`-D warnings`）与 `cargo test --locked`；这是**硬门禁** |
| `presubmit` | `scripts/presubmit.ps1` | 本地跑同三项（server rustfmt / server clippy / server rust tests） |
| `linux-probe` 第四枪 | `.github/workflows/linux-probe.yml` | 同机再跑一次服务器 crate 测试，作为可见性补充（非阻塞探针） |

在 Linux 上跑（覆盖 Windows 上跳过的 unix-only 用例，如 SIGTERM 清理与 WebSocket 桥接）：

```bash
cargo test --locked --manifest-path apps/server/Cargo.toml
```

`cargo deny check` 在 `apps/server/` 目录下也会跑一次：服务器 crate 有独立的依赖图，桌面 crate 的那次不覆盖它。

## 6. 常见问题

| 现象 | 原因 / 处理 |
|---|---|
| 页面 403「Host 不受信任」 | 反代没传原始 Host，或 `--trusted-host`/`--public-url` 与访问域名不一致 |
| WebSocket 连不上 / 连接异常 | 反代缺 `Upgrade`/`Connection "upgrade"` 头或缺少 `proxy_http_version 1.1` |
| 新建会话报 `GOOSE_PROVIDER` | `/etc/siduo.env` 没被进程加载，或 provider/model 名不对 |
| 启动报「找不到后端可执行文件」 | `--backend` 路径不对或没有 `+x` |
| 启动报「前端构建产物目录缺少 index.html」 | `--dist` 指向了错误的目录，先构建 `ui/` |
| 端口占用 | 换 `--port` 或查占用进程 |
| 内存增长 / 会话残留 | 每个 `/acp` 连接对应一个 `goose-acp`；WS 关闭会 kill；并发上限 `--max-connections`（默认 4） |

## 7. 已实现能力与当前限制

### 7.1 已实现（网页端与桌面端共用同一份界面）

| 能力 | 服务端路由 | 说明 |
|---|---|---|
| ACP 对话 | `GET /acp` | WebSocket 桥接 stdio / `ws://` 外部 ACP 后端；流式回复、工具调用、审批请求原样转发 |
| 鉴权与栅栏 | `POST /pair`、`GET /config.json` | 启动 token → 客户端 token（持久化到 `clients.json`）；Host/Origin 栅栏；未鉴权不返回工作区路径 |
| 多后端 | `GET/POST /api/backends/*` | 后端注册表（`backends.json`）、选择/设为默认、发现向导、凭据只写不读（`backend-secrets.json`，Unix 0600） |
| 工作区 | `POST /api/workspace`、`/api/workspace/active` | 新建与切换工作区，限定在 `--workspaces-root` 内 |
| 文件树与读写 | `POST /api/files/*` | 列表、读取、搜索、图片预览、新建、写、重命名、删除；路径越界一律 400 |
| Git 面板 | `POST /api/git/*` | status / log / diff / branch / branches / checkout |
| 设置（25 个分区） | `/api/settings`、`/api/logs`、`/api/prompts`、`/api/agents`、`/api/engine`、`/api/redaction`、`/api/hooks` | 与桌面端共用同一套设置组件，服务器只读模式可一键锁定写操作 |

网页端设置分区以 `ui/src/components/SettingsDialog.tsx` 的 `SERVER_SETTINGS_SECTIONS` 为唯一真源（当前 25 个）；
仍需桌面宿主命令的 7 个分区（模型、工作区信任、定时计划、团队资产、文件快照、远程工作区、远程配对）在网页端隐藏。

### 7.2 当前限制

- **保护能力不对等（最重要）**：服务器跑的是上游未打补丁的 `goose-acp`，**不继承**内置 sidecar 的
  - 工作区信任门禁；
  - 命令策略（`forbidden` / `prompt` / `allow` 三态裁决）；
  - **工具输出脱敏**：桌面端在 `apps/desktop/src-tauri/src/acp_bridge/payload_policy.rs` 的
    `transform_server_payload` 里对后端回帧做 JSON 级脱敏；服务器 `apps/server/src/bridge.rs` 的
    `send_text` **原样转发**后端 stdout。因此网页端**实时看到的工具输出**可能包含未脱敏的令牌。
    （浏览器端只在部分面上兜底：审批参数、会话导出、转录归档经 `ui/src/redaction.ts` 脱敏；
    实时工具输出不在其中。）服务器侧只有**日志**脱敏（`LogSink::redact` + `redaction.yaml`
    自定义规则），作用域仅限日志文件。
  - 也**未接入** [ADR 0011](adr/0011-tool-invocation-governance-gateway.md) 的治理网关。
  - 结论：**不要把服务器模式当作与桌面端同等保护等级的部署形态**。请用最小权限用户运行，
    并按需在反代层限制访问来源。
- **功能尚未覆盖**：终端（Unix PTY）、文件快照回滚、符号索引 / LSP、事件推送（任务进度 / 审批 / 终端输出）
  仍只在桌面端提供；网页端相应入口隐藏。
- **单管理员 + token 模型**：没有多用户与权限分级。启动 token 每次进程启动重新生成；
  **客户端 token 持久化**在数据目录的 `clients.json`（Unix 权限 0600），服务重启后已配对的浏览器
  无需重新打开访问链接即可继续访问（上限 128 个，超出时淘汰最旧的）。
- **工作区范围受限于 `--workspaces-root`**：网页端不能像桌面端那样打开任意本机路径。
- **真实模型回复需要本机配置 provider/API Key**；CI 与自动化测试用假 ACP 后端覆盖协议链路。
- **Git 命令有超时与输出上限**（读 30 秒 / 写 120 秒），但 `checkout` **不做工作区信任复核**。
