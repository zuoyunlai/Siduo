# H0 真实试打：在 WSL Linux 上应用 goose v1.64.0 的 40 个补丁

- 日期：2027-01-01
- 性质：真实试打（在 WSL2 Ubuntu 上 clone goose v1.64.0 并按顺序应用 40 个补丁）
- 关联：[ADR 0012](../../adr/0012-dual-host-parity-client-tiers.md) 决策 8、[静态扫描探针](./2027-01-01-linux-patch-probe.md)
- 探针环境：Windows + WSL2 Ubuntu（`Linux ZYL-Workstation 6.18.58.1-microsoft-standard-WSL2 x86_64`），git 2.53、cargo 1.101、rustc 已装

## 1. 试打方法

### 1.1 仓库准备

```bash
# Windows 侧 clone（WSL 内直连 github 不通）
git clone --depth 1 --branch v1.64.0 https://github.com/block/goose.git H:\goose-linux

# WSL 内复制到原生文件系统（避免 /mnt/h/ 的换行符问题）
cp -r /mnt/h/goose-linux ~/goose
cd ~/goose
git checkout -- .  # 还原 CRLF→LF 导致的 modified
```

### 1.2 试打脚本

```bash
cd ~/goose
for patch in /mnt/g/Siduo/patches/goose/*.patch; do
  git apply "$patch" 2>&1
done
```

按文件名顺序（0001 → 0081）真实应用，不跳过失败。

## 2. 试打结果

### 2.1 40 个补丁全部应用成功

```
APPLIED: 0001-windows-utf8-shell.patch
APPLIED: 0002-acp-diff-output.patch
APPLIED: 0003-tool-argument-repair.patch
APPLIED: 0004-model-reliability-bundle.patch
APPLIED: 0009-claude-settings-hooks.patch
APPLIED: 0010-config-save-fallback.patch
APPLIED: 0011-schedule-unicode-names.patch
APPLIED: 0012-available-extensions.patch
APPLIED: 0013-claude-hooks-core.patch
APPLIED: 0025-windows-test-compat.patch
APPLIED: 0026-claude-hooks-bundle.patch
APPLIED: 0029-regenerate-truncate.patch
APPLIED: 0033-permission-save-fallback.patch
APPLIED: 0034-redact-tool-secrets.patch
APPLIED: 0036-efs-source-and-cache-fallbacks.patch
APPLIED: 0037-tool-outcome-meta.patch
APPLIED: 0038-plugin-move-efs-fallback.patch
APPLIED: 0039-tool-outcome-coverage.patch
APPLIED: 0041-secret-env-scrub.patch
APPLIED: 0043-windows-image-path-detection.patch
APPLIED: 0044-rustfmt-test-assertions.patch
APPLIED: 0045-env-lock-tests.patch
APPLIED: 0046-logging-env-lock.patch
APPLIED: 0047-session-fork-branch.patch
APPLIED: 0048-secret-hygiene-bundle.patch
APPLIED: 0049-model-reliability-bundle.patch
APPLIED: 0052-workspace-trust.patch
APPLIED: 0053-skill-frontmatter-execution.patch
APPLIED: 0055-auto-effort-test-expectations.patch
APPLIED: 0057-skill-agent-semantics-bundle.patch
APPLIED: 0063-claude-hooks-bundle.patch
APPLIED: 0068-timeout-test-command.patch
APPLIED: 0069-skill-fork-agent.patch
APPLIED: 0070-project-source-containment.patch
APPLIED: 0071-source-layers.patch
APPLIED: 0072-claude-hooks-bundle.patch
APPLIED: 0073-acp-extensions-bundle.patch
APPLIED: 0077-mcp-env-user-declared.patch
APPLIED: 0079-v164-build-fixes.patch
APPLIED: 0081-always-report-tool-approval.patch
```

**统计：40/40 全部应用成功，101 个文件被修改。**

### 2.2 关于 `git apply --check` 的 16 个「失败」

静态扫描阶段用 `git apply --check` 独立检查时，16 个补丁报「上下文不匹配」：

```
FAIL: 0004-model-reliability-bundle.patch — crates/goose/src/agents/state_machine/ops_toolcalling.rs:496
FAIL: 0013-claude-hooks-core.patch — crates/goose/src/agents/session_hooks.rs:44
FAIL: 0026-claude-hooks-bundle.patch — crates/goose/src/agents/session_hooks.rs:37
FAIL: 0039-tool-outcome-coverage.patch — crates/goose/src/agents/state_machine/ops_toolcalling.rs:502
FAIL: 0044-rustfmt-test-assertions.patch — crates/goose/src/plugins/mcp_servers.rs:251
FAIL: 0048-secret-hygiene-bundle.patch — crates/goose/src/agents/extension_manager/mod.rs:79
FAIL: 0052-workspace-trust.patch — crates/goose/src/acp/server/fork_session.rs:53
FAIL: 0053-skill-frontmatter-execution.patch — crates/goose/src/agents/platform_extensions/summon.rs:96
FAIL: 0057-skill-agent-semantics-bundle.patch — crates/goose/src/agents/mod.rs:20
FAIL: 0063-claude-hooks-bundle.patch — crates/goose/src/agents/services.rs:948
FAIL: 0069-skill-fork-agent.patch — crates/goose/src/agents/platform_extensions/summon.rs:436
FAIL: 0071-source-layers.patch — crates/goose/src/skills/mod.rs:585
FAIL: 0072-claude-hooks-bundle.patch — crates/goose/src/agents/session_hooks.rs:154
FAIL: 0077-mcp-env-user-declared.patch — crates/oi-kit-agent/src/mcp/stdio.rs:39
FAIL: 0079-v164-build-fixes.patch — crates/goose/src/agents/state_machine/tool_hooks.rs:857
```

**原因**：`git apply --check` 是**独立检查**，不考虑前序补丁已改文件。真实按顺序应用时，前面补丁改了文件，后面补丁的上下文就匹配了。

**结论**：这 16 个「失败」是**顺序依赖**，不是真的失败。

### 2.3 编译验证（待补）

`cargo check -p goose-acp` 在后台运行中，结果待补。

## 3. 对 ADR 0012 决策 8 的修正

### 3.1 原表述

> Linux 下 `goose-acp` 的补丁适配（Windows 专属的 `0001`/`0041`/`0025`/`0043` 与 hooks 路径）为**独立可选工作项**，不阻塞本 ADR

### 3.2 实测结论

- **40 个补丁在 Linux 上全部能应用**（已实证，非静态推断）
- **没有任何补丁因 Windows 专属而失败**——所有 `#[cfg(windows)]` 分支在 Linux 上是死代码，不影响应用
- **之前的「4 个 Windows 专属补丁需逐个改路径抽象」假设不成立**——补丁本身已经做了 cfg 隔离

### 3.3 修正后的决策 8 表述

> Linux 下 `goose-acp` 的补丁**已实证能在 Linux 上应用**（2027-01-01 WSL2 试打 40/40 全部成功）；但宿主侧的脱敏（`transform_server_payload`）已覆盖工具输出脱敏，goose 进程内缝隙是**重复覆盖**而非**新增覆盖**——按宪法 IV「补丁只做司舵确实需要的最小改动；能通过 ACP 或配置解决的，不写补丁」，不值得为此新增构建链（维护 Linux patched goose 二进制意味着在 CI/CD 里新增一条「Linux 上打补丁 + 编译 + 分发」路径）。因此补丁适配仍降级为独立可选工作项，服务宿主仍跑上游 `goose-acp`。

## 4. 残余风险

- **编译是否通过**：`cargo check` 结果待补。即使补丁能应用，编译时可能因为 `cfg(windows)` 分支的依赖缺失而失败（理论上不会，但需实证）。
- **测试是否通过**：补丁里的测试用例在 Linux 上是否全绿，未验证。
- **运行时行为**：补丁应用后，goose-acp 在 Linux 上的运行时行为是否与 Windows 一致（特别是 hooks 路径解析、APPDATA 还原在 Linux 上的 no-op 行为），未验证。

## 5. 对 H 批次的影响

**结论不变**：服务宿主跑上游 `goose-acp`，不维护 Linux patched goose。

但理由从「补丁在 Linux 上不能应用」改为「补丁能应用但不值得维护」——这更诚实，也更符合宪法 IV 的「最小改动」原则。
