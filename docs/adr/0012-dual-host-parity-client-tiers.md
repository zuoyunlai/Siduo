# ADR 0012：桌面与自托管服务双宿主对等，治理网关跨宿主复用，端按能力分层

- 状态：已采纳
- 日期：2027-01-01
- 相关 ADR：[0003](0003-local-control-boundary.md)、[0008](0008-acp-bridge-security-baseline.md)（已被 0011 取代）、[0009](0009-backend-contract-layers.md)（已被 0011 取代）、[0011](0011-tool-invocation-governance-gateway.md)（已采纳；本 ADR 的宿主复用前提已成立，仍待实现）
- 相关规格：新增 `docs/specs/host-parity/`、`docs/specs/client-tiers/`；修订 [`server-web-mode`](../specs/server-web-mode/PRODUCT.md)、[`multi-backend`](../specs/multi-backend/PRODUCT.md)、[`backend-contract`](../specs/backend-contract/PRODUCT.md)、[`workspace-trust`](../specs/workspace-trust/PRODUCT.md)、[`command-policy`](../specs/command-policy/PRODUCT.md)、[`differentiation-visibility`](../specs/differentiation-visibility/PRODUCT.md)、[`read-only-pairing`](../specs/read-only-pairing/PRODUCT.md)、[`docs/product-strategy.md`](../product-strategy.md)
- 相关代码：`apps/server/src/main.rs:82`（启动令牌）、`apps/server/src/http.rs:300`（配对换取客户端令牌）、`apps/server/src/runtime_config.rs:198`（`capabilities()`，`notifications: false`、`pairing: false`、`localControl: false`、`desktop: false`）、`apps/server/src/bridge.rs:112`（后端 stdout 原样 `send_text` 转发，未脱敏）、`apps/server/src/redaction.rs:4`（仅用于自身日志，注释自述工具输出脱敏待另案跟踪）、`apps/server/src/backends.rs:139`（`BackendLaunch` 与 9 个后端预设）、`apps/server/src/config.rs:188`（`read_only` 为配置级全局开关）、`apps/desktop/src-tauri/src/governance/bridge.rs:43`（`Transport` 三种传输）、`apps/desktop/src-tauri/src/acp_bridge/payload_policy.rs:204`（`transform_server_payload`）、`apps/desktop/src-tauri/src/acp_bridge/ws_protocol.rs:192`（服务端帧脱敏入口）、`apps/desktop/src-tauri/src/platform.rs:207`（`git_command`，已关 `core.fsmonitor` 与 `log.showSignature`）、`apps/desktop/src-tauri/src/platform.rs:1011`（Job Object）、`apps/desktop/src-tauri/src/snapshots.rs:17`（快照 100 上限）、`ui/src/platform/policy.ts`（浏览器模式能力降级）、`ui/src/components/settings/PairingSettings.tsx:198`（局域网配对入口）

## 背景

要解决什么问题：司舵目前有三种接入方式，但只有一种达到完整保护等级。是否存在一条路线能让「多端」不稀释司舵唯一的差异化？

现有约束与事实：

1. **前端已经是一份**。桌面端与服务器端共用同一份 `ui/dist`；桌面端另有局域网配对让手机浏览器复用当前会话（`ui/src/components/settings/PairingSettings.tsx:198`）。今天实际是「一个前端 + 三个接入方式」。
2. **服务器端的护栏是空的**。`apps/server` 跑上游未打补丁的 `goose-acp`（`docs/server-mode.md:7`），不继承工作区信任、命令策略与工具输出脱敏，未接入治理网关。工具输出实时转发**不经脱敏**：`apps/server/src/bridge.rs:112` 把 stdout 行原样 `send_text` 给浏览器，而桌面端在 `payload_policy.rs:204` 走 `transform_server_payload` 做 JSON 级脱敏。`apps/server/src/redaction.rs:4` 自述「tool output redaction parity for the external ACP backend is tracked separately」。文档结论是「不要把服务器模式当作与桌面端同等保护等级的部署形态」（`docs/server-mode.md:223`）。
3. **服务器端的能力面有显式声明**。`runtime_config.rs:198` 的 `capabilities()` 里 `notifications`、`pairing`、`localControl`、`openPath`、`preview`、`desktop` 均为 `false`，即事件推送（任务进度/审批/终端输出）、配对、本地控制、预览代理都只在桌面端（`docs/server-mode.md:235`）。服务器端**没有任何推送通道**，手机端因此只能观察、不能审批。
4. **身份模型是单管理员 + 客户端令牌**。`read_only` 是**配置级全局开关**（`apps/server/src/config.rs:188`），不是 per-client；客户端令牌持久化在 `clients.json`（上限 128，`docs/server-mode.md:237`）。桌面端已有 per-link 只读配对（`docs/specs/read-only-pairing/PRODUCT.md`），服务器端没有对应物。
5. **进程层护栏是 Win32 专属**。Job Object 限额与句柄约束在 `apps/desktop/src-tauri/src/platform.rs:1011`，受限令牌与目录 ACL 同属 Windows 概念；`core.hooksPath` 用 `%LOCALAPPDATA%\Siduo\git-empty-hooks`。这些在 Linux 上**没有等价实现**。
6. **护栏主体已在宿主进程内**。按 ADR 0011，命令策略求值、凭据取用与审计已迁到 `apps/desktop/src-tauri/src/governance/`（4721 行 / 10 文件），补丁侧只剩「上报缝隙」。因此「服务器补齐护栏」的主战场是**复用宿主模块**，不是打补丁。**但该模块完全位于桌面 crate 内**，其中 4 个文件依赖 tauri（`hooks.rs:29`、`proc.rs:400,410`、`report.rs:334`、`selfcheck.rs:218`），服务宿主无法引用——「复用」必须先解决 crate 归属与依赖剥离。
7. **现有战略把桌面写进了定位**。`docs/product-strategy.md` 的定位句是「桌面总控台」，支柱含「Windows 优先」，阶段 2 写「12 个月内保持 Windows 优先，只做 macOS 前置盘点，不做承诺」。任何以服务器为主线的方案都与这三处直接冲突。
8. **`server-web-mode` 规格有 12 条验收标准全部未勾选**，是全仓最多的未收敛规格。

约束（本 ADR 不改变）：宪法 III「安全边界只能收紧不能放宽」；宪法 IV/VII「不新增后台服务与投机抽象」；「不承诺完整沙箱」；「模型上下文脱敏只承诺在网关可中介的位置执行」；Windows x64 单平台（桌面宿主）；零账号、代码不出本机（桌面宿主默认路径）。

## 决策

1. **采用双宿主对等模型，桌面端仍是默认宿主**。司舵有且仅有两个**宿主**（持有进程、凭据与治理的进程）：桌面宿主（Tauri 2，Windows x64）与服务宿主（`siduo-serve`，无头 Linux）。两者地位对等，用户按部署场景自选；「桌面总控台」改为「双宿主总控台」，Windows 仍是**唯一默认安装形态**。
2. **治理网关抽为独立 crate，跨宿主复用同一实现**。`apps/desktop/src-tauri/src/governance/` 提升为 `apps/governance/`，桌面与服务宿主引用同一份代码。**一次实现、两处消费**，不新增常驻服务、不新增监听端点、不新增依赖（宪法 IV/VII）。复用范围：策略求值与三态裁决、凭据代理、治理审计、快照与回滚、工具输出脱敏、命令策略规则集。
3. **三层拦截按宿主如实分档，不做虚假等价**：
   - 语义层（`session/request_permission` 裁决、hooks、宿主代理的 MCP 与工具调用）：**两端等价**，共用同一裁决代码。
   - 进程层（Job 限额、受限令牌、目录 ACL、git hooks 隔离）：**仅桌面宿主**。服务宿主在 Linux 上无等价实现，**本版本不实现**（不引入 cgroup/seccomp 等新机制，宪法 VII），保护矩阵该格标「不可用」。
   - 事后层（快照、diff、回滚、审计）：**两端等价**；快照在服务宿主用独立 `--git-dir` 方案（与桌面 `snapshots.rs:17` 同构），依赖 git 而非 Windows API。
   - `allow` 自动放行**仍只给内置 goose**（沿用 ADR 0011 决策 3），不因宿主变化而放宽。
4. **服务宿主必须继承工具输出脱敏，这是「对等」的前置条件**。`apps/server/src/bridge.rs` 的 stdout/stderr 转发路径改为与桌面端同源的 `transform_server_payload` 等价处理；未脱敏的实时输出**视为未达对等**，不满足本 ADR。
5. **能力面按「端分层」而非按「宿主分层」声明**。现有 `capabilities()` 语义（宿主能做什么）保留，另增**端能力声明**：客户端声明自身形态（桌面 / Web / 手机）与所需能力，宿主按能力集授予。三档：
   - **完整宿主端**：桌面应用、Web 端（桌面布局）。可用全部能力。
   - **观察端**：只读浏览、跟随会话、查看 diff 与快照。
   - **遥控端**：手机形态。**只做三件事**——事件推送与通知、审批动作、进度观察。不做完整文件树、终端、设置。
   遥控端的设计边界写入 `docs/specs/client-tiers/`；手机端**不追求 IDE 完整度**。
6. **遥控端依赖事件推送，宿主必须提供推送通道**。服务宿主的 `capabilities()` 中 `notifications` 从 `false` 翻为 `true`，新增服务端推送（审批请求、任务进度、回合完成）到 Web 客户端的通道。**首个实现走 Web Push**（无需账号、无需应用商店、不引入第三方推送服务），以 PWA 形态交付；原生 App 不在本 ADR 范围，待需求验证后另议。
7. **身份模型从全局只读改为 per-client 只读**。服务宿主把 `read_only` 从配置级全局开关下沉为**每客户端令牌**的属性，与桌面端局域网配对的只读链接语义对齐（`docs/specs/read-only-pairing/PRODUCT.md`）；写权限的授予由宿主管理员决定并在 UI 与审计中可见。**多用户与工作区授权不在本 ADR 范围**（个人与小团队自托管够用；企业多租户另行决策）。
8. **补丁路线：服务器护栏优先于 Linux 补丁**。服务宿主**不要求**运行打过补丁的 goose 作为「对等」的前置条件——护栏主体已在宿主侧（决策 2）。Linux 下 `goose-acp` 的补丁**已实证能在 Linux 上应用**（2027-01-01 WSL2 试打 40/40 全部成功，详见 `docs/audit/2027-01-01-linux-patch-real-try.md`）；但宿主侧的脱敏（`transform_server_payload`）已覆盖工具输出脱敏，goose 进程内缝隙是**重复覆盖**而非**新增覆盖**——按宪法 IV「补丁只做司舵确实需要的最小改动；能通过 ACP 或配置解决的，不写补丁」，不值得为此新增构建链（维护 Linux patched goose 二进制意味着在 CI/CD 里新增一条「Linux 上打补丁 + 编译 + 分发」路径）。因此补丁适配仍降级为独立可选工作项，不阻塞本 ADR；对等由宿主侧护栏达成。服务宿主跑上游 `goose-acp` 的事实**保留并在文档中如实标注为残余差异**。
9. **桌面端保留不可替代的最高安全档**。Windows 凭据管理器、Job Object、受限令牌、单实例、文件监听**不迁移到服务宿主**，也不因双宿主而弱化；桌面端不是 Web 端的降级版，而是**保护等级最高的一档**。
10. **定位与路线同步修订**。`docs/product-strategy.md`：定位句的「桌面总控台」改为「双宿主总控台」；支柱「Windows 优先」改为「Windows 优先，自托管 Linux 为可选第二宿主」；阶段 2 的跨平台取舍改写为「双宿主能力对齐优先于桌面端跨平台移植」；新增路线节点「宿主护栏对齐 → 端分层与推送 → 遥控端」。战略文档的修订按其自身「修订规则」留痕。
11. **文档必须如实标注残余差异，不得宣称等价**。服务宿主的进程层不可用、上游 `goose-acp` 无进程内缝隙、远程/SSH 工作区的进程层与事后层不可达——三处必须同时出现在保护矩阵、`README.md` 已知限制与 `docs/server-mode.md`。**「双宿主对等」指语义层与事后层对等，不指全栈等价。**
12. **本 ADR 不取代 ADR 0011**，只在其之上约束宿主复用形态。ADR 0011 已采纳，其「网关位于宿主进程内」表述扩展为「网关实现位于跨宿主复用的独立 crate」，决策 9 的 fail-closed 语义与 50 ms 裁决预算**不变**。

## 备选方案

- **纯服务器为主（废掉桌面端，全 Web + 手机）**：违背「零账号、代码不出本机」，且丢掉 Windows 凭据管理器、Job Object、单实例、文件监听——这些是司舵的**安全前提**而非偏好。桌面端被降级后，服务宿主只能在 Linux 上做语义层与事后层，进程层全空，整体保护等级**低于**现状桌面端。否决。
- **桌面为主 + 服务器仅作次要形态（不追求护栏对等）**：安全，但放弃了「多端」的最大想象空间，且现状服务器端的未脱敏实时输出会长期存在——一个文档承认「不等同于桌面保护等级」的形态仍会被团队用于真实项目，风险不可接受。否决。
- **让服务宿主跑打过补丁的 goose，作为对等的前置条件**：技术上可行（2027-01-01 WSL2 试打 40/40 全部应用成功，Windows 专属行为均已 `#[cfg(windows)]` 隔离），但治理主体已不在补丁里，做完仍得不到进程层；且宿主侧脱敏已覆盖工具输出脱敏，进程内缝隙是**重复覆盖**——按宪法 IV「能通过 ACP 或配置解决的，不写补丁」，不值得为此新增 Linux 构建链。**收益与决策 2 重复**。降级为独立可选工作项（决策 8）。否决作为前置条件。
- **服务宿主做 Linux 进程层（cgroup / seccomp / 独立低权账户）**：能真正围住文件系统，但引入新机制与新依赖，违反宪法 VII「不新增后台服务与投机抽象」，且与「不承诺完整沙箱」的既有立场冲突。否决；本版本进程层只标「不可用」。
- **手机端做原生 App**：需要应用商店账号、签名证书与推送服务账号，与零账号定位冲突，且在需求未被验证前投入不可回收。否决；先做 PWA（决策 6）。
- **把治理网关做成独立常驻守护进程**：与宪法 IV/VII 冲突，多一套生命周期与升级路径；且 ADR 0011 已明确默认不做。否决；网关仍随宿主启停。
- **多用户与工作区授权一并做**：范围与成本远超本 ADR，且不是双宿主对等的前置条件。否决；留作后续决策（决策 7 已限定）。

## 影响

- **正面**：司舵从「一个 Windows 桌面应用」变成「一个双宿主产品」，多端不再稀释护栏——因为护栏实现只有一份。桌面与服务宿主共享策略、凭据代理、审计、快照与脱敏（决策 2），使「服务器为主」在不牺牲安全等级的前提下成为可能。端分层（决策 5）让手机端以遥控器形态进入，成本远低于完整 IDE 客户端，且不需要账号与应用商店。补丁路线因此得以简化：Linux 补丁适配从阻塞项降为可选项（决策 8）。
- **负面**：`governance/` 抽取为跨 crate 的重构，牵动桌面端全部治理调用点与 30 余处测试的 crate 归属；这是本 ADR 最大的单项成本（ADR 0011 已采纳，抽取前提已满足，但边界仍以本 ADR 的实现为准）。服务宿主仍缺进程层，**双宿主对等是「语义层 + 事后层」的对等而非全栈对等**（决策 11），所有对外文案必须承受这一区分。Web Push 需要 HTTPS 或 localhost 与用户授权，存在被拒绝与静默失效的可能，遥控端因此只能是**可选增强**而非可靠通道。per-client 只读会让配置面变大，需要在设置里做清晰呈现。
- **需要同步**：`apps/governance/`（新 crate）、`apps/desktop/src-tauri/src/governance/`（迁出）、`apps/server/src/bridge.rs`（脱敏）、`apps/server/src/runtime_config.rs`（`notifications` 与新增端能力声明）、`apps/server/src/config.rs`（per-client 只读）、`apps/server/src/http.rs`（推送通道）、`ui/src/platform/policy.ts`（端形态与能力降级）、`ui/src/backendContract.json`（宿主与端的能力区分）、`docs/specs/host-parity/`（新）、`docs/specs/client-tiers/`（新）、`docs/specs/server-web-mode/PRODUCT.md`（12 条未勾验收逐条收敛）、`docs/specs/backend-contract/PRODUCT.md`（能力 ID 与宿主维度）、`docs/product-strategy.md`（定位、支柱、阶段 2、路线节点、修订记录）、`docs/adr/README.md`（索引）、`docs/adr/0008`、`docs/adr/0009`、`docs/adr/0011`（宿主复用表述）、`README.md`（已知限制与双宿主说明）、`docs/server-mode.md`（对等后的残余差异）、`docs/runbook.md`（服务宿主部署与升级）、`docs/security/command-capabilities.md`（进程层矩阵）。
- **已知限制**：服务宿主的 Linux 进程层不可用；上游 `goose-acp` 无进程内缝隙（决策 8）；远程/SSH 工作区的进程层与事后层不可达（`docs/specs/remote-workspace/PRODUCT.md`）；Web Push 在部分环境不可用；多用户与企业多租户未做。

## 回滚

- **决策级**：把本 ADR 置为 `废弃`，恢复 ADR 0008 + 0009 + 0011 的现行状态；`apps/governance/` 保留为共享 crate 但仅被桌面引用，或整体回迁 `apps/desktop/src-tauri/src/governance/`。行为回到「桌面单一宿主、服务器端护栏不对等」——**需同时在 `docs/server-mode.md` 与 `README.md` 恢复不等同的表述**，不得留下「双宿主对等」字样。
- **能力级**：语义层复用与端分层各自有内部开关（配置文件，不是用户界面开关）；关闭后服务宿主回落为「仅桌面等价」形态，保护矩阵对应格降为「部分」并说明原因，不得显示为完整。
- **推送级**：关闭服务端推送，遥控端形态下线，`capabilities()` 的 `notifications` 回落为 `false`；Web Push 订阅在客户端侧失效即可，不涉及服务端数据迁移。
- **身份级**：per-client 只读回落为全局 `read_only` 开关，客户端令牌降级为统一权限；已有令牌作废并重新签发（令牌为派生数据，可重建）。
- **数据级**：治理审计流、快照与保护报告均为派生数据，可删除重建；策略规则文件保持兼容读取，回滚不丢用户规则。端能力声明与客户端令牌属性属配置，需随配置回滚，不影响会话内容。
- **补丁级**：本 ADR 不改变补丁集合，无需补丁回滚；若后续做 Linux 补丁适配，其回滚与桌面补丁独立。

## 验证

- **宿主对等（语义层）**：同一高危命令在桌面宿主与服务宿主上触发同一 `forbidden` / `prompt` / `allow` 结果（Rust 集成测试 + `ui/e2e/fake-agent.mjs`）；`allow` 在两端都只对内置 goose 自动放行。
- **宿主对等（脱敏）**：含 `sk-ant-*`、`ghp_*`、`eyJ*` 等样本的伪造工具输出，经桌面与服务宿主转发后**在客户端收到前**均已被替换为 `[redacted]`；两侧规则集同源（`scripts/check-redaction-parity.ps1` 需扩展到服务器宿主）。
- **进程层如实标注**：服务宿主的能力矩阵中进程层三格为「不可用」，UI 文案与 `README.md` 一致；不存在「已拦截」表述。
- **事件推送**：服务宿主产生一条待审批请求 → 桌面端与 Web 端在 5 秒内收到推送 → 审批结果回到后端；未授权 Web Push 的客户端不收到推送但不影响会话（遥控端为可选增强）。
- **端分层**：同一宿主同时接桌面端与遥控端，遥控端只能看到推送、审批与进度，调用文件写入或终端接口被拒并返回可读原因（对应 `ui/src/platform/policy.ts` 的能力降级）。
- **per-client 只读**：只读客户端的写操作被拒；写客户端正常；两者在同一会话下互不影响。
- **一致性门禁**：`npm run check:specs`、`node scripts/check-doc-facts.mjs`、`scripts/check-complexity-tracking.mjs`、`scripts/check-capabilities.mjs` 全绿；`docs/specs/host-parity/` 与 `docs/specs/client-tiers/` 的 AC 全部勾选后，`docs/specs/server-web-mode/PRODUCT.md` 的 12 条未勾验收可一并收敛。
- **交叉宿主一致性**：桌面与服务宿主对同一工作区执行同一命令序列，快照与 diff 结果可对比（同一 `--git-dir` 语义），事后层能力一致。
- **待验证前提**：`apps/governance/` 跨 crate 抽取的边界稳定性（ADR 0011 已采纳，裁决与凭据代理已在宿主进程内且唯一，抽取前提成立）；Linux 侧独立 `--git-dir` 快照在并发写入下的稳定性；Web Push 在目标浏览器与企业环境下的可用率；服务宿主多客户端并发下的推送扇出与丢包表现。

## 关联与前置

- 本 ADR **依赖 ADR 0011 采纳**（该前提已于 2027-01-01 满足）：治理裁决与凭据代理在宿主进程内、且是唯一裁决者，抽取才有稳定边界。0011 已采纳，本 ADR 的宿主复用前提成立；本 ADR 自身的双宿主对等与端分层已于 2027-01-02 全部实现（H1-H8 + C1-C7 共 16 个批次），状态提升为「已采纳」。
- 本 ADR **部分依赖 ADR 0009** 的能力分层结论（深度能力在进程内、桥基线覆盖所有后端），但不取代其结论。
- 与 [0003](0003-local-control-boundary.md)（本地控制鉴权与只读模式）的关系：per-client 只读是 0003 在服务宿主上的延伸，不改变 0003 的能力分组语义。
