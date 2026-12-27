# Zoder 修复计划（2026-12-27）

配套《审计报告》：`docs/audit/2026-12-27-code-audit-report.md`。原则：不动源码（本任务只出计划）；按优先级分层，每项给出改动点、验证命令与需补的测试/文档。当前基线全绿（vitest 2146、cargo test 955、fmt/clippy/build/门禁×4 均 exit 0），每项修复后跑对应验证矩阵（见 CLAUDE.md）。

## P1 — 立即修（i18n 漏译，用户可见缺陷）

### 1. update.ts 4 处硬编码中文错误文案
- 改动：`ui/src/update.ts:60,87,92,116` 的 4 条文案移入 `ui/src/i18n.ts`（中英成对）；`ui/src/errors.ts` 的 `errorText()` 或 `SettingsDialog.tsx:596/609` 展示处改走 `translate()`。
- 验证：`npm --prefix ui test -- --run`（`i18n.test.ts` 会扫漏译）+ `npm --prefix ui run build`。
- 补测试：为 update.ts 错误路径加一条断言翻译键存在的用例。

### 2. App.tsx 附件截断标记
- 改动：`ui/src/App.tsx:880` 改 `t("内容已截断")`，i18n.ts 补双语键。
- 验证：同上。

## P2 — 短期修（按风险排序）

### 3. Rust 本地命令活动工作区校验口径收齐（3 项一次做完）
- `workspace_watch.rs:40-52` `watch_workspace` 补 `require_active_workspace`（与 S11 同口径）。
- `hooks_info.rs:367-376` `list_hooks`、`claude_agents.rs:211-221` `list_claude_agents` 同样补齐。
- `workspace.rs:2616-2677`：`open_path` 要求目标路径落在活动工作区根内；`reveal_path` **保持只挡 UNC**（设置页用它定位工作区外的诊断目录 / 后端目录 / 日志，加约束会打断这三个按钮），只把 `/select,{}` 的拼参改成 explorer 要求的带引号形式。
- 验证：`cargo fmt --check` + `cargo clippy -D warnings` + `cargo test`。
- 补测试：每条命令加「非活动工作区路径被拒」的单测（参照 S11 已有同类测试）。

### 4. theme_fetch SSRF/降级（重定向校验）
- 改动：`theme_fetch.rs:29-33` 改 `Policy::custom`，逐跳复用 `skill_collection.rs` 的 `redirect_target` 校验模式，拒绝 https→http 降级与内网/loopback 目标。
- 验证：`cargo test`。
- 补测试：302→http、302→127.0.0.1 两个负向用例。

### 5. sidecar 监控线程锁中毒即永久退出
- 改动：`main.rs:415-418` 由 `return` 改 `continue`（或 log_error 后 continue），与 `:313-339/:346-399` 一致。
- 验证：`cargo test`；补测试：构造 poisoned lock 场景断言监控循环存活（若难以构造，至少注释说明）。

### 6. Markdown 图片 src scheme 白名单
- 改动：`ui/src/components/MarkdownMessage.tsx:143-152` 对 `img.src` 复用 `safeHref` 同级白名单（仅 `https?:` 与本地资源），与 `exportHtml.tsx:36-45` 对齐。
- 验证：`npm --prefix ui test -- --run`。
- 补测试：`data:text/html`、`file:`、`javascript:` src 被拒的渲染用例。

### 7. highlight 失败 promise 永久缓存
- 改动：`ui/src/highlight.ts:133-168` 在 `.catch` 中 `highlighters.delete(language)` 后 rethrow。
- 验证：vitest；补一条「首次失败后重试成功」用例。

### 8. update.ts 超时悬挂 invoke 与定时器
- 改动：`ui/src/update.ts:53-62,107-109` 成功路径 `clearTimeout`；超时侧加忽略标记丢弃迟到结果。
- 验证：vitest（可与第 1 条一起改）。

### 9. promptWithWatchdog 的 closedSignal 时序脆弱点
- 改动：`ui/src/state/store.ts:747-751` 把 `closedSignal` 显式传参或入口断言非空。
- 验证：vitest；补「未连接时调用即报错」用例。

### 10. build-goose.ps1 行尾归一化
- 改动：`scripts/build-goose.ps1:91-93` 应用前复用 `check-patch-compat.ps1:162-167` 的 CRLF→LF 归一化；`.gitattributes` 增加 `*.patch text eol=lf`（顺带评估 `* text=auto`）。
- 验证：`powershell -File scripts/check-patch-compat.ps1 -Pinned` + `scripts/test-goose-patches.ps1 -Full`（改 patches 相关必须跑）。

### 11. 评测转录日志出库
- 改动：`scripts/run-provider-matrix.ps1:3` 默认 `$OutDir` 改到被忽略目录（如 `eval/` 或 `logs/`）；`.gitignore` 加 `docs/evaluation/**/m2-runs/`；`git rm --cached` 已入库的 `docs/evaluation/m2-runs/*.log`（先抽查内容确认无敏感信息后再决定是否历史清理）。
- 验证：`git status` 干净 + `git ls-files docs/evaluation/m2-runs` 为空。

### 12. dependabot 补 npm 与 cargo 生态
- 改动：`.github/dependabot.yml` 增加 `package-ecosystem: npm, directory: ui` 与 `package-ecosystem: cargo, directory: apps/desktop/src-tauri` 两节；或同时在 `ci.yml` 加 `npm audit --omit=dev --registry=https://registry.npmjs.org` 步骤。
- 验证：CI 干跑一次 workflow（`workflow_dispatch` 或 PR 触发）。

### 13. test-goose-patches.ps1 校验过期树
- 改动：`scripts/test-goose-patches.ps1:21-23` 开头加 HEAD==pinned commit（360f14ee）的 rev-parse 校验，不匹配即提示先跑 `build-goose.ps1 -SkipBuild -SkipCopy`。
- 验证：人为切到旧 tag 干跑一次确认 loud fail（负向验证）。

## P3 / INFO — 择机清理

14. `main.rs:115-120`：`unwrap_or_default` 改 match/`?`，消除 exit 陷阱。
15. `goose.rs:371-377`：`generate_token` 的 `expect` 改返回 Result 与启动错误同路。
16. `ui/src/state/store.ts` error/notice 字面量抽共享常量（参照 `REMOTE_UNAVAILABLE_TEXT` + `i18n.test.ts:102-125` 守卫）。
17. CLAUDE.md 注明命令面板语言切换条目等 i18n 豁免，避免误判漏译。
18. `secrets.rs:220/242/247/257` 死代码函数按 P2 计划处置（已收口则删）；`platform.rs:145` 去掉无效 `#[allow(dead_code)]`。
19. runbook 标注 fork 信任模型（`build-goose.ps1:56`）。
20. `release.yml` 的 `contents:write` 下沉 job 级。
21. `check-redaction-parity.ps1:30-31` 补丁侧校验改为逐模式提取比对，消除子串假绿。
22. vitest 换 `pool: 'vmThreads'` 提速（当前 jsdom 环境开销 838s）。

## 补测试 / 补文档清单

- i18n：update.ts 错误键守卫用例（第 1 条）。
- Rust：3 条命令的工作区拒绝单测（第 3 条）、theme_fetch 重定向负向用例（第 4 条）。
- 前端：Markdown 图片 scheme 拒绝用例（第 6 条）、highlight 重试用例（第 7 条）。
- 文档：`docs/runbook.md` 补 fork 信任模型（第 19 条）；CLAUDE.md 补 i18n 豁免说明（第 17 条）。

## 建议执行的完整回归（修复收口后）

```powershell
node scripts/check-specs.mjs
node scripts/check-engine-settings.mjs
node scripts/check-backend-contract.mjs
node scripts/check-model-surface.mjs
npm --prefix ui test -- --run
npm --prefix ui run build
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml
npm audit --prefix ui --registry=https://registry.npmjs.org
# 若改了 patches/ 或构建脚本：
powershell -File scripts/check-patch-compat.ps1 -Pinned
powershell -File scripts/test-goose-patches.ps1 -Full
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat
```

## 环境限制与说明

- 本机未安装 cargo-deny（CI 有执行）；本地如需跑：`cargo install cargo-deny` 后 `cargo deny check`。
- 本地 npm registry 为 npmmirror，`npm audit` 需显式 `--registry=https://registry.npmjs.org`。
- patch 与上游 v1.64.0 的可应用性属第 10 条修复的一部分，需跑 `build-goose.ps1` 完整构建验证。
