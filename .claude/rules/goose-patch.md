---
paths:
  - "patches/goose/**"
  - "scripts/build-goose.ps1"
  - "scripts/check-patch-compat.ps1"
  - "scripts/test-goose-patches.ps1"
---

# goose 补丁规则

## 基线

- 补丁针对 goose tag `v1.64.0`（commit `360f14ee4502bc815f57a632632dd516c983e816`，`scripts/build-goose.ps1` 固定校验）；`.build/goose` 每次构建都会被重置到该 commit。
- 不要直接修改 `.build/goose` 里的文件，改动一定丢；所有定制写进 `patches/goose/*.patch`。
- 补丁按文件名顺序应用；新增补丁要保证顺序无关或显式命名排序。
- 构建启用的 features：`acp-http,rustls-tls,system-keyring,bundled-mcp,scheduler,tree-sitter,platform-apps,chat-recall,code-mode`。

## 改动后必须验证

```powershell
powershell -File scripts/build-goose.ps1
powershell -File scripts/test-goose-patches.ps1 -Full
powershell -File scripts/check-patch-compat.ps1 -Pinned
```

- `build-goose.ps1` 同一时间只允许一个实例；出现锁文件先确认没有残留构建进程。
- 补丁冲突时先看 `scripts/check-patch-compat.ps1` 的输出，不要手工强行贴代码。

## 边界

- 不要复制上游源码进本仓库；补丁只保留最小 diff。
- 改 ACP 行为时同步更新 `docs/compatibility/claude-code-compat.md`。
- 改脱敏规则时同步 `patches/goose/0048-secret-hygiene-bundle.patch` 中的内置 token 模式、`apps/desktop/src-tauri/src/redaction.rs` 与 `ui/src/redaction.ts`（`scripts/check-redaction-parity.ps1` 校验）。
