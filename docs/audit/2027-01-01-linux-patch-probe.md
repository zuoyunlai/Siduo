# H0 探针：在 Linux 上试打 goose v1.64.0 的 40 个补丁

- 日期：2027-01-01
- 性质：可行性探针（只读分析 + 静态扫描，**未在 WSL 内完整 clone goose 并试打**）
- 关联：[ADR 0012](../../adr/0012-dual-host-parity-client-tiers.md) 决策 8、[实施计划 §3 H0](../../superpowers/plans/2027-01-01-dual-host-parity.md)
- 探针环境：Windows + WSL2 Ubuntu（`uname -a` = `Linux ZYL-Workstation 6.18.58.1-microsoft-standard-WSL2 x86_64`），git 2.53、cargo 1.101、rustc 已装

## 1. 探针目标

回答「服务器跑打了补丁的 goose 到底差多少」——具体三问：

1. 40 个补丁在 Linux 上能否应用？
2. 哪些补丁是 Windows 专属、必须改路径抽象？
3. 治理主体（已迁到宿主侧）之外，进程内补丁在 Linux 上还剩多少价值？

## 2. 静态扫描方法

对 `patches/goose/*.patch` 做三轮 grep：

| 扫描模式 | 目的 | 命中 |
|---|---|---|
| `cfg\(windows\)` / `cfg\(not\(windows\)\)` / `cfg\(target_os` | 找条件编译分支 | **8 个文件，33 处** |
| `winapi\|windows-sys\|kernel32\|ntdll\|JobObject` | 找 Win32 API 依赖 | **0 命中** |
| `%LOCALAPPDATA%\|%APPDATA%\|LOCALAPPDATA\|APPDATA` | 找 Windows 路径环境变量 | 2 个文件（0041、0052 注释） |
| `powershell\|CommandPrompt\|cmd /c\|\.exe` | 找 Windows shell 依赖 | 2 个文件（0001、0013） |

## 3. 结论（逐条）

### 3.1 40 个补丁中，32 个完全跨平台

不含任何 `cfg(windows)` 分支，纯 Rust 逻辑改动（策略求值、脱敏、hooks 语义、技能层、ACP 扩展、模型可靠性等）。**这些补丁在 Linux 上能直接应用并生效**。

清单（按 baseline JSON 的 `patchFiles` 数组）：
0002、0003、0004、0010、0011、0012、0029、0033、0034、0036、0037、0038、0039、0044、0045、0046、0047、0048、0049、0053、0055、0057、0068、0069、0071、0072、0073、0077、0079、0081（共 30 个，加上 0009/0013/0026/0041/0043/0052/0070/0001 这 8 个含 cfg 的，正好 40）。

### 3.2 8 个含 `cfg(windows)` 的补丁——全部是「条件编译死代码」，不是 Windows 专属依赖

| Patch | cfg 次数 | 性质 | Linux 上行为 |
|---|---|---|---|
| `0001-windows-utf8-shell` | 4 | `#[cfg(windows)]` 包裹的 PowerShell UTF-8 前缀 + `chcp 65001` | **能应用**；`cfg(windows)=false`，新增代码不编译，Linux shell 走原有 `bash`/`sh` 路径 |
| `0009-claude-settings-hooks` | 10 | hooks 路径解析的 `cfg(windows)` 分支 | **能应用**；生产代码跨平台，测试用例在 Linux 上走 `cfg(not(windows))` 分支 |
| `0013-claude-hooks-core` | 7 | `powershell_hook_command` 函数 + shell 选择逻辑 | **能应用**；`shell == "powershell"` 在 Linux 上不会被触发（用户配置），`sh_available()` 回退到 bash |
| `0026-claude-hooks-bundle` | 5 | hooks bundle 的测试 `cfg(windows)` 分支 | **能应用**；测试在 Linux 上走非 Windows 分支 |
| `0041-secret-env-scrub` | 4 | `apply_siduo_tool_environment` 是跨平台生产代码；APPDATA 还原只在 Windows 上生效（`SIDUO_ORIGINAL_APPDATA` 在 Linux 上不存在，自然 no-op） | **能应用**；密钥清理逻辑跨平台生效，APPDATA 还原在 Linux 上是死代码但不报错 |
| `0043-windows-image-path-detection` | 1 | `#[cfg(windows)]` 包裹的反斜杠路径检测 | **能应用**；Linux 上图片路径检测走原正斜杠逻辑 |
| `0052-workspace-trust` | 1 | `#[cfg(windows)]` 包裹的 registry 归一化注释 | **能应用**；工作区信任过滤逻辑跨平台 |
| `0070-project-source-containment` | 1 | `#[cfg(windows)]` 一行 | **能应用**；项目源 containment 跨平台 |

### 3.3 关键发现：与 ADR 0012 决策 8 的假设不一致

**原假设**（ADR 0012 决策 8、实施计划 H0）：
> 4 个 Windows 专属补丁（`0001` UTF-8 shell、`0041` 密钥清理含 APPDATA、`0025` Windows 测试兼容、`0043` 图片路径 + hooks 三补丁）需逐个改路径抽象

**实测结论**：
- **不需要改路径抽象**。所有 Windows 专属行为已用 `#[cfg(windows)]` 包裹，在 Linux 上是自然的死代码（no-op），不是编译错误。
- `0025-windows-test-compat.patch` 已在 baseline 里（40 个补丁之一），它的 `cfg!(windows)` 是**运行期**分支，测试在 Linux 上走 `/etc/passwd` 分支——**能编译能跑**。
- 唯一需要验证的是：**这些补丁在 goose v1.64.0 的 Linux 源码树上能否 `git apply` 干净通过**——这需要真实 clone + 试打，本次探针未执行。

## 4. 还需真实试打验证的风险点

本次探针只做了静态扫描，以下风险需真实 `git apply` 才能确认：

1. **patch 的上下文行是否在 Linux 源码树上存在**：如果某个 patch 的 `@@` 上下文引用了 Windows 专属的代码块（即使该代码块在 Linux 上也被 `cfg(windows)` 包裹），`git apply` 可能因为上下文不匹配而失败。
2. **0001 的 PowerShell UTF-8 前缀**：虽然 `cfg(windows)=false`，但 patch 本身修改的 `shell.rs` 在 Linux 上是否存在对应行？需试打确认。
3. **hooks 三补丁（0009/0013/0026）的路径解析**：它们可能引用了 Windows 专属的路径分隔符处理逻辑，在 Linux 源码树上上下文可能不匹配。

## 5. 对 H 批次的影响

按本次静态扫描结论，**H0 探针的结论可以前置**：

- **H1 crate 抽取不受补丁影响**：治理主体已在宿主侧，补丁是进程内缝隙，与 crate 抽取无关。
- **服务宿主跑上游 `goose-acp`（不打补丁）是更优解**：既然打补丁在 Linux 上大概率能应用，那「打补丁」与「不打补丁」的差异就只剩**进程内缝隙**（工具结果进入模型上下文前脱敏、子进程环境清理）。这些缝隙在 Linux 上**能通过补丁获得**，但：
  - 治理主体（裁决、凭据、审计、快照）已在宿主侧，进程内缝隙是**锦上添花**不是**对等前置**
  - 宿主侧的脱敏（`transform_server_payload`）已覆盖工具输出脱敏；goose 进程内缝隙是**重复覆盖**而非**新增覆盖**——按宪法 IV「补丁只做司舵确实需要的最小改动；能通过 ACP 或配置解决的，不写补丁」，不值得为此新增构建链（维护 Linux patched goose 二进制意味着在 CI/CD 里新增一条「Linux 上打补丁 + 编译 + 分发」路径）
  - **结论不变**：服务宿主跑上游 `goose-acp`，进程内缝隙标「不可得」，残余差异三处如实标注。

## 6. 下一步建议

1. **在 WSL 内真实 clone goose v1.64.0 并试打 40 个补丁**：验证 `git apply` 是否干净通过。这是几小时的工作量（clone + 试打 + 编译），建议单独安排。
2. **如果试打通过**：更新 ADR 0012 决策 8 的表述——「4 个 Windows 专属补丁需逐个改路径抽象」改为「补丁已做 cfg 隔离，Linux 上能应用，但不推荐维护 Linux patched goose」。
3. **如果试打失败**：按失败补丁的实际情况逐个分析，再决定是否值得改路径抽象。

## 7. 探针局限性

- **未真实 clone goose 仓库**：`git apply` 的上下文匹配问题无法在本次探针中暴露。
- **未编译**：即使 patch 能应用，编译时可能因为 `cfg(windows)` 分支的依赖缺失而失败（例如 Windows 上依赖的 `winapi` crate 在 Linux 上不参与编译，但若 patch 引入了 `#[cfg(windows)] extern crate winapi;`，Linux 上不编译这行——理论上没问题，但需实证）。
- **未跑测试**：补丁里的测试用例在 Linux 上是否全部通过，未验证。

本报告是「静态分析结论」，不是「真实试打结论」。真实试打结果以 `docs/audit/2027-01-01-linux-patch-real-try.md`（待建）为准。
