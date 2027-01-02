---
name: release
description: Use when preparing a Siduo release — version bump, notices, sidecar build, installer, updater manifest, and tag checks.
allowed-tools: Read, Edit, Grep, Glob, Bash(git:*), Bash(powershell:*), Bash(npm:*), Bash(python:*)
argument-hint: "[版本号，如 0.1.2]"
---

# Release

## 步骤

1. 确认工作区干净：`git status`；未提交的改动先处理，不要在脏树上发版。
2. 对齐版本号（根 `package.json`、`ui/package.json`、`apps/desktop/src-tauri/tauri.conf.json`、`Cargo.toml`）：
   `powershell -File scripts/check-versions.ps1`。
3. 关闭司舵，跑完整预提交：`scripts/presubmit.ps1`。
4. 重建 sidecar：`powershell -File scripts/build-goose.ps1`。
5. 刷新第三方声明：`python -I scripts/generate-notices.py`。
6. 构建安装包（默认要求 Authenticode 签名，无证书直接失败）：`powershell -File scripts/build-installer.ps1`。本地只要未签名包时显式加 `-Unsigned`，且不得发布。
7. 生成并校验 updater manifest：`powershell -File scripts/build-updater-manifest.ps1 -Tag <tag>`，再 `node scripts/check-updater-manifest.mjs`；缺 `TAURI_SIGNING_PRIVATE_KEY` 时清单签名为空，校验必失败。
8. 按 `.github/workflows/release.yml` 发布；无签名凭据时该工作流默认失败，只有 `allow_unsigned=true`（非 stable）才允许未签名构建。

## Gotchas

- 版本检查覆盖多处文件，漏一处会在 CI 的第一步失败。
- sidecar 构建有单实例锁；残留锁先确认没有构建进程，不要直接删。
- 发布版必须启用 CSP；签名与更新通道见 `docs/signing.md`。
- 真实签名、`signtool verify` 与 SmartScreen 表现需要 Authenticode 证书，没有证书时不得声称已验证。
- 研究/借鉴报告和 `eval/` 不进入发布提交。
