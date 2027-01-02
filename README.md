# 司舵（Siduo）

[English](README.en.md) | 中文

司舵是一个桌面编码智能体：Tauri 2 壳 + 自研 React 界面，通过 [ACP](https://agentclientprotocol.com/) 连接智能体后端。默认内置并托管打过补丁的 [goose](https://github.com/aaif-goose/goose) 后端，也可以接入外部 ACP 后端（本机进程、WebSocket 服务、SSH 远程工作区），在同一工作区并行使用多个后端。

- **Windows x64 桌面端**：密钥存 Windows 凭据管理器，单实例，文件监听，NSIS 安装包，支持自动更新。
- **Ubuntu 服务器模式**：同一个仓库里的独立无头服务 `apps/server`（`siduo-serve`），加载同一份前端，在浏览器里完成同一套操作。详见 [docs/server-mode.md](docs/server-mode.md)。

> 目前桌面端只有 Windows x64 一版；服务器模式在 Ubuntu x86_64 上构建。

## 核心特性

- 多轮流式聊天，工具调用卡片与权限审批（含工具参数），模式与模型切换。
- 同工作区并行多后端：每个线程绑定一个后端，各自独立运行时与用量，互不干扰。
- 后端发现向导自动探测本机已有的 Goose、Claude Code、Codex、Gemini CLI、Kimi Code CLI、Qwen Code、Qoder CLI、CodeBuddy，探测阶段不启动任何进程。
- 协作模板：「计划 → 执行 → 审查」三阶段多后端协作，逐阶段选择后端与模型，默认每阶段独立 git worktree。
- 工作区浏览器：项目树（遵循 `.gitignore`）、文件搜索、预览与编辑，Markdown 大纲、PDF、音视频、HTML 沙箱预览。
- 安全护栏：命令规则（`allow`/`prompt`/`forbidden`）、工作区信任、工具输出脱敏（`API_KEY`/`TOKEN`/`SECRET` 等替换为 `[redacted]`）、密钥只进 Windows 凭据管理器。
- 六家国产 provider 预置（DeepSeek / 通义 / GLM / Kimi / 豆包 / MiniMax 编程套餐）。
- 快捷键统一可重绑定、斜杠命令补全、配方与定时计划（CRON）、技能库投影、MCP 注册表逐后端授权。
- 局域网配对：手机浏览器打开链接即可使用同一 ACP 会话（可生成只读链接）。
- 界面中英双语（默认中文）；亮色 / 暗色 / 跟随系统主题。

完整功能清单与已知限制见 [docs/specs/README.md](docs/specs/README.md) 与各规格文档。

## 快速上手

依赖：Node.js ≥ 20.19、Rust stable、PowerShell。

```powershell
# 1. 构建内置 goose sidecar（需要 goose v1.64.0 源码，脚本自动拉取）
powershell -File scripts/build-goose.ps1

# 2. 启动前端
npm --prefix ui install
npm --prefix ui run dev

# 3. 另开终端启动桌面端
cargo run --manifest-path apps/desktop/src-tauri/Cargo.toml
```

首次启动可按引导选择供应商、填写密钥（写入 Windows 凭据管理器）、测试连接并选择默认模型。国产 provider 的环境变量见下文。

## 国产 provider 预置

| provider   | 环境变量               |
|------------|------------------------|
| DeepSeek   | `DEEPSEEK_API_KEY`     |
| 通义千问   | `DASHSCOPE_API_KEY`    |
| 智谱 GLM   | `ZHIPU_API_KEY`        |
| Kimi       | `MOONSHOT_API_KEY`     |
| 豆包（火山方舟） | `ARK_API_KEY`    |
| MiniMax（编程套餐） | `MINIMAX_API_KEY` |

豆包的模型名必须是方舟接入点 ID（`ep-...`）。MiniMax 使用编程套餐订阅 Key（`sk-cp-...`），走国内 OpenAI 兼容端点。

## 打包与发布

```powershell
# NSIS 安装包（需要先跑 build-goose.ps1）
powershell -File scripts/build-installer.ps1
```

签名凭据与 Tauri updater 配置见 [docs/signing.md](docs/signing.md) 与 [docs/runbook.md](docs/runbook.md)。

## 测试

```powershell
npm --prefix ui test -- --run
npm --prefix ui run test:e2e
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml
powershell -File scripts/presubmit.ps1
```

端到端测试使用 `ui/e2e/fake-agent.mjs`，不依赖真实 API Key。服务器模式的门禁在 CI 的 `server` job（ubuntu-latest）。

## 项目结构

```
apps/desktop/   Tauri 壳、sidecar 生命周期、密钥
apps/server/    服务器模式：无头 HTTP + WebSocket（siduo-serve）
ui/             React 界面、ACP 客户端、主题
patches/goose/  对 goose v1.64.0 的补丁
scripts/        构建、校验、评测脚本
docs/           规格、ADR、运行手册
```

## 文档索引

- 项目宪法与规格约定：[docs/specs/README.md](docs/specs/README.md)
- 架构决策：[docs/adr/README.md](docs/adr/README.md)
- 构建 / 补丁 / 发布手册：[docs/runbook.md](docs/runbook.md)
- 产品战略方向：[docs/product-strategy.md](docs/product-strategy.md)
- 服务器模式部署：[docs/server-mode.md](docs/server-mode.md)

## 许可证

MIT，见 [LICENSE](LICENSE)。内置 goose 引擎等第三方组件的许可见
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
