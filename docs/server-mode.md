# 服务器模式（`siduo-serve`）部署手册

> 状态：MVP（浏览器对话）。规格见 `docs/specs/server-web-mode/`。
> 首版只有对话能力：终端、文件树、Git、预览、设置等桌面功能在网页端保持禁用。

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

> **provider 名称注意**：`goose-acp 1.64.0` 不识别 `GOOSE_PROVIDER=deepseek`（`session/prompt` 会报 `Unknown provider: deepseek`）。
> DeepSeek 请走 OpenAI 兼容 provider：`GOOSE_PROVIDER=openai` + `OPENAI_BASE_URL=https://api.deepseek.com` + `GOOSE_MODEL=deepseek-flash`。
> 其他 OpenAI 兼容网关同理（`OPENAI_BASE_URL` 带 `/v1` 时 goose 使用 `v1/chat/completions`，不带时用 `chat/completions`）。
> 本地实测（2026-12-29）：该配置下 `session/prompt` 收到真实回复 `好的`，重启后 `session/list`/`session/load` 正常。

> 首版服务器**不使用**司舵桌面端密钥箱；`GOOSE_*` 与 API Key 由 goose 自己读取环境变量或它的配置文件。
> Linux keyring 的 kernel keyring 重启会清空，因此网页端不做 Key 管理。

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
- 启动 token 每次进程启动重新生成，只出现在 stdout 的 `open:` 链接里；客户端 token 由浏览器用启动 token 向 `POST /pair` 换取（内存，随重启失效）。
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

> 不要直接把 8790 端口暴露到公网；防火墙只放行 80/443（或你的反代端口）。

## 5. 验收自检

```bash
# 1) 静态页 200 且带安全头
curl -sI -H 'Host: siduo.example.com' https://127.0.0.1:8790/ || true
# 2) 未鉴权 /config.json 不得返回 workspace
curl -s https://siduo.example.com/config.json
# 3) 错误 token 的 /pair 必须 403；错误 token 的 /acp 必须 403
# 4) 浏览器打开 open 链接 → 标题显示司舵 → 侧栏出现工作区 → 新建会话并发送消息
```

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

## 7. 当前限制（MVP）

- 只有对话：终端、文件树、Git、预览、设置写操作、草稿等桌面命令不提供；网页端按浏览器能力矩阵禁用。
- 外部 `goose-acp` 不继承内置 sidecar 的工作区信任、命令策略、工具输出脱敏；执行权限等同运行用户，请用最小权限用户运行。
- 单管理员 + token 模型：没有多用户、权限分级；重启服务后旧的客户端 token 与启动 token 失效。
- 真实模型回复需要本机配置 provider/API Key；CI 与自动化测试用假 ACP 后端覆盖协议链路。
