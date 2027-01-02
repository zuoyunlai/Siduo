# Siduo

中文 | [English](README.en.md)

Siduo is a desktop coding agent: a Tauri 2 shell with a custom React UI that talks to agent backends over [ACP](https://agentclientprotocol.com/). It ships with a patched [goose](https://github.com/aaif-goose/goose) backend built in and managed by the app, and can also attach external ACP backends (local processes, WebSocket services, or SSH remote workspaces) — running several backends in parallel in the same workspace.

- **Windows x64 desktop app**: secrets in the Windows Credential Manager, single instance, file watching, NSIS installer, built-in auto-update.
- **Ubuntu server mode**: a separate headless crate in the same repo (`apps/server`, binary `siduo-serve`) that serves the exact same frontend over HTTP + WebSocket, so users get the same experience in a browser. See [docs/server-mode.md](docs/server-mode.md).

> The desktop build currently targets Windows x64 only; server mode is built on Ubuntu x86_64.

## Highlights

- Multi-turn streaming chat, tool-call cards and permission approval (with tool arguments), mode and model switching.
- Parallel multi-backend in one workspace: each thread binds to one backend, with its own runtime and usage accounting — backends never block each other.
- Backend discovery wizard auto-detects local Goose, Claude Code, Codex, Gemini CLI, Kimi Code CLI, Qwen Code, Qoder CLI and CodeBuddy — without launching any process during probing.
- Collaboration templates: a plan → execute → review three-stage multi-backend workflow, with per-stage backend/model choice and an isolated git worktree by default.
- Workspace browser: project tree (respecting `.gitignore`), file search, preview and editing, Markdown outline, PDF, audio/video, sandboxed HTML preview.
- Safety guardrails: command rules (`allow`/`prompt`/`forbidden`), workspace trust, tool-output redaction (`API_KEY`/`TOKEN`/`SECRET` → `[redacted]`), secrets only in the Windows Credential Manager.
- Six built-in Chinese LLM providers (DeepSeek / Qwen / GLM / Kimi / Doubao / MiniMax coding plan).
- Rebindable keyboard shortcuts, slash-command completion, recipes and CRON schedules, skill-library projection, host-level MCP registry with per-backend authorization.
- LAN pairing: open a link on a phone browser to share the same ACP session (read-only links supported).
- Bilingual UI (Chinese by default); light / dark / follow-system themes.

For the full feature list and known limitations, see [docs/specs/README.md](docs/specs/README.md).

## Quick start

Prerequisites: Node.js ≥ 20.19, Rust stable, PowerShell.

```powershell
# 1. Build the bundled goose sidecar (script clones goose v1.64.0 into .build/)
powershell -File scripts/build-goose.ps1

# 2. Start the frontend
npm --prefix ui install
npm --prefix ui run dev

# 3. In another terminal, start the desktop app
cargo run --manifest-path apps/desktop/src-tauri/Cargo.toml
```

On first launch, the onboarding wizard lets you pick a provider, store an API key (Windows Credential Manager), test the connection and choose a default model.

## Built-in provider keys

| Provider             | Env var             |
|----------------------|---------------------|
| DeepSeek             | `DEEPSEEK_API_KEY`  |
| Qwen (DashScope)     | `DASHSCOPE_API_KEY` |
| Zhipu GLM            | `ZHIPU_API_KEY`     |
| Kimi (Moonshot)      | `MOONSHOT_API_KEY`  |
| Doubao (Volcano ARK) | `ARK_API_KEY`       |
| MiniMax coding plan  | `MINIMAX_API_KEY`  |

Doubao model names must be ARK endpoint IDs (`ep-...`). MiniMax requires a coding-plan subscription key (`sk-cp-...`) against the domestic OpenAI-compatible endpoint.

## Packaging & release

```powershell
# NSIS installer (run build-goose.ps1 first)
powershell -File scripts/build-installer.ps1
```

Signing credentials and the Tauri updater setup are documented in [docs/signing.md](docs/signing.md) and [docs/runbook.md](docs/runbook.md).

## Testing

```powershell
npm --prefix ui test -- --run
npm --prefix ui run test:e2e
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml
powershell -File scripts/presubmit.ps1
```

E2E tests use `ui/e2e/fake-agent.mjs` and need no real API key. Server-mode gates run in CI's `server` job (ubuntu-latest).

## Repository layout

```
apps/desktop/   Tauri shell, sidecar lifecycle, keychain
apps/server/    Server mode: headless HTTP + WebSocket (siduo-serve)
ui/             React UI, ACP client, theming
patches/goose/   Patches against goose v1.64.0
scripts/        Build, validation and eval scripts
docs/           Specs, ADRs, runbook
```

## Documentation

- Project constitution & spec conventions: [docs/specs/README.md](docs/specs/README.md)
- Architecture decision records: [docs/adr/README.md](docs/adr/README.md)
- Build / patch / release runbook: [docs/runbook.md](docs/runbook.md)
- Product strategy: [docs/product-strategy.md](docs/product-strategy.md)
- Server-mode deployment: [docs/server-mode.md](docs/server-mode.md)

## License

MIT — see [LICENSE](LICENSE). Third-party components (including the bundled goose engine) are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
