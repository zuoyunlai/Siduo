# ADR 0011：工具调用治理由后端进程之外、宿主进程之内的网关统一裁决，任意后端共享同一策略、凭据与审计

- 状态：已采纳（2026-12-31 评审定稿；2027-01-01 治理网关主体代码 `apps/desktop/src-tauri/src/governance/` 落地并注册命令，本 ADR 据此由「提议」升格为「已采纳」）
- 日期：2026-12-30
- 相关 ADR：[0007](0007-acp-backend-transport-modes.md)、[0008](0008-acp-bridge-security-baseline.md)（部分决策由本 ADR 取代）、[0009](0009-backend-contract-layers.md)（部分决策由本 ADR 取代）、[0010](0010-host-owned-assets-backend-adapters.md)、[0012](0012-dual-host-parity-client-tiers.md)（**提议**；在本 ADR 之上，把「宿主进程内网关」升级为跨宿主复用的独立 crate，桌面与服务宿主共用同一实现；本 ADR 的裁决语义、fail-closed、50 ms 预算、`allow` 仅内置 goose 等结论不变）
- 相关规格：新增 `docs/specs/tool-governance-gateway/`、`docs/specs/backend-credential-broker/`（本 ADR 只定架构；行为以规格为准）；修订 [`command-policy`](../specs/command-policy/PRODUCT.md)、[`workspace-trust`](../specs/workspace-trust/PRODUCT.md)、[`backend-contract`](../specs/backend-contract/PRODUCT.md)、[`multi-backend`](../specs/multi-backend/PRODUCT.md)、[`external-backend`](../specs/external-backend/PRODUCT.md)、[`integrated-terminal`](../specs/integrated-terminal/PRODUCT.md)、[`differentiation-visibility`](../specs/differentiation-visibility/PRODUCT.md)、[`remote-workspace`](../specs/remote-workspace/PRODUCT.md)
- 相关代码：`apps/desktop/src-tauri/src/acp_bridge.rs:71`（`Upstream`）、`apps/desktop/src-tauri/src/acp_bridge/payload_policy.rs:203`（`transform_server_payload`）、`payload_policy.rs:354-358`（硬编码 `deepCapabilities == 7` 与 `version == "1.0.0"` 的测试）、`apps/desktop/src-tauri/src/acp_bridge/credential_pipeline.rs:273`（`apply_bridge_credentials`）、`apps/desktop/src-tauri/src/bridge_policy.rs:61`（18 条硬编码高危命令）、`bridge_policy.rs:176`（移除 `allow_always`）、`apps/desktop/src-tauri/src/secret_broker.rs:114`（按名取密钥）、`apps/desktop/src-tauri/src/goose.rs:931-933`（`SIDUO_SECRET_BROKER_*` 只注入 sidecar）、`apps/desktop/src-tauri/src/redaction.rs:5`、`ui/src/redaction.ts`、`patches/goose/0048-secret-hygiene-bundle.patch`（三处同规则）、`apps/desktop/src-tauri/src/mcp_oauth_proxy.rs:1`（回环 OAuth 代理）、`apps/desktop/src-tauri/src/platform.rs:139`（`git_command`，已关 `core.fsmonitor` 与 `log.showSignature`）、`apps/desktop/src-tauri/src/platform.rs:699`（Job Object，stdio/SSH 路径）、`apps/desktop/src-tauri/src/terminal.rs:839`（ConPTY 自建 Job，未走 platform helper）、`apps/desktop/src-tauri/src/snapshots.rs:17`（快照 100 上限）、`apps/desktop/src-tauri/src/audit.rs:1`（方法级审计）、`ui/src/backendContract.json:4`（4 个桥基线能力 + 7 个深度能力）

## 背景

司舵的差异化保护（工作区信任、命令策略、密钥代理、工具输出脱敏、路径围栏、快照与审计）目前有两条互不重叠的实现路径：

- **进程内**：`patches/goose/*.patch` 共 42 个（G4 后 40 个），只作用于随包 goose v1.64.0。命令策略（`0006`、`0076`，G4 已删除，求值迁到 `governance/policy.rs`）、信任过滤（`0052`）、密钥清理（`0034`、`0041`、`0048`、`0077`）都在 goose 进程里，外部 CLI 拿不到。
- **桥层**：`acp_bridge` 对所有后端生效，但只有三件事——帧脱敏、方法级审计、审批路由；对高危命令只有 18 条硬编码提示并移除 `allow_always`（`bridge_policy.rs:61`、`:176`），既不裁决也不阻断。

[ADR 0008](0008-acp-bridge-security-baseline.md) 把这条边界写成结论：桥"只能看到和修改 ACP JSON-RPC 消息"，因此"不承诺桥层等价于 goose 进程内保护"，外部 backend 的覆盖"只能依赖桥层可观察的部分"，并在备选方案里直接否决"把司舵做成强制网关或沙箱"。[ADR 0009](0009-backend-contract-layers.md) 进一步把深度能力固定在"进程内且司舵私有"的一格，只把可观察、可可靠执行的部分留在桥层，并把"把深度能力全部下沉到桥层"列为否决项。

这条边界在 2026-12 的多后端现实下已经站不住：

1. **覆盖面与产品定位相反**。用户每多启用一个后端，受保护范围反而变小；保护矩阵只能如实说明"不继承"，安全价值随推广被稀释。
2. **可拦截面被低估**。桥不只能"观察"：它持有 `session/request_permission` 的应答权（ACP 里由客户端选 option），它注入 MCP 条目与凭据（`credential_pipeline.rs:273`），它是 stdio 与终端后端的**父进程**（`platform.rs:699`、`terminal.rs:839`），它已经在做回环 HTTP 代理（`mcp_oauth_proxy.rs:1`、`secret_broker.rs`）。这些位置都能确定性执行策略，而不只是打警告。
3. **重复实现已经开始**。同一套脱敏规则要在 `ui/src/redaction.ts`、`apps/desktop/src-tauri/src/redaction.rs` 与 `patches/goose/0048-*` 三处手改，靠 `scripts/check-redaction-parity.ps1` 比对；命令策略在 `bridge_policy.rs` 又出现一份 18 条的近似实现。治理逻辑越分散，"哪一层说了算"越说不清。
4. **补丁预算无法靠现状达标**。`0006`（+1,517 / −3）与 `0076`（+991 / −72）合计 **+2,508 新增行**，是单一能力簇里最大的一块可移出量（单补丁体量仍以 `0052` 的 +2,460 / −271 最大）；只要求值逻辑留在 goose，ADR 0009 决策 4 的下降目标就只能靠合并文件凑数。按文件字节比较不是预算口径，本文不再引用 KB。

约束（本 ADR 不改变）：Windows x64 单平台；后端进程内仍然是唯一能在**工具结果进入模型上下文之前**改写内容的位置；远程/SSH 工作区在远端用户权限内执行，司舵无法在其进程树内施加控制；宪法 III「安全边界只能收紧不能放宽」、宪法 IV/VII「不新增后台服务与投机抽象」。

## 决策

1. **治理执行者从后端进程内提升为后端进程之外的网关**。网关位于**宿主进程内**（`apps/desktop/src-tauri/src/governance/`），复用已有的回环 ACP 桥与回环 HTTP 代理，不新增常驻服务、不新开监听端点（CLI hooks 的回调复用 `siduo_mcp` 既有回环监听上的独立秘密路径）；它相对"后端进程"是进程外的，因此对内建 sidecar、外部 stdio、远端 wss、终端托管四类后端都能施加同一套判据。
2. **网关是唯一裁决者**：命令/工具/路径意图的策略求值、凭据读取、治理审计写入，都只由网关做一次；任何后端、hooks 或补丁不得各自再实现一份求值。`bridge_policy.rs` 的 18 条硬编码降级为网关内置规则集的数据项，不再有第二套匹配逻辑。裁决本身是纯函数；**执行裁决不是**——`forbidden`/`allow` 需要桥代客户端向 upstream 写一条应答，由桥在审批双向管道内完成（复用既有的 server request id 跟踪与写端），网关不持有管道写端。
3. **三层拦截，能力按后端如实分档**：
   - 语义层：ACP `session/request_permission` 裁决（forbidden 直接拒绝；prompt 转发人工审批且移除 `allow_always`；**allow 只对内置 goose 自动放行**，外部/远端后端保留人工审批；上游没有 `reject_*` 选项时回 JSON-RPC error 并向 UI 推 `blocked` 通知）、CLI hooks（`PreToolUse` 等回调网关）、宿主代理的 MCP 与工具调用。
   - 进程层：Windows Job Object 限额与句柄约束、受限令牌（去除管理员组与最大权限；「高级」开关、默认关）；目录 ACL 不进本版本。
   - 事后层：跨后端统一的回合快照、diff、回滚、治理审计。
   每一类后端在三层的可达深度必须写进保护矩阵（完整 / 部分 / 仅事后兜底 / 不可用），不得把"仅事后兜底"呈现为"已拦截"。
4. **策略求值语义固定**：`forbidden > prompt > allow`；文件存在但不可读、超 64 KiB 或解析失败时对工具调用 fail-closed；项目级规则只能收紧（项目 `allow` 不得覆盖用户级或内置的 `forbidden`/`prompt`）；人类规则按会话固定快照，学习规则单文件、每次读取。
5. **goose 补丁改为"上报缝隙"**：命令策略求值、信任**判定**、凭据取用从补丁中移出，补丁只保留后端进程内不可替代的部分（把工具意图上报到 ACP、按宿主信任快照过滤项目内容、工具结果进入模型上下文前脱敏、子进程环境清理、hooks/技能/代理语义）并按 ADR 0009 的能力 ID 记账。原求值补丁（`0006`、`0076`）与只补它新增文件保存回退的（`0035`）在网关覆盖后删除；`0052` 的**过滤逻辑保留**，只删重复判定。
6. **凭据只在网关**：Windows 凭据管理器只由网关读取；对外投放三种方式——短期票据 + 回环 broker（需后端配合或补丁缝隙）、子进程环境变量（仅 profile 声明的名字，标注为"浅代理：子进程可读取"）、回环 HTTP 代理（OAuth MCP 已有；provider 走同一模式，仅对支持自定义 base URL 的供应商生效）。凭据不得进入 `backends.json`、日志、会话记录、WebView、模型上下文。
7. **脱敏规则单一来源**：内置令牌正则、用户自定义规则与运行期登记密钥值集中在一份机器可读清单，由 `apps/desktop/src-tauri/src/redaction.rs`（宿主全链路）、`ui/src/redaction.ts`（渲染兜底）与 sidecar 补丁共同消费；三处不再手改，`scripts/check-redaction-parity.ps1` 从"三处比对"改为"清单为真源 + **校验阶段断言**"。**不在构建时改写 `.patch`**：那会破坏补丁哈希、`check-patch-compat.ps1` 与重量基线的可复现性。
8. **模型上下文边界重述**：模型上下文脱敏只承诺"在网关可中介的位置"（宿主代理的 MCP/工具回传、hook 注入）执行；后端自带 MCP、直连网络、终端托管的原始输出**不承诺**撤回，必须在保护矩阵与文案中如实标注。这取代 ADR 0008 把该边界整体归为"桥不可为"的表述，但不承诺后端进程内等价。
9. **网关不可用即 fail-closed，且不提供用户级关闭开关**。策略/凭据/审计任一子模块初始化失败、**或裁决超时（50 ms 预算，测量点＝单条 `session/request_permission` 的内存求值，不含磁盘 I/O）**时，工具类请求一律拒绝并给出可操作原因（`policy-load-error` / `governance-timeout`）；超时不得降级为 `prompt`，否则会让用户批准本应拒绝的命令。会话读取、导出诊断与退出不受影响。回滚以发布为单位（恢复上一版本或重建 sidecar 恢复补丁），不做运行期降级开关（宪法 III）。
10. **取代范围**（与 ADR README「已采纳的 ADR 不直接改写结论」一致，逐条列出）：
    - ADR 0008 背景中的约束——"桥只能看到和修改 ACP JSON-RPC 消息，无法替代外部后端进程内……因此本 ADR 不承诺桥层等价于 goose 进程内保护"：其中"不承诺进程内等价"仍有效；"桥不能裁决"被本 ADR 决策 1–3 取代。
    - ADR 0008 决策 1——桥层只做"审批归属与路由、方法级审计、落盘面脱敏、用量"，"审批策略阻断"仅列为第二批候选：由决策 3 取代（策略裁决成为桥层一等职责）。
    - ADR 0008 决策 5——"未信任工作区与命令策略在外部后端的覆盖只能依赖桥层可观察的部分"：由决策 3–5 取代（新增语义层裁决与进程层控制）。
    - ADR 0008 备选方案——"把司舵做成强制网关或沙箱……否决"：否决理由（本机执行模型无法完整拦截）仍成立的部分保留为"不承诺完整沙箱"；"强制网关"本身改判为采纳，范围限定为决策 3 的三层可达面。
    - ADR 0009 决策 1——桥层定义（只做 ACP 可观察能力）与深度能力层定义（仅随包 goose 的进程内契约）：由决策 1–3 取代；四层结构的其余部分（产品层唯一资产、上游层回馈）保留。
    - ADR 0009 决策 2——深度能力边界固定为"进程内且司舵私有"的一格：由决策 3–5 取代（治理类能力迁到网关，进程内只留不可替代项）。
    - ADR 0009 决策 3——最终实现形态为"上游 tag + 缝隙补丁 + 司舵第一方扩展"：保留，但"第一方扩展"的执行位置从 goose 进程内改为网关。
    - ADR 0009 备选方案——"把深度能力全部下沉到桥层：否决"：改为"按能力分档下沉"，逐能力给出可达深度与残余风险。

### 为什么把凭据代理并入本 ADR

凭据代理（决策 6）与治理裁决共用同一网关进程、同一 fail-closed 面、同一回滚单位：回滚 0011 就同时回滚策略、凭据与审计，不存在"只回滚凭据代理"的发布形态。拆成两篇 ADR 只会得到两个必须同时生效、同时回滚的文档，回滚面并没有真正独立，反而增加"哪篇说了算"的歧义。因此本 ADR 有意承载这一个复合决策，行为细节放进独立的 `backend-credential-broker` 规格，用规格而不是 ADR 承担模式矩阵与逐后端差异。若将来凭据代理出现与治理分离的回滚面（例如独立进程、独立更新通道），再拆 `0012-backend-credential-broker.md`。

## 备选方案

- **继续只在 goose 补丁里做治理（现状）**：外部、远程、终端托管后端永久没有策略与凭据代理，且 42 个补丁的预算目标只能靠合并文件达标；与"多后端总控台"定位直接冲突。否决。
- **给每个后端重复实现补丁（ADR 0008 已否决）**：外部 CLI 闭源或版本漂移，无法维护多份分支；本 ADR 沿用该否决。
- **做完整沙箱（AppContainer / 独立本地账户 / 轻量虚拟机）**：能在进程层真正围住文件系统，但 Node/npx/git/各家 CLI 在 AppContainer 下普遍失败（需要为每个工具开放能力），独立账户会破坏凭据管理器与用户 profile 语义，虚拟机超出安装包与体验边界。否决为默认路径，只保留"Job 限额 + 受限令牌（默认关）"这一最小进程控制（目录 ACL 不进本版本），并在文案里明确"不是沙箱"。
- **把判据放在渲染层（UI）**：WebView 一旦被 XSS 或恶意技能内容攻破即失效，且无法约束终端托管后端的按键流；也违反 NFR-005（不把秘密交给 WebView）。否决。
- **新建独立常驻守护进程**：与宪法 IV/VII 冲突，且多一套生命周期与升级路径。仅在"网关崩溃不得影响 UI"成为验收硬要求时，按计划 G3a/G3b 评估"随宿主启停、纳入同一 Job Object 的子进程"形态，默认不做。

## 影响

- 正面：一次实现、四类后端共享；保护矩阵从"三类后端 × 一个结论"变成"四类后端 × 三层深度"的可验证事实；补丁预算首次有结构性下降路径——删除 `0006`/`0076`/`0035` 后私有补丁 27 → 24、新增行 −2,508（16,265 → 约 13,757），**只有补丁数维度达标（≤27），行数维度距 10,732 阈值仍差约 3,000 行**；`0048` 需拆回 bundle 才能瘦身、`0052` 只能删重复判定（进程内过滤必须保留）；脱敏与路径围栏从三处手改收敛为一处。
- 负面：网关成为新的单点（fail-closed 时工具全拒）；外部后端若既不请求审批也不支持 hooks，语义层对它为零，只能事后兜底，文案必须持续如实；受限令牌可能让个别 CLI 在需要管理员权限时失败（需灰度与诊断）；每类后端都要新增契约测试，否则适配器随上游漂移无人发现。
- 需要同步：`docs/specs/tool-governance-gateway/`（新）、`docs/specs/backend-credential-broker/`（新）、`command-policy`、`workspace-trust`、`backend-contract`（新增桥层能力 ID 与三态口径）、`multi-backend`（保护矩阵与审计口径）、`external-backend`（非目标"不提供沙箱"改为"最小进程控制"）、`integrated-terminal`（终端托管深度）、`differentiation-visibility`（矩阵文案）、`remote-workspace`（远程不可拦截的如实标注）、`docs/compatibility/acp-backends.md`、`docs/security/command-capabilities.md`、`README.md` 已知限制、`docs/product-strategy.md`「不做沙箱承诺」的措辞、`patches/goose/{README.md,LEDGER.md,capability-map.json}`、`scripts/patch-weight-baseline.json` 的现状读数、`ui/src/backendContract.json`（`contractVersion` 升到 1.1.0）。

## 回滚

- 决策级：把本 ADR 置为 `废弃`，恢复 ADR 0008 + ADR 0009 的现行状态；`governance/` 模块保留但不再被桥调用，行为回到"18 条提示 + 移除 `allow_always`"。
- 能力级：语义层、进程层、事后层各自有内部开关（配置文件，不是用户界面开关）；关闭后保护矩阵对应格降为"部分/仅事后兜底"并说明原因，不得显示为完整。
- 补丁级：恢复被删除的 `0006`/`0076`/`0035` 并执行 `scripts/build-goose.ps1` 重建 sidecar；`capability-map.json` 与预算台账同步回滚。回滚补丁前必须确认桥层裁决已关闭，否则会出现双重裁决。
- 数据级：治理审计流与保护报告是派生数据，可直接删除重建；策略规则文件保持兼容读取，回滚不丢用户规则。

## 验证

- 决策一致性：同一命令在内置 goose、fake stdio agent、terminal-hosted 三类路径上得到同一 `forbidden/prompt/allow` 结果（Rust 集成测试 + `ui/e2e/fake-agent.mjs`）；`allow` 只在内置 goose 自动放行，外部/远端必须出现人工审批。
- 攻击样本：恶意 `.git/config`（`core.fsmonitor`/`diff.external`/`core.hooksPath`，触发面是宿主 `workspace_git_*` 而不是快照——快照用独立 `--git-dir <store>`，不读工作区配置）、junction 逃逸（`mklink /J` 指向 `~/.ssh`，语义层对相对路径写不可拦，必须如实标注"未拦截/仅事后"）、无审批 hooks 三类样本进 e2e，结果写入 `docs/evaluation/`。
- 单点与降级：策略文件损坏、凭据管理器不可用、审计写入失败、裁决超时四种故障下，工具请求被拒绝（超时同样 `forbidden`）且会话可读、诊断可导出（fail-closed 用例）。
- 收敛与门禁：`scripts/check-redaction-parity.ps1`（改为清单真源 + 校验阶段断言，不改写 `.patch`）、`scripts/check-patch-weight.ps1`（补丁删除后预算仍 fail-closed，行数缺口如实记录）、`scripts/check-backend-contract.mjs`（新能力 ID、`contractVersion` 与 `capability-map.json` 同步）、`scripts/check-doc-facts.mjs`（ADR 0009 数字与 `patches/goose/README.md` 补丁一览随现状更新）、`scripts/check-complexity-tracking.mjs`、`scripts/check-capabilities.mjs`（新命令三点注册）全绿。
- 预算与规格：`contractVersion` 升 1.1.0 并新增 4 个桥层治理能力 ID（契约共 15 个）；`payload_policy.rs:354-358` 的 `deepCapabilities == 7` 与 `version == "1.0.0"` 断言改为引用单一常量 `CONTRACT_VERSION`（由清单 `include_str!` 解析）；`capability-map.json` 的版本按既有规则与清单比对；`backend-contract` AC 与 `ui/src/backendContract.test.ts` 同批改；`npm run check:specs` 通过。
- 待验证前提（已结案项见文末）：受限令牌下 node/git/goose 的可用性（只影响灰度说明与诊断文案，不改变"默认关"）、`filter.*.clean` 可触发性、旁路差异归零。外部后端是否遵守 deny 不再是"是否统一降级"的开关，而是逐后端能力探测的输入。

## 已定稿（2026-12-31 评审，原「待评审确认」小节）

- 凭据代理不拆独立 ADR（理由见「为什么把凭据代理并入本 ADR」）；`allow` 自动放行只对内置 goose；fail-closed 含超时统一为 `forbidden`；hooks 回调复用既有 `siduo_mcp` 监听。
- **受限令牌**：默认关，作为「高级」开关提供；默认路径只做 Job 限额。
- **目录 ACL**：不进本版本，不建实验位、不留开关。
- **保护报告**：本体入口固定在「设置 → 诊断」；首次引导新增可点击的「保护自检」卡片（攻击演示 + 一页报告），报告可导出分享（同名 `.md` + `.json`）。见 `tool-governance-gateway` FR-016 / AC-022、`differentiation-visibility` FR-011 / AC-015。
- **取消「统一降级」**：每接入一个后端跑一次能力探测，按后端逐项标注（完整 / 部分 / 未拦截 / 未探测），探测写 `kind=probe` 审计事件。见 `tool-governance-gateway` FR-015 / AC-015。
- **`contractVersion`**：保留显式能力清单并新增 4 个桥层治理能力 ID（`tool-call-governance` / `unified-governance-audit` / `credential-gateway` / `governance-report`，契约共 15 个，声明治理覆盖）；版本号收敛为单一常量 `CONTRACT_VERSION`，UI 与 Rust 两侧同源引用，`capability-map.json` 按既有规则做版本相等比对；矩阵档位由清单静态上限与该后端探测结果取较保守者推导。见 `backend-contract` FR-024 / AC-028。
- **终端托管回合边界**：「提交输入 → 输出静默 2–3 秒或提示符重现」近似，checkpoint 在提交前触发，文案写明可能合并相邻回合。见 `integrated-terminal` FR-014。
- **`core.hooksPath`**：`%LOCALAPPDATA%\Siduo\git-empty-hooks`，启动时创建、每次使用前校验为空、必须在工作区之外（防 agent 自行写入 hook）。见 `workspace-trust` FR-018。
- 阶段 G3b 的"独立网关子进程"不进入本版本（保留为条件性备选，仅在"网关崩溃不得影响 UI"成为验收硬要求时重评）。
