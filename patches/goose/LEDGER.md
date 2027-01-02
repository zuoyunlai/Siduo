# goose 补丁台账（2026-12-24）

> 2026-12-25：新增 `0078-deep-contract-handshake.patch`；外移 `0005`、`0008`、`0040` 与内容型内置技能 `0054`、`0056`、`0058`、`0059`、`0064`；并按子系统把 19 个私有补丁合并为 5 个（见文末「按子系统合并治理」）。**当时**共 **51 个**补丁文件。2026-12-28 批次 13（E1）：`0078` 深度契约握手改由司舵 ACP 桥从 `ui/src/backendContract.json` 注入并删除该补丁；`0035`/`0043` 归入私有能力（`command-policy`/`model-reliability`），`0002`/`0003`/`0070` 归维护类 `upstream-candidate`（已提交上游 issue）；2026-12-29 批次 15 再把 8 组同能力补丁按子系统合并为 bundle（最终树不变），当前共 **42 个**补丁文件，能力归属以 `capability-map.json` 与文末「2026-12-28 批次 13（E1）」为准。下文「77/77 分类」表与逐补丁行是 2026-12-24 基线记录，保留旧编号供追溯。2026-12-31：治理网关接管后 `0006`/`0076`/`0052`/`0048` 改判为「迁移」、`0035` 改判为「删除」；**G4 已执行**：删除 `0006`/`0076`/`0035`，新增只上报不裁决的 `0081`，补丁 42 → **40**、私有进程内 27 → **25**，口径见「2026-12-31 治理网关接管后的补丁处置口径」与「2026-12-31 G4 执行结果」。

- 基线：2026-12-24 基线为 `patches/goose/*.patch` 共 **77 个**（0001–0077）；2026-12-25 三批外移并合并后为 **51 个**；2026-12-26 适配 v1.64.0 并新增 0079、0080 后为 **53 个**；2026-12-28 批次 13 下沉 0078 后为 **52 个**；2026-12-29 批次 15 按子系统合并后为 **42 个**；2026-12-31 G4 删除 0006/0076/0035、新增 0081 后为 **40 个**（当前值，与 `scripts/patch-weight-baseline.json` 一致）。当前全部作用于内置 goose v1.64.0（commit `360f14ee`，2026-12-26 由 v1.63.0 升级）。
- 依据：[ADR 0008](../../docs/adr/0008-acp-bridge-security-baseline.md)、[`docs/product-strategy.md`](../../docs/product-strategy.md)、2026-12-24 审计 §7.3。
- 分类口径：
  - **A 桥层可统一**：可在司舵 ACP 桥的消息层为所有后端提供等价或更窄的保护，迁走后补丁可收窄/删除。
  - **D 可提上游**：通用能力强于司舵私有需求，适合向 goose 上游提交 PR/issue。
  - **C 测试/格式维护**：只修上游测试环境或格式化，上游更新后删除。
  - **H 只能 goose 内（hooks 兼容）**、**K 技能/代理**、**P ACP/会话/界面适配**、**M 模型/供应商/工具修复**、**S 安全/Windows/持久化/策略（进程内）**。
- 回滚：任一补丁回滚均删除对应 `.patch` 后执行 `scripts/build-goose.ps1` 重建 sidecar；不涉及数据迁移。每个补丁的详细内容与人工验收见 [`README.md`](README.md)。

## 2026-12-31 治理网关接管后的补丁处置口径（G0 文档先行，G4 才动文件）

依据 [ADR 0011](../../docs/adr/0011-tool-invocation-governance-gateway.md) 与方案 §9.2、§12：治理类求值从 goose 进程内迁到宿主 `governance/` 模块后，下列补丁的**处置口径**改变；**本轮不删除、不改写任何 `.patch` 文件**，补丁数仍为 42、私有进程内仍为 27、预算读数不变。实际删除/拆分在计划 G4 执行，前置条件是 G1 的宿主求值已稳定运行且旁路比对差异为 0。

| 补丁 | 能力 | 处置 | 口径（按 §9.2 三问） |
|---|---|---|---|
| `0006-command-policy` | command-policy | **迁移** | 求值（解析、命令位置匹配、结构化检查、最严决策、学习）迁到 `governance/policy/`；补丁只保留「工具意图一律上报审批」的缝隙，由宿主裁决后回填 allow/deny |
| `0076-command-policy-hardening` | command-policy | **迁移** | fail-closed、会话固定快照、学习文件分离随求值一起迁到网关；补丁侧不再保留求值逻辑 |
| `0035-command-rule-save-fallback` | command-policy | **删除** | 它只补 `0006` 新增的 `command_policy_manager.rs` 里人类规则保存的 EFS/跨盘回退（改 `self.user_rules_path`，与 `command_rules_learned.yaml` 无关）；`0006` 删除后该文件不存在，补丁自然失效。若宿主接管人类规则保存，仍需保留等效回退 |
| `0052-workspace-trust` | workspace-trust | **迁移（分阶段，不删过滤）** | 信任**判定**已在宿主（`workspace_trust.rs`）；进程内「按宿主快照过滤 hints/技能/hooks/插件/MCP/recipes」必须保留（见本文「2026-12-28 跨后端资产归属修订」与 §7.2）。可删的只有重复判定与双读目录，按 +2,460/−271 体量预估 ≤ 10%，需先给函数级清单才能计入收益 |
| `0048-secret-hygiene-bundle` | secret-hygiene | **迁移（部分，需拆 bundle）** | 它是 2026-12-29 合并的 `0048+0051` bundle（成员见 `capability-map.json:163`）：正则块属「桥基线」部分，broker 客户端属「缝隙」。拆回两个补丁会把补丁数从 24 抬回 25，且 `patch-weight-policy.json` 要求新补丁带 `#[test]`，拆 bundle 必须与 G4 同批完成并重算预算 |
| `0034-redact-tool-secrets` | secret-hygiene | **保留** | 工具结果进入模型上下文前的改写只能在进程内 |
| `0041-secret-env-scrub` | secret-hygiene | **保留** | 子进程环境清理（shell/MCP/hook/worktree/provider）只能在进程内 |
| `0077-mcp-env-user-declared` | secret-hygiene | **保留** | MCP 子进程 env 语义在进程内 |
| `0009` `0013` `0026` `0063` `0072` | claude-hooks | **保留（改造）** | hooks 生命周期只能在进程内；「命令型 hook 是否放行」改为回调宿主网关裁决（复用 `siduo_mcp` 监听的独立秘密路径） |

**G4 的验收口径（不得合并成一句「预算达标」）**：

- 删除 `0006`/`0076`/`0035` 并新增只上报不裁决的 `0081` 后，私有进程内补丁 27 → **25**（≤27 阈值），**只有补丁数维度达标**；两簇求值代码（+2,508 新增行）移出后私有新增行为 **13,884**，距 v0.6 的 ≤10,732 阈值仍差 **3,152** 行，必须如实记录。
- 为什么不是 24：`Siduo` 对 sidecar 固定 `GOOSE_MODE: auto`，上游 auto 模式对工具调用直接 `Allow`、不发审批请求；只删不补会让内置 goose 的语义层在 auto 模式下完全不可达（比删除前更松，违反「安全边界只收紧」）。`0081` 只做 `RequireApproval` 上报，不含规则匹配或决策，求值仍是宿主单点。
- `check-patch-weight.ps1 -FailOnRegression -EnforceBudget -EnforcePolicy` 通过，并同批更新 `capability-map.json`、`README.md`「补丁一览」、`scripts/patch-weight-baseline.json`、`scripts/patch-weight-policy.json` 与 ADR 0009 的统计数字；`check-doc-facts.mjs` 必须仍绿。
- 回滚：恢复被删除的补丁、移除 `0081` 并执行 `scripts/build-goose.ps1`；回滚前必须确认桥层裁决已关闭，否则出现双重裁决。
- 迁移顺序（避免策略真空）：宿主求值 + 旁路比对（只记录不裁决）→ 切宿主裁决 → 删补丁求值 → 删 `bridge_policy` 常量。`scripts/check-policy-parity.mjs` 断言向量覆盖、方向性（宿主不得更松）、规则单一来源与「侧车不再有求值入口」。



## 2026-12-31 G4 执行结果

- 删除：`0006-command-policy.patch`、`0076-command-policy-hardening.patch`、`0035-command-rule-save-fallback.patch`。
- 新增：`0081-always-report-tool-approval.patch`（`PermissionInspector` 对已注册的 `developer__shell` 一律 `RequireApproval`，三种模式一致；含 `#[test]`，不匹配规则、不产出决策；未注册或 `!` 直执行的 `shell` 名调用不拦截）。
- 同批修正：`0013-claude-hooks-core.patch` 删去依赖 0006 拒绝文案的 `tool_lifecycle.rs` 测试改动（该测试恢复上游期望）；`scripts/test-goose-patches.ps1` 移除 `permission::command_policy*` 过滤器，保留 `permission::permission_inspector`（覆盖 0081 的测试）。
- 统计（`check-patch-weight.ps1` 实测）：补丁 40（42 → 40）、新增 14,396 / 删除 1,073；私有进程内 25（27 → 25）/ +13,884 / −952；`internalUnion` 19；top5 9,612（66.8%）。行数维度未达标（缺口 3,152），只声明补丁数维度达标。
- 双重裁决：0006/0076 退场后 sidecar 没有求值入口（`scripts/check-policy-parity.mjs` 断言补丁目录不含 `permission/command_policy`、`CommandDecision`、`CommandPolicyManager`、`Command policy requires approval`），`allow` 自动放行只在桥层、且只对内置 sidecar 生效。
- 残余风险（如实记录）：`0081` 只覆盖 `developer__shell`；其它会执行命令的平台工具（如 `computer_control`）与未注册/`!` 直执行的调用于 auto 模式下仍走上游默认，桥层不可见。真机验证（启动应用 + 内置 goose + 外部 stdio 后端各跑一次真实工具调用）本轮未执行，需人工按 `docs/runbook.md` 补跑。
- 验证：`build-goose.ps1` 全链路应用 + 编译；`check-patch-compat.ps1 -Pinned` 40/40；`check-policy-parity`（50 条向量 + Rust 真实求值器）与 presubmit 快速模式（`presubmit passed`）。
- `test-goose-patches.ps1 -Full` 结果（如实记录）：过滤步骤中 `hook lifecycle tests` 在本批把 `0081` 收窄到 `developer__shell` 后全绿（此前匹配 `shell` 会干扰未注册/`!` 直执行的调用）；整轮在 `hook runtime tests` 的 `hooks::tests::session_end_hooks_run_concurrently` 中断——该用例断言两个 900 ms PowerShell hook 并发完成 `< 1600 ms`，本机实测 1.687 s（单独运行 1.57 s，同样贴近上限），属机器性能边界的时序断言，与本批改动无关（本批未触及 hooks/powershell 路径）。另手动跑全量 `cargo test -p goose --lib`（带 Git `sh`，跳过 gcpauth/command_auth/claude_code）：2279 通过、2 失败，失败项是 `compaction_lifecycle` 的两条需要网络/凭据的用例（报 `Network error`），同属环境限制。
- **匹配回归修正（同日补）**：真机会话里 ACP 的工具名是 `shell`（`_meta.goose_extension = developer`），上面「只收窄到 `developer__shell`」导致真实调用静默绕过。`0081` 改为结构化判定 `request.tool_name_parts().tool_name == "shell"` + `goose_extension == "developer"`，`shell` 与 `developer__shell` 都覆盖；并加宿主注入的 `SIDUO_GOVERNANCE_SEAM=1` 门控（`goose.rs`），避免让 34 条上游 hooks 测试进入审批。`scripts/check-policy-parity.mjs` 增加守卫（结构性判定、补丁读该变量、`goose.rs` 设置该变量、从开发者扩展注册表读工具名）。由此新增 17 行，统计同步为新增 14,396 / 私有 +13,884（缺口 3,152）。
- **同批（审计与审批选项）**：审计事件新增 `actor ∈ {host, human, rule}`（`governance/audit.rs`），报告新增按 `actor` 聚合的「放行来源」；`governance/bridge.rs` 只在 `allow` + 内置 sidecar 时保留 `allow_always`，外部与远端后端的对话框只剩一次性选项。以上只改宿主代码，不涉及补丁行数。

- 未决项（如实记录）：`hooks_lifecycle::{unclaimed_offered_call_gets_pre_and_failed_post_hooks, post_tool_use_failure_carries_the_text_and_result_of_an_error_result}` 两条上游测试用 `!` 直接执行模拟「未注册调用」；0081 让这类调用也进入审批，而审批放行后上游 bang 路径不再触发 PreToolUse / PostToolUseFailure 钩子（实测 0 条 payload），因此这两条仍红。没有通过删除断言或放宽缝隙来变绿；下一步要么在测试里注册真实 `shell` 工具、要么在 bang 路径补钩子，需要单独一批。

## 2027-01-01 上游吸收比对（v1.64.0 release note 全量 24 条变更 × 40 个补丁）

前提：司舵已于 2026-12-26 升级 pin 到 v1.64.0（commit `360f14ee`）。比对对象为 [v1.64.0 release note](https://github.com/aaif-goose/goose/releases/tag/v1.64.0) 的全部变更（Features：#13624 PostToolUse hooks 传 tool result+error、#14122 models.dev 统一 provider 目录；Bug Fixes：#14258 DeepSeek thinking-off、#14014 OpenAI reasoning 保留、#13949 Windows ARM64 自更新、#14013 Google 并行函数签名、#13951 code-mode 自动运行、#13708 Windows 安装 PATH 引导、#14137 Bedrock 文档名、#14200 ACP 新 OTel trace、#13920 压缩过滤、#14212 GPT-6.3 Astra、#14029/#14004/#14020 Desktop、#13953 Windows shell 清理测试、#14033 IPC、#14098 shell 预览保留、#13956 MCP stdio 握手重试、#14150 ACP 保留 CallToolResult._meta、#14059 MCP Unicode tag 消毒、#14173 goose-mcp 记忆、#13992 技能发现跳过隐藏目录、#13980 oi-kit thinking/session resume）。**本轮不删任何补丁、不改任何文件**，只记录比对结论。

结论分档：

| 档位 | 数量 | 补丁 | 口径 |
|---|---|---|---|
| v1.64.0 下可删 / 收窄 | **0** | 无 | 司舵私有增量（outcome 元数据、Windows UTF-8 shell、治理缝隙、技能语义、密钥卫生）全部是差异化能力，上游未收 |
| 升 v1.65 优先重跑确认 | 3 | 0025（与 #13953 可能重叠）、0055（与 #13980 同域）、0079（v1.64.0 构建适配） | 升版本时重跑对应测试文件，上游已修则删 |
| 已提上游待 Ready | 6 | 0001(#14540)、0002(#14541)、0003(#14542)、0010/0033/0036/0038(#14534)、0011(#14556) | `capability-map.json` 状态仍 `submitted`，v1.64.0 未接受 |
| 私有差异化，上游不会收 | 31 | 其余全部（0004/0009/0012/0013/0026/0029/0034/0037/0039/0041/0043/0044/0045/0046/0047/0048/0049/0052/0053/0057/0063/0068/0069/0070/0071/0072/0073/0077/0081 等） | 保留，属治理语义/技能语义/ACP 扩展/模型可靠性/工作区信任/密钥卫生 |

关键误报澄清（避免后续按 release note 误删）：

- **#13624「PostToolUse hooks 传 tool result+error」≠ 0037/0039**：0037/0039 注入的是 `response.meta.outcome`（审批过期/解析错误/policy_denied 的失败归类元数据），不是 hook payload 字段；上游只改 PreToolUse/PostToolUse 的入参，未覆盖 outcome 模型。
- **#14122「models.dev 统一 provider 目录」≠ 0049/0004**：0049 是 `decision_provider`（openai-compatible 决策后端）这一架构新增，上游修的是 provider 层 bug（#14258/#14014）。长期可评估司舵 `ui/src/settings/engine.json` 对接 models.dev 目录，属长期简化非即期减债。
- **#13992「技能发现跳过隐藏目录」≠ 0053/0057/0069/0070/0071**：上游只改发现过滤；司舵改 frontmatter 执行语义、技能 fork agent、项目源 containment、源分层（shadowed），跨多文件，未被覆盖。
- **#14150「ACP 保留 CallToolResult._meta」≠ 0012/0073**：0073 的 `enrichment.rs` 与自定义请求扩展（`custom_requests.rs`/`load_session.rs`）是司舵 UI 专用协议，非 `_meta` 保留。
- **#13980「oi-kit thinking/session resume」≠ 0047**：0047 的 fork 分支是协作模板语义；上游改 resume key 与 trace。

对 v0.8 行数债的含义：上游侧即期减债空间为零。行数缺口（v0.8 阈值 4,860、当前私有生产新增 8,840、差约 3,980）只能走台账既定两条路径——`0052-workspace-trust` 重复判定清理（预估 ≤10%）、`0048-secret-hygiene-bundle` 拆 bundle 把桥基线部分外移宿主。下一次升 v1.65 时的固定动作：重跑 0025/0055/0079 三个 C 类补丁对应测试，上游已修则删。

## 2027-01-01 上游补提（继全量比对后的漏报补齐）

依据「能提上游的都提」原则，对上一轮比对中「已提 / 应提未提 / 不可提」三档做最终核查，发现两处漏报并补齐，同步修正两处状态标注。**本轮只提 issue、不删补丁、不改 sidecar。**

| 补丁 | 动作 | 上游线程 | 说明 |
|---|---|---|---|
| 0043-windows-image-path-detection | **新提 issue** | [#14673](https://github.com/aaif-goose/goose/issues/14673) | 此前 capability-map 只关联 #13003 但从未发言；本次单开 issue 说明 Windows 反斜杠路径检测 + clean_path dot 处理，注明等 #13003 定 keep vs remove 后再提 PR |
| 0073 bundle 内 0080 重连路由 | **新提 issue** | [#14674](https://github.com/aaif-goose/goose/issues/14674) | 此前只在 #11684 评论、未单提；本次单开 issue 聚焦 session/load 重发 pending permission 的 reconnect 契约，等 maintainer 确认后提取独立 PR |
| 0047-session-fork-branch | 状态修正 | 引用 #14464 | `upstreamStatus` 保持 `not-submitted`：fork 分支是协作模板语义，私有差异化（by-design-private），不投入上游 PR；#14464 仅作同域引用（2026-12-30 已以 duplicate 关闭） |
| 0043 | 状态修正 | #14673 | `upstreamStatus` 由 `not-submitted` 改为 `submitted`；能力归属仍是私有 `model-reliability`（见「2026-12-28 批次 13（E1）」），`maintenance` 保持 `null` |
| 0073-bundle | 状态修正 | #14674 | `upstreamStatus` 保持 `not-submitted`：bundle 成员 0080 已单提 issue，但 0073/0075 私有、bundle 整体未上游化，patch 级不记「部分已提」 |

至此「可提上游」清单全部清零：已提 issue 共 8 条（#14534、#14540、#14541、#14542、#14556、#14557、#14673、#14674），另两条已以评论贡献（#11399 测试向量、#11684 回归用例）。剩余 30 个补丁为私有差异化或 C 类测试维护，不适用上游化。

## 2027-01-01 上游二轮补提（复查「私有」簇中的通用缺陷）

对上一轮被归为「私有差异化」的 30 个补丁做二次复查，发现其中两个含通用缺陷而非纯私有语义，补提上游。**本轮仍只提 issue、不删补丁、不改 sidecar。**

| 补丁 | 动作 | 上游线程 | 说明 |
|---|---|---|---|
| 0034-redact-tool-secrets | **新提 issue** | [#14675](https://github.com/aaif-goose/goose/issues/14675) | 工具结果进入模型上下文前自动掩码环境中识别为密钥的值。通用安全能力，任何 goose 用户都会受益；硬编码点仅「从 std::env::vars() 收集」可上游化。等 maintainer 定 placeholder 是否等长、structured_content 是否扫描 |
| 0053-skill-frontmatter-execution | **新提 issue（部分）** | [#14676](https://github.com/aaif-goose/goose/issues/14676) | 仅「agent frontmatter 未知字段被静默丢弃」属通用缺陷（#[serde(flatten)] catch-all）；补丁内 memory 文件加载与 skills/frontmatter 执行语义仍私有 |

**明确不提的（如实记录原因）**：

- **0041-secret-env-scrub / 0077-mcp-env-user-declared**：实现依赖 `crate::subprocess::apply_siduo_tool_environment` 私有函数与 `SIDUO_` 前缀环境变量，是司舵宿主↔sidecar 的私有协议，非 goose 通用能力。
- **0048-secret-hygiene-bundle**：含 redact 正则（桥基线，已宿主化）与 secret-broker（司舵密钥管理私有机制），bundle 拆分时已规划，不作为单一 issue 上游化。
- **0052-workspace-trust**：工作区信任快照是司舵安全边界，上游无等价概念；其「重复判定清理」是司舵自己代码债，不该提上游。
- **claude-hooks 簇（0009/0013/0026/0063/0072）**：对 Claude Code settings.json 的兼容映射，非 goose 上游通用能力。
- **skill-agent 语义簇其余（0057/0069/0071）**：技能 fork agent、worktree 隔离、源分层是司舵私有产品语义。
- **model-reliability（0004/0049/0079）**：decision_provider 架构新增、构建适配，非上游 bug。

更新后已提 issue 共 **10 条**：#14534、#14540、#14541、#14542、#14556、#14557、#14673、#14674、#14675、#14676；评论贡献 2 条（#11399、#11684）。剩余 28 个补丁确认为私有差异化或 C 类测试维护，不再适用上游化。

## 2027-01-01 上游三轮补提（复查「ACP 协议层」簇）

对剩余 28 个补丁做三次复查，发现两个 ACP 协议层通用 gap 此前被误判为「司舵 UI 专用协议」，补提上游。**本轮仍只提 issue、不删补丁、不改 sidecar。**

| 补丁 | 动作 | 上游线程 | 说明 |
|---|---|---|---|
| 0037-tool-outcome-meta + 0039-tool-outcome-coverage | **新提 issue（同簇合并）** | [#14677](https://github.com/aaif-goose/goose/issues/14677) | 「工具失败只返回纯文本错误，ACP client 无法结构化区分 user_denied / policy_denied / parse_error / tool_unavailable」是 ACP 协议层通用 gap；司舵 outcome meta（code/source/retryable）可上游化。等 maintainer 定 code 词表后提 PR |
| 0012-available-extensions | **新提 issue** | [#14678](https://github.com/aaif-goose/goose/issues/14678) | `session/config/extensions` 只返回已配置扩展，client 无法发现「还有哪些可启用」；`available` 字段是 ACP 协议层通用 gap |

**明确不提的（继续如实记录）**：

- **0073 bundle 内 0073-session-suggest / 0075-tool-call-label-language**：司舵 UI 专用（suggest 下一步问题、工具标题本地化），非 ACP 协议通用 gap。
- **0071-source-layers 的 include_shadowed**：源分层（受信任/项目/全局 shadowed 查询）是司舵工作区信任模型的私有语义，上游无等价概念。
- **0004-model-reliability-bundle**：provider fallback 与能力画像是司舵多后端统一的私有架构，非上游 bug。
- **0029-regenerate-truncate**：ACP 重生成截断是司舵 UI 专用交互。

更新后已提 issue 共 **12 条**：#14534、#14540、#14541、#14542、#14556、#14557、#14673、#14674、#14675、#14676、#14677、#14678；评论贡献 2 条（#11399、#11684）。剩余 26 个补丁确认为私有差异化或 C 类测试维护。

## 2027-01-01 capability-map.json 对账（三轮补提后状态闭环）

按 `capability-map.json` 实际分桶（`node` 解析校验 JSON 合法），40 个补丁的上游状态分布：

| upstreamStatus | 数量 | 补丁 | 对应 issue |
|---|---|---|---|
| submitted | 14 | 0001、0002、0003、0010、0011、0012、0033、0034、0036、0037、0038、0039、0043、0070 | #14540、#14541、#14542、#14534(×4)、#14556、#14678、#14675、#14677(×2)、#14673、#14557 |
| not-submitted | 26 | 0004、0009、0013、0025、0026、0029、0041、0044、0045、0046、0047、0048、0049、0052、0053、0055、0057、0063、0068、0069、0071、0072、0073、0077、0079、0081 | 私有差异化 / C 类测试维护；其中 0047（#14464 同域引用）、0053（#14676 部分通用缺陷）、0073（成员 0080 → #14674）、0081（#11399 评论贡献测试向量）的线程写在 `upstreamIssue`/`upstreamNote` |

对账修正（本轮补）：

- **0073-bundle**：`upstreamIssue` 由 `#11684` 改为 `#14674`（0080 已单提），`#11684` 降级为历史评论贡献；`maintenance` 保持 `null`（bundle 仍是私有 `acp-extensions` 能力）。
- **0081**：`upstreamStatus` 保持 `not-submitted`（2026-12-25 已在 #11399 评论贡献测试向量；按 `check-backend-contract.mjs` 的口径「只评论不提交补丁」记 `not-submitted`，评论贡献写在 `upstreamNote`）；`maintenance` 保持 `null`。

issue 去重口径：14 个 submitted 补丁对应 12 条独立 issue（#14534 一条覆盖 EFS 簇 4 个补丁）。「能提上游的都提」到此闭环。

## 2027-01-02 upstreamStatus / maintenance 字段口径回正（只改字段，不改补丁）

`de348e36` 在补提 issue 时给 8 个补丁同时写了 `capabilityId` 与 `maintenance`，并引入了三个脚本枚举里没有的状态值（`by-design-private`、`partial-submitted`、`comment-contributed`），`check-patch-weight.ps1` 的 capability-map 校验与 `check-backend-contract.mjs` 的「必须且只能登记一个」随即报错（`result=FAIL` / `backend-contract` 12 条错误）。本轮只回正字段，**不改任何 `.patch`、不重建 sidecar**。

口径（以脚本枚举为准，不放宽校验）：

- `capabilityId` 与 `maintenance` **二选一**。补丁本体仍是私有进程内能力的，一律保留 `capabilityId`、`maintenance` 置 `null`；提升上游 issue 不改变归属——改归属会缩小私有预算读数，等于用记账让门禁变绿。
- `upstreamStatus` ∈ {`not-submitted`, `submitted`, `accepted`, `merged`}（本节口径与「能力归属与私有增量预算（2026-12-25）」一致）。**patch 级**语义是「这个补丁整体是否已提交上游」：只提了补丁内某个通用缺陷（0053）、只提了 bundle 某个成员（0073）、或只在该线程留评论/测试向量（0081、0047 引用），一律记 `not-submitted`；具体线程与「部分」「评论」的事实写在 `upstreamIssue`/`upstreamNote`，不另造状态值。

回正明细：

| 补丁 | 原值 | 现取值 | 依据 |
|---|---|---|---|
| 0012 / 0034 / 0037 / 0039 / 0043 | `capabilityId` + `maintenance: upstream-candidate` | `capabilityId` 保留（`acp-extensions`/`secret-hygiene`/`acp-extensions`/`acp-extensions`/`model-reliability`）+ `maintenance: null`，`upstreamStatus: submitted` 不变 | 2026-12-28 批次 13（E1）与「能力归属与私有增量预算」把 0034/0037/0039/0012/0043 列为私有进程内能力；补提 issue 不改变归属 |
| 0053 | `maintenance: upstream-candidate` + `partial-submitted` | `capabilityId: skill-agent-semantics` + `maintenance: null` + `not-submitted` | 本节「二轮补提」：只有「frontmatter 未知字段丢弃」这一通用缺陷提了 #14676，memory 加载与执行语义仍私有 |
| 0073 | `maintenance: upstream-candidate` + `partial-submitted` | `capabilityId: acp-extensions` + `maintenance: null` + `not-submitted` | 「三轮补提」：只有成员 0080 提了 #14674，0073/0075 属司舵 UI 专用协议 |
| 0047 | `by-design-private` | `capabilityId: acp-extensions` + `maintenance: null` + `not-submitted` | 「77/77 分类」D 类 + `docs/goose/upstream-triage.md`：#14464 已于 2026-12-30 duplicate 关闭，fork 分支为私有语义，不投入上游 PR |
| 0081 | `maintenance: comment-contributed` + `comment-contributed` | `capabilityId: command-policy` + `maintenance: null` + `not-submitted` | `check-backend-contract.mjs` 头注：只留评论/测试向量的接触记 `not-submitted`；#11399 评论链接保留在 `upstreamNote` |

读数（`check-patch-weight.ps1 -FailOnRegression -EnforceBudget -EnforcePolicy`）：补丁 40、私有进程内 25（不变）、私有 `+13,815` / 生产 `+8,840`（不变）、维护类 `test-format=6` / `upstream-candidate=9` / `bridge-candidate=0`；`result=PASS`。`check-backend-contract.mjs`：`40 patches attributed (25 private in-process)`。

## 2026-12-28 跨后端资产归属修订（ADR 0010）

依据 [ADR 0010](../../docs/adr/0010-host-owned-assets-backend-adapters.md) 与 [`backend-skills`](../../docs/specs/backend-skills/TECH.md)：司舵 Host 已为 `claude-code` 预设提供原生技能管理（`.claude/skills` / `~/.claude/skills`，受信任门禁与路径 containment），该路径不经过 goose 的 `_goose/unstable/sources/*`。**本轮不改任何补丁文件或 sidecar，补丁总数仍为 53 个**；下表是本轮后的保留依据与后续清理口径。

| 补丁组 | 编号 | 本轮结论 |
|---|---|---|
| K 技能/代理执行语义 | 0053、0057、0065、0067、0069、0070、0071 | 保留。仍用于内置 goose 后端的技能加载/来源接口、frontmatter 执行、worktree 隔离、fork 选择 agent、项目来源 containment 与来源层（shadowed）查询；claude-code 后端不经过这些补丁。 |
| S 工作区信任 | 0052 | 保留。goose 后端仍按会话信任快照过滤项目技能/hooks/插件/MCP/agents 等；Host 原生技能命令同样复用该信任注册表，但这不替代 goose 进程内过滤。 |
| H Claude hooks 兼容 | 0009、0013、0026、0030、0063、0066、0072、0074 | 保留。只在内置 goose 后端生效；外部 Claude Code 后端按 Claude 自身规则执行 `.claude/settings.json` 与插件 hooks。 |
| P ACP/会话/界面适配 | 0002、0012、0029、0037、0039、0073、0075 等 | 保留（0078 深度契约握手已于 2026-12-28 下沉桥层并删除）。它们是司舵 UI 专用的 goose ACP 扩展（结构化 diff、扩展列表、重生成、outcome、suggest、工具标题等）；与“外部 ACP 后端连接”是两回事——后者是上游 goose 桌面端/CLI 已有能力。 |
| 其余 A/D/C/M/S 组 | 见上表 | 本轮不受影响；按原归属继续按上游化/合并治理，不因 Host 技能管理改动而删除。 |

**后续清理候选（仅记录，不在本轮执行）**：

1. 内置 goose 后端的 `.agents/skills` 技能 CRUD/导入导出已改由 Host-first 管理（2026-12-28 后续修订），但只读插件/内置/配置目录层仍由 goose `_goose/unstable/sources/*` 补齐。**审计结论（2026-12-28）：`sources/create|update|delete|import|export` 是上游 goose 既有 ACP 接口，司舵补丁并未实现它们；补丁里只有 `0071` 给 `sources/list` 增加 `include_shadowed`（以及来源层 shadow 标记），它仍是 goose 设置页展示“被覆盖的技能”的必要能力，不能删除。** `sources.rs` 被其它补丁触及的部分（0025/0044 测试、0036 EFS 回退、0052 信任、0053 技能语义）均与 UI 迁移无关，保持保留。`0053`/`0057`/`0065`/`0067`/`0069` 是执行语义，不能因 UI 迁移删除，只能随上游吸收或另立规格下线。
2. `0052` 工作区信任与 `0070` 项目来源 containment 是安全修复，必须保留到上游提供等价能力并进入固定 tag（`0070` 对应上游 issue #14557）；不得以“UI 已迁 Host”为由删除。
3. `0009`/`0013`/`0026`/`0030` 等 hooks 兼容仅在外部/上游出现等价 ACP 或配置层映射后再评估；外部 Claude Code 后端的原生 hooks 不属于这些补丁的删减依据。
4. P 类补丁只在 goose 上游提供与司舵 UI 等价且稳定的 ACP 方法后迁用上游并删除对应补丁；不在本轮改动。

**退出/验收门槛**：任何补丁删除或改写必须另立独立批次，并同步 `patches/goose/*.patch`、`capability-map.json`、本台账与 `README.md`，重建 sidecar 后执行 `scripts/build-goose.ps1`、`scripts/test-goose-patches.ps1 -Full`、`scripts/check-patch-compat.ps1 -Pinned` 与 `scripts/presubmit.ps1`。本轮只做归属修订，不满足上述批次条件，故不删补丁。

## 77/77 分类

| 类别 | 补丁编号 | 去向 / 说明 |
|---|---|---|
| A 桥层可统一 | 0006、0076（命令策略/审批强化）、0034、0048（工具输出脱敏） | 0006/0076：**2026-12-31 改判为迁移**——求值迁到宿主治理网关，补丁退化为「一律上报审批」的缝隙，见「2026-12-31 治理网关接管后的补丁处置口径」；0034/0048：桥层已对上游帧做显示/转录脱敏（`acp_bridge/ws_protocol.rs::redact_server_payload`），goose 补丁保留模型上下文侧脱敏，补丁不删，标注「双轨」 |
| D 可提上游 | 0001（Windows UTF-8 shell）、0011（定时任务中文名）、0047（session/fork 分支）、0072（hook 退出码与纯文本上下文）、0074（hook 上下文与工具配对） | 先提 issue/PR；未合并前保留 |
| C 测试/格式维护 | 0025、0044、0045、0046、0055、0068 | 上游更新后删除；不投新功能 |
| H 只能 goose 内 · hooks 兼容 | 0009、0013、0014、0015、0016、0017、0018、0019、0020、0021、0022、0023、0024、0026、0027、0028、0030、0031、0032、0063、0066 | hooks 由 sidecar 加载/执行，桥层不可替代；保留，优先复用上游已有实现 |
| K 只能 goose 内 · 技能/代理 | 0053、0057、0060、0061、0062、0065、0067、0069、0070、0071 | 技能加载、frontmatter、worktree 隔离与来源分层；内容型内置技能包已外移（2026-12-25） |
| P 只能 goose 内 · ACP/会话/界面适配 | 0002、0005、0012、0029、0037、0039、0040、0073、0075 | 结构化 diff、Tauri Origin、扩展列表、重生成、outcome meta、`/ready`、suggest、工具标题本地化；依赖 goose 协议扩展，保留 |
| M 只能 goose 内 · 模型/供应商/工具修复 | 0003、0004、0007、0049、0050 | 参数修复、能力画像、provider 重试、typesafe 判定、auto effort；在 goose 推理路径内，保留 |
| S 只能 goose 内 · 安全/Windows/持久化/策略（进程内） | 0010、0033、0035、0036、0038、0041、0042、0043、0051、0052、0077 | 跨盘 rename 回退、shell/MCP 环境清理、图片路径、secret broker、工作区信任快照、MCP env 优先级；进程内执行，桥只能审计/提示，保留。**2026-12-31 处置**：`0035` 随 `0006` 删除而失效（删除）；`0052` 只删重复判定、进程内过滤保留；`0041`/`0077`/`0034` 保留（见「2026-12-31 治理网关接管后的补丁处置口径」） |

> 覆盖校验：2026-12-24 基线 0001–0077 共 77 个编号全部且仅出现一次（A 5 + D 5 + C 6 + H 21 + K 15 + P 9 + M 5 + S 11 = 77）；2026-12-25 外移 0005、0008、0040 与 0054/0056/0058/0059/0064 并新增 0078 后，当前 51 个（A 4 + D 5 + C 6 + H 6 + K 7 + P 8 + M 5 + S 10 = 51）。

## 候选迁移/减负顺序（R3-2 ~ R3-4）

1. **桥层显示/转录脱敏（已完成）**：`redact_server_payload` 与 `ServerFrameRedactor` 已覆盖内置 sidecar（`relay_server_frames`）、stdio 子进程（`pump_child_lines`）、远端明文 WebSocket（`pump_server_frames_redacted`）与 TLS WebSocket（`pump_tls_downstream`）。效果：外部后端工具输出/文本中的 token 模式在进入 UI 与转录前被等长掩码；不撤回已进入外部模型上下文的内容。
2. **桥层审批策略提示（R3-3，已做非阻断提示）**：`bridge_policy.rs` 对上游 `session/request_permission` 的 shell 高危模式注入 `params._meta.siduo.bridgePolicy` 警告，审批框显示提示；不阻断（避免外部后端无等价确认路径时误伤）；阻断式策略仍待后续评估。
3. **上游 PR（R3-4，2026-12-25 已发布）**：用 `gh` 核对了上游仍在线的线程并写了 3 份材料（见文末「上游吸收核查与对接草案」），**获 owner 明确批准后已于 2026-12-25 发布**：`0006`/`0076` 对应上游 #11399（维护者已定方向，与我方实现有四处冲突，**以评论形式贡献测试向量与 fail-open 缺陷确认，未提实现 PR**：[issuecomment-8057529472](https://github.com/aaif-goose/goose/issues/11399#issuecomment-8057529472)）；`0008` 对应 #11684（已有未合并 PR #11668，**以评论形式补充最小可验证行为与两个回归用例，未另开 PR**：[issuecomment-8057530538](https://github.com/aaif-goose/goose/issues/11684#issuecomment-8057530538)）；`0010`/`0033`/`0035`/`0036`/`0038` 的 EFS/跨设备 rename 回退提案**以新 issue 提交**：[aaif-goose/goose#14534](https://github.com/aaif-goose/goose/issues/14534)（0035 依赖 0006 新增文件、未随簇提交）。
4. **补丁预算**：目标 v0.6 前补丁数或新增行数较 2026-12-24 基线下降 ≥30%，v0.8 前 ≥50%；不通过删测试或降低安全边界达成。当前基线：77 个补丁（新增行数见 `scripts/check-patch-compat.ps1` 或 `git diff --stat` 记录）。

## 补丁重量与触达层基线（2026-12-24 实测）

- 统计口径：逐文件解析 `patches/goose/*.patch` 的 `diff --git a/<path>`（纯 unified diff 无该头时回退读 `--- a/<path>`）统计触达路径；新增/删除行按 hunk 状态计数（进入 `@@` 后逐行数 `+`/`-`，跳过 diff 与文件头）。该数字包含测试与补丁行，表示补丁体量，不等同于缺陷数或冲突概率；一个补丁可触及多层，按补丁文件名去重。
- 总计：**53 个补丁，+15,593 行 / -1,143 行**（v1.64.0 升级 + 2026-12-26 命令策略安全对齐 + 0080 重连审批路由后；0080 为 +53 / -5，私有进程内 39 个 / +15,332 / -1,064）。
- 触及层汇总：**11 个触及 `crates/oi-kit-*` 内部**；**25 个触及 `crates/goose/src/agents/state_machine*`**；两者交集 4 个；并集 **32/77 = 41.6%**。
- 头部体量：新增行最多的前 5 个补丁合计 **6,644 行（占全部 `+` 行 42.9%）**：
  - `0052-workspace-trust.patch`：+2,342 / -268（工作区信任快照与过滤面；进程内保护，不迁桥降级）
  - `0009-claude-settings-hooks.patch`：+1,605 / -128（Claude Code settings hooks；goose 内兼容，优先复用/上游化）
  - `0006-command-policy.patch`：+1,517 / -3（命令审批策略/学习；桥层候选，先等价原型再收窄）
  - `0030-claude-hooks-plugins.patch`：+593 / -28（Claude 插件 hooks；goose 内兼容，保留）
  - `0026-claude-hooks-compat-fixes.patch`：+589 / -70（hooks 生命周期修复；goose 内兼容，保留）
- 触达层图例：`oi-kit 内部` = 触及 `crates/oi-kit-*`；`goose 状态机内部` = 触及 `crates/goose/src/agents/state_machine*`；`oi-kit + 状态机` = 两者都触及；`其它适配面` = 未触及上述两类内部层的 goose/ACP/测试适配路径。触及层只描述修改位置，不改变上面 A/D/C/H/K/P/M/S 的去向分类。

### 77/77 触达层、体量与减重候选

<!-- PATCH-WEIGHT-TABLE:START -->
| 编号 | 类别 | 触达层 | + / - | 减重候选 / 说明 |
|---|---|---|---:|---|
| 0001 | D | 其它适配面 | +35 / -2 | 可提上游（D，Windows UTF-8 shell）；需授权后 issue/PR，接受前保留 |
| 0002 | P | 其它适配面 | +122 / -45 | ACP/会话/界面协议适配；保留，依赖 goose 扩展 |
| 0003 | M | oi-kit + 状态机 | +98 / -1 | goose 推理路径 + oi-kit 内部；保留修复，优先上游化/公开稳定修复，不迁桥 |
| 0004 | M | goose 状态机内部 | +224 / -3 | 模型/供应商/工具推理路径；保留，优先上游化 |
| 0005 | P | 其它适配面 | +32 / -1 | ACP/会话/界面协议适配；保留，依赖 goose 扩展 |
| 0006 | A | goose 状态机内部 | +1517 / -3 | 桥层候选：按 ADR0008 先原型策略提示/审批缓冲；无等价确认路径前不删 |
| 0007 | M | oi-kit 内部 | +142 / -2 | provider 路径保留；优先上游 oi-kit/goose；不重复嵌宿主 |
| 0009 | H | goose 状态机内部 | +1605 / -128 | goose hooks 兼容保留；优先复用/上游化，拆分体量不删保护 |
| 0010 | S | 其它适配面 | +13 / -2 | 进程内安全/Windows/持久化；原则上保留，仅可收窄纯辅助逻辑或上游化 |
| 0011 | D | 其它适配面 | +13 / -2 | 可提上游（D，定时任务中文名）；需授权后 issue/PR，接受前保留 |
| 0012 | P | 其它适配面 | +21 / -2 | ACP/会话/界面协议适配；保留，依赖 goose 扩展 |
| 0013 | H | goose 状态机内部 | +103 / -7 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0014 | H | goose 状态机内部 | +250 / -7 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0015 | H | goose 状态机内部 | +340 / -11 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0016 | H | 其它适配面 | +12 / -3 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0017 | H | goose 状态机内部 | +113 / -16 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0018 | H | goose 状态机内部 | +104 / -4 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0019 | H | goose 状态机内部 | +63 / -3 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0020 | H | 其它适配面 | +99 / -19 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0021 | H | goose 状态机内部 | +171 / -20 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0022 | H | 其它适配面 | +247 / -3 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0023 | H | goose 状态机内部 | +31 / -4 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0024 | H | goose 状态机内部 | +230 / -12 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0025 | C | 其它适配面 | +34 / -24 | 测试/格式维护；确认上游已不需后优先删除 |
| 0026 | H | goose 状态机内部 | +473 / -120 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0027 | H | goose 状态机内部 | +398 / -17 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0028 | H | goose 状态机内部 | +589 / -70 | goose hooks 生命周期修复保留；优先上游化，确认上游采用后再评估 |
| 0029 | P | 其它适配面 | +60 / -0 | ACP/会话/界面协议适配；保留，依赖 goose 扩展 |
| 0030 | H | 其它适配面 | +593 / -28 | goose 内 hooks 兼容保留；优先上游化，暂不作为首批删除 |
| 0031 | H | 其它适配面 | +178 / -1 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0032 | H | 其它适配面 | +274 / -21 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0033 | S | 其它适配面 | +11 / -3 | 进程内安全/Windows/持久化；原则上保留，仅可收窄纯辅助逻辑或上游化 |
| 0034 | A | 其它适配面 | +89 / -2 | 双轨：goose 上下文侧环境变量脱敏保留；桥层显示/转录脱敏已存在 |
| 0035 | S | 其它适配面 | +10 / -3 | 进程内安全/Windows/持久化；原则上保留，仅可收窄纯辅助逻辑或上游化 |
| 0036 | S | oi-kit 内部 | +37 / -5 | Windows/EFS 持久化修复；优先上游 oi-kit，接受前保留 |
| 0037 | P | oi-kit 内部 | +158 / -15 | ACP 结果元数据适配；保留，评估上游/稳定公开接口，不扩内部补丁 |
| 0038 | S | 其它适配面 | +29 / -10 | 进程内安全/Windows/持久化；原则上保留，仅可收窄纯辅助逻辑或上游化 |
| 0039 | P | oi-kit + 状态机 | +36 / -11 | 结果覆盖内部 + ACP；保留，优先上游化/稳定接口，不迁桥 |
| 0040 | P | 其它适配面 | +8 / -2 | ACP/会话/界面协议适配；保留，依赖 goose 扩展 |
| 0041 | S | 其它适配面 | +6 / -0 | 进程内安全/Windows/持久化；原则上保留，仅可收窄纯辅助逻辑或上游化 |
| 0042 | S | oi-kit 内部 | +6 / -0 | 进程内密钥清理必须保留；上游 oi-kit 修复可替代时再移除 |
| 0043 | S | oi-kit 内部 | +39 / -1 | Windows 路径修复；优先上游 oi-kit，接受前保留 |
| 0044 | C | 其它适配面 | +5 / -4 | 测试/格式维护；确认上游已不需后优先删除 |
| 0045 | C | 其它适配面 | +12 / -16 | 测试/格式维护；含 v1.63 新增 hint 测试的 env_lock 适配；确认上游已不需后优先删除 |
| 0046 | C | 其它适配面 | +12 / -0 | 测试/格式维护；确认上游已不需后优先删除 |
| 0047 | D | 其它适配面 | +335 / -4 | 可提上游（D，session/fork）；需授权后 issue/PR，接受前保留 |
| 0048 | A | 其它适配面 | +182 / -20 | 双轨：模型上下文侧 token 脱敏保留；桥层显示/转录脱敏已存在 |
| 0049 | M | 其它适配面 | +181 / -4 | 模型/供应商/工具推理路径；保留，优先上游化 |
| 0050 | M | 其它适配面 | +2 / -3 | 模型/供应商/工具推理路径；保留，优先上游化 |
| 0051 | S | 其它适配面 | +69 / -9 | 进程内安全/Windows/持久化；原则上保留，仅可收窄纯辅助逻辑或上游化 |
| 0052 | S | goose 状态机内部 | +2340 / -268 | 必须保留（进程内信任过滤）；v1.63 子目录 hints 适配后保留；不迁桥降保护 |
| 0053 | K | oi-kit 内部 | +492 / -9 | 技能 frontmatter 内部改造；先上游化/公开技能接口，不扩内部补丁 |
| 0055 | C | goose 状态机内部 | +10 / -6 | 测试/格式维护；确认上游已不需后优先删除 |
| 0057 | K | 其它适配面 | +425 / -1 | 技能/代理内部；内容型可逐步上游，不整批搬桥 |
| 0060 | K | goose 状态机内部 | +362 / -2 | 技能/代理内部；内容型可逐步上游，不整批搬桥 |
| 0061 | K | 其它适配面 | +167 / -17 | 技能/代理内部；内容型可逐步上游，不整批搬桥 |
| 0062 | K | oi-kit + 状态机 | +164 / -10 | 技能上下文隔离内部；保留能力，优先上游化/公开稳定扩展面 |
| 0063 | H | goose 状态机内部 | +543 / -10 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0065 | K | 其它适配面 | +45 / -33 | 技能/代理内部；内容型可逐步上游，不整批搬桥 |
| 0066 | H | goose 状态机内部 | +99 / -1 | goose 内 hooks 兼容；保留，优先复用/上游化 |
| 0067 | K | 其它适配面 | +154 / -1 | 技能/代理内部；内容型可逐步上游，不整批搬桥 |
| 0068 | C | 其它适配面 | +1 / -1 | 测试/格式维护；确认上游已不需后优先删除 |
| 0069 | K | goose 状态机内部 | +224 / -18 | 技能/代理内部；内容型可逐步上游，不整批搬桥 |
| 0070 | K | 其它适配面 | +80 / -0 | 技能/代理内部；内容型可逐步上游，不整批搬桥 |
| 0071 | K | 其它适配面 | +98 / -2 | 技能/代理内部；内容型可逐步上游，不整批搬桥 |
| 0072 | D | 其它适配面 | +91 / -37 | 可提上游（D，hook 退出码/纯文本上下文）；接受前保留 |
| 0073 | P | 其它适配面 | +79 / -0 | ACP/会话/界面协议适配；保留，依赖 goose 扩展 |
| 0074 | D | oi-kit + 状态机 | +210 / -3 | 可提上游（D，hook 上下文/工具配对，触 oi-kit）；接受前保留 |
| 0075 | P | 其它适配面 | +96 / -3 | ACP/会话/界面协议适配；保留，依赖 goose 扩展 |
| 0076 | A | 其它适配面 | +211 / -7 | 桥层候选（命令策略加固）；按 ADR0008 先评估外移等价性，不先删保护 |
| 0077 | S | oi-kit 内部 | +10 / -1 | 进程内 MCP env 优先级清理；必须保留，上游 oi-kit 修复后评估移除 |
<!-- PATCH-WEIGHT-TABLE:END -->

### B3 第一批候选清单（2026-12-24）

- **优先核实可删除（C 类测试/格式维护，6 个）**：0025、0044、0045、0046、0055、0068。逐项在当前固定 tag `v1.64.0` 与验证过的构建上确认上游是否已吸收；必须重建/全量补丁测试通过才可删，否则保留。
- **先原型后收窄（A 类）**：0006、0076（命令策略/审批强化）。按 ADR 0008 先证明桥层等价或更窄可接受路径，再决定是否迁移；0008 已外移（桥层在待审批未答复时保持 sidecar 连接，2026-12-25）；0034、0048 已双轨（桥层显示/转录脱敏 + 模型上下文侧保留），不删保护侧。
- **先上游后删除（D 类）**：0001、0011、0047、0072、0074。需要用户明确授权后才能开 issue/PR；上游接受并进固定版本前保留本地补丁，不先删。
- **触 `oi-kit-*` 的 11 个补丁**：0003、0007、0036、0037、0039、0042、0043、0053、0062、0074、0077。优先核实能否由上游公开修复/稳定接口替代；进程内安全修复（0042/0077 等）在等价替代前保留。
- **头部重补丁局部收窄**：0052、0009、0006、0030、0028。只允许在行为/保护等价且测试通过时收窄或上游化；不为了凑预算删除测试或削弱保护。
- **暂不动**：必须留在 goose 进程内的 hooks、技能/代理、工作流协议扩展、模型路径、安全/信任/脱敏逻辑；桥层或外部配置无法等价承接时保留。

### B3 试点结论（2026-12-24，固定 tag `v1.62.0`；升级 v1.63.0 后复核保留）

本轮逐一核读 C 类 6 个“最低风险”候选的实际改动后，判断它们目前都不是冗余补丁：

- `0025-windows-test-compat.patch`：修正 Windows 下测试路径分隔符、绝对路径样例与 CRLF 断言；直接删除会让对应 Windows 测试按原断言失败。
- `0044-rustfmt-test-assertions.patch`：格式化 `0025` 改动后的两处测试断言；删除会留下未通过 rustfmt 的测试代码。
- `0045-env-lock-tests.patch`：把全局 `GOOSE_PATH_ROOT` 修改改为 `env_lock` 保护，含 v1.63 新增 hint 测试的锁；删除会还原并行测试的环境变量竞争风险。
- `0046-logging-env-lock.patch`：为 `logging.rs` 测试设置临时根并使用 `env_lock`；删除会让日志测试落到真实配置目录并引入并行竞争。
- `0055-auto-effort-test-expectations.patch`：更新 auto-effort 行为调整后的上游测试期望；删除会让该测试按旧“空列表”断言失败。
- `0068-timeout-test-command.patch`：Windows 超时测试由 `timeout` 改为重定向 stdin 下可靠的 `ping`；删除会恢复 Windows 测试环境下的不可靠/失败风险。

结论：**本轮不删除、不迁移任何补丁，停在治理层（B1 + B2 已完成）；不宣称已达成补丁数量/行数下降。** 当前没有在固定 tag 上完成行为等价、重建 sidecar 与全量补丁测试的候选；按反哺报告“无安全可删项不硬凑”的约定，待升级到包含上游修复的 goose tag、取得上游 PR 接受，或桥层等价原型完成后，才进入下一轮真实减重。

## 能力归属与私有增量预算（2026-12-25，backend-contract / ADR 0009）

- 新增 `0078-deep-contract-handshake.patch`（acp-extensions）：`initialize` 握手在 `agentCapabilities._meta.siduo.deepContract` 声明契约版本 `1.0.0` 与 7 个深度能力 ID；与 `ui/src/backendContract.json`、`patches/goose/capability-map.json` 由 `scripts/check-backend-contract.mjs` 校验一致。
- 机器可读归属表：`patches/goose/capability-map.json`，覆盖当前全部 **51 个**补丁文件；`scripts/check-patch-weight.ps1` 校验：每个补丁必须且只能登记一个 `capabilityId`（属于 `ui/src/backendContract.json` 的 deep 清单）或一个维护类别，`upstreamStatus` ∈ {not-submitted, submitted, accepted, merged}；未归属即失败。
- **私有进程内（计入补丁预算）**：37 个 / +15,003 / −983
  - 注：以下名单中合并后的文件以文件名列出（如 `0013-claude-hooks-core`），其包含的原子子补丁编号见文末「按子系统合并治理」。
  - `workspace-trust`：0052
  - `command-policy`：0006、0076
  - `secret-hygiene`：5 个（0034、`0041-secret-env-scrub`、0048、0051、0077）
  - `claude-hooks`：8 个（0009、`0013-claude-hooks-core`、`0026-claude-hooks-compat-fixes`、`0030-claude-hooks-plugins`、0063、0066、0072、0074）
  - `skill-agent-semantics`：7 个（0053、`0057-skill-semantics`、0065、0067、0069、0070、0071）
  - `acp-extensions`：9 个（0002、0012、0029、0037、0039、0047、0073、0075、0078）
  - `model-reliability`：5 个（0003、0004、0007、0049、0050）
- **维护类别（不计入预算）**：`test-format` 6 个（0025、0044、0045、0046、0055、0068）；`upstream-candidate` 8 个（0001、0010、0011、0033、0035、0036、0038、0043）；`bridge-candidate` 0 个（0008 已外移）。
- 预算基线（2026-12-25 更新，`scripts/patch-weight-baseline.json`）：全部 51 个 / +15,264 / −1,062；私有进程内 37 个 / +15,003 / −983；触达层（按补丁文件数）oi-kit 11、state_machine 14、并集 21 = 41.2%。v0.6 前 ≥30%、v0.8 前 ≥50% 的减负目标按“私有进程内增量”考核，测试/格式与上游候选单独记账，不得通过删除测试或降低安全边界达成。

### 外移 0040 与 0005（2026-12-25）

- **0040-authenticated-ready-endpoint → 删除**：去掉 goose 的 `/ready` 端点；司舵就绪探测改走 goose 上游已有的鉴权路由 `GET /mcp-app-proxy?secret=<token>`（错误 token 返回 401；200 且页面含 `MCP App Sandbox` 才算就绪）。改动：`apps/desktop/src-tauri/src/goose.rs`、`ui/scripts/sidecar-contract.mjs`、`scripts/skill-trigger-eval.mjs`；上游 goose 不需任何改动。
- **0005-acp-tauri-origin → 删除**：不再放宽 goose 的默认 Origin 策略；司舵桥在把 WebView 的握手转发给内置 sidecar 时，由 `apps/desktop/src-tauri/src/acp_bridge/ws_protocol.rs::rewrite_head` 丢弃客户端 `Origin` 头——桥本身就是本机回环客户端，goose 只看到非浏览器连接。其余外部后端与直连路径的 Origin 校验不受影响。
- **效果**：补丁 78 → 76；私有进程内 63 → 61；新增行 15,543 → 15,503（私有 15,227 → 15,187，−40 行）；基线已同步。属于「先外移」第一批，不宣称已达成 −30% 预算。

### 上游吸收核查与对接草案（2026-12-25）

- **上游没有吸收我方任何能力**：在 `v1.64.0` 与 `main` 上检索 `read_section`、`toolCallLabelLanguage`、`truncate_last_user`、`GOOSE_DISABLE_GLOBAL_SKILLS`、`deepContract`、`include_shadowed`、`POWERSHELL_UTF8_PRELUDE`、`chcp 65001`、`windows_command_line`，全部 0 命中。**当前没有任何补丁可以因“上游已吸收”而删除。**
- **升级成本已量化**：`scripts/check-patch-compat.ps1 -Tag v1.64.0 -All` 实测 **36/76 可应用、40 个失败**。失败里 23 个是 hooks 兼容层（`tool_hooks.rs`/`session_hooks.rs`/`services.rs`/`hooks/mod.rs`/`ops_stop_hook.rs`），其余 17 个分散在 `summon.rs`、`oi-kit-agent/mcp/stdio.rs`、`skills/mod.rs`、`acp/server.rs` 等。EFS/rename 回退簇（0010/0033/0035/0036/0038）与 0078 在 v1.64.0 上均可应用。
- **0040 的外移在上游侧同样成立**：`v1.64.0` 的 `acp/mcp_app_proxy.rs:388` 仍提供 `/mcp-app-proxy` 路由并以 `token_matches` 校验 `?secret=`，模板仍含 `MCP App Sandbox`。
- **机器可读链接**：`patches/goose/capability-map.json` 新增可选字段 `upstreamIssue`（格式 `owner/repo#number`，由 `scripts/check-backend-contract.mjs` 校验；标记为 accepted/merged 的条目必须填）。当前已填 4 条：0006、0076 → `aaif-goose/goose#11399`；0008 → `aaif-goose/goose#11684`；0047 → `aaif-goose/goose#14464`。
- **三份材料已发布（2026-12-25，获 owner 批准后）**：`docs/goose/backport-candidates/0006-0076-command-policy.md` → #11399 评论；`0008-pending-approval-replay.md` → #11684 评论；`efs-rename-fallback-cluster.md` → 新 issue [aaif-goose/goose#14534](https://github.com/aaif-goose/goose/issues/14534)。文档内“上游提案草案”标题已改为“已发布的上游评论 / issue”。`docs/goose/upstream-triage.md` 基线同步到 v1.63.0 / 76 个补丁并补入上游 issue 列；`capability-map.json` 中 0010/0033/0036/0038 记 `upstreamStatus: submitted`、`upstreamIssue: aaif-goose/goose#14534`，0006/0076/0008 保持 `not-submitted`（只发了评论，未提交补丁），其 `upstreamNote` 记录评论链接。


### 外移内容型内置技能（0054/0056/0058/0059/0064，2026-12-25）

- **删除了 5 个内容补丁**：`0054-builtin-skill-pack`、`0056-methodology-skills`、`0058-sdd-ledger-skill`、`0059-plan-sdd-reference`、`0064-companion-skill`。它们只是往 `crates/goose/src/skills/builtins/` 写 7 个 Markdown 技能，不含逻辑。
- **新投放方式**：司舵自持技能内容放在 `apps/desktop/src-tauri/skills/*.md`（Rust `skill_pack.rs` 用 `include_str!` 内嵌）；`goose::prepare_goose_home` 把它们写入 `<goose 配置目录>/skills/<name>/SKILL.md` —— 这是 goose 既有的全局技能根（`Paths::config_dir()/skills`），无需任何补丁。技能探测环境会设 `GOOSE_DISABLE_GLOBAL_SKILLS=1`，因此 `skill_probe::prepare_probe` 另外把 7 个技能写进探测工作区的 `.agents/skills`（跳过与草稿同名的目录）。
- **托管规则**：`skills/.siduo-manifest.json` 记录上次写入的 sha256；文件缺失 → 写入；文件与上次写入一致 → 随新版本更新；文件被用户改过或不是司舵写的 → 不覆盖。
- **语义变化**：7 个技能在 UI 里从「内置」层变为「全局」层（可编辑、可删除）；`~\.agents/skills` 的同名用户技能仍可覆盖它们；`~/.claude/skills` / `~/.config/agents/skills` 的同名技能则会被随包技能覆盖（此前内置层最低、用户技能胜出）。规格已同步：[skill-layers PRODUCT](../../docs/specs/skill-layers/PRODUCT.md)「修订（2026-12-25）」。
- **效果**：补丁 76 → 71；私有进程内 61 → 56；私有新增行 15,187 → 15,061（−126）。基线已同步。


### 外移 0008 断线待审批（2026-12-25）

- **删除了 `0008-pending-approval-replay.patch`**（+55 / −9，1 个文件 `acp/server.rs`）。原补丁把「客户端断开导致审批请求发送失败」从 `Permission::Cancel` 改为保留待审批，等 `session/load` 重放。
- **新做法（桥层）**：`apps/desktop/src-tauri/src/acp_bridge.rs` 的 `relay_sidecar` 记录服务端发来的 `session/request_permission` 请求 id（`ws_protocol.rs::note_server_permission_request`）与客户端应答（`note_client_permission_answer`）。当客户端断开而仍有未应答的审批时：
  - 不向 sidecar 发送 FIN、不透传客户端的 Close 帧（`pump_ws_client_frames` 的 `defer_client_close`）；
  - `to_client` 进入「读空」模式继续消费 sidecar 帧（`relay_server_frames` 的 `linger`）；
  - 关闭空闲 watchdog 对本连接的回收（避免 90s 心跳超时把连接掐掉），最多保持 `SIDECAR_LINGER_TIMEOUT`（600s），或在 `bridge_stop`（后端停止）时立刻关闭；
  - 宽限期内重连的 UI 在新连接上 `initialize` + `session/load`，goose 上游既有的 `resend_pending_tool_permissions` 重发待审批；用户作答后原会话继续。宽限期满仍无人应答 → 关闭连接 → goose 按上游行为 `Permission::Cancel`。
- **行为变化**：断线不再立刻把待审批判为取消；宽限期 600s 内可重连重放。相应规格已改：`docs/specs/attention-queue/PRODUCT.md` 的 «假设» 与 AC-004。
- **连带修订**：`0013-claude-hooks-core.patch` 内原 0019 的 `server.rs` hunk 上下文原先基于 0008 改过的代码，已按无 0008 的上游代码重算 context 与 hunk 计数（补丁内容仍是「审批时发 Notification hook」）。`capability-map.json` 删除 0008 条目（登记 70 个补丁，维护类别 bridge-candidate 归零）。
- **效果**：补丁 71 → 70；全部新增行 15,377 → 15,322（−55），删除行 1,129 → 1,120（−9）；私有进程内 56 个 / +15,061 / −1,041 不变（0008 原属维护类别 bridge-candidate，不计入私有预算）。
- **测试**：`acp_bridge.rs` 新增 2 个单测——有未应答审批时客户端 Close/断开后 sidecar 连接保持打开、且 Close 帧不透传（700ms 断言 + `bridge_stop` 后关闭）；无待审批时客户端断开照旧立即关闭。
- **2026-12-26 真实模型 e2e 复核（未通过）**：新增 ignored 测试 `real_model_pending_permission_survives_bridge_reconnect` 用 `siduo-deepseek/deepseek-flash` 触发真实 shell 审批；旧连接断开后重连 `initialize + session/load` 收到回放与 load 响应，但**收不到 `session/request_permission`**。根因：桥 linger 保持旧 sidecar 连接 → 旧 prompt run 仍在共享 `services.runtime.runs`；`handle_load_session` 在 `already_running` 时跳过 `start_resumed_state_machine_turn`（`resend_pending_tool_permissions` 唯一调用点）。当前仅 socket 级保持/取消行为成立，**外移未闭环**；见 `docs/evaluation/real-model-0008-reconnect-2026-12-26.md`。

### 按子系统合并治理（2026-12-25）

为达成「减补丁数而不动安全边界」，把**连续且同能力归属**的 19 个私有补丁合并为 5 个文件（只合并私有进程内补丁；维护类别与可能上游化的候选保持独立）：

| 合并后文件 | 原补丁（按应用顺序） | 个数 | 能力 |
|---|---|---|---|
| `0013-claude-hooks-core.patch` | 0013-mcp-tool-lifecycle、0014-prompt-hooks、0015-agent-hooks、0016-windows-hook-paths、0017-hook-status-messages、0018-precompact-subagent-stop、0019-notification-session-end、0020-hook-shell-field、0021-hook-compat-batch、0022-hook-specific-output-timeouts、0023-hook-matcher-contexts、0024-hook-async-block-feedback | 12 | claude-hooks |
| `0026-claude-hooks-compat-fixes.patch` | 0026-hook-compat-fixes、0027-frontmatter-hooks、0028-hook-lifecycle-fixes | 3 | claude-hooks |
| `0030-claude-hooks-plugins.patch` | 0030-claude-plugin-hooks、0031-claude-plugin-project-enable、0032-claude-plugin-security-cache | 3 | claude-hooks |
| `0041-secret-env-scrub.patch` | 0041-shell-secret-env-scrub、0042-mcp-secret-env-scrub | 2 | secret-hygiene |
| `0057-skill-semantics.patch` | 0057-read-section-tool、0060-skill-tool-and-model-overrides、0061-agent-frontmatter-execution、0062-skill-context-fork | 4 | skill-agent-semantics |

- **做法**：在纯净 v1.63.0 上按原顺序依次应用组内补丁，取该组的合并 diff 作为新补丁；因为合并后的文件状态与原逐补丁应用后的状态一致，后续补丁上下文不变。旧成员 `*.patch` 已删除，新文件以首补丁编号命名，排序位置不变。
- **效果**：补丁文件 70 → **51**（−27.1%）；私有进程内 56 → **37**（−33.9%）；私有新增行 15,061 → **15,003**（−58）、删除行 1,041 → **983**（−58，合并消除了中间态重复行）；全部新增行 15,322 → 15,264、删除行 1,120 → 1,062。行为不变（合并后最终树与合并前逐补丁应用结果一致）。
- **代价**：单个合并文件较大（如 hooks core 约 104 KB），若上游按子特性部分吸收，需要从合并文件里拆回；由于组内成员同属一个能力、预计同进同退，拆回成本可接受。
- **台账**：`capability-map.json` 已删除 19 个旧键、新增 5 个新键；`scripts/patch-weight-baseline.json`、`patches/goose/README.md` 的「补丁一览」与 `docs/goose/upstream-triage.md` 的对应行已合并（README 仍保留原子特性小节编号便于阅读）；`docs/goose/upstream-triage.md` 里 0016（Windows hook 路径）原为「通用」，随 0013 组并入后该行分类按组首记为灰色，其通用性说明见 README。

### 升级到 v1.64.0（2026-12-26）

- 基线由 v1.63.0（`b36eb94`）升至 v1.64.0（`360f14ee`）。按原顺序对 51 个补丁预检：29 个直接通过、22 个冲突；逐簇适配后 52/52 顺序应用通过。
- 重生成的 11 个补丁：0001-windows-utf8-shell、0007-provider-reliability、0009-claude-settings-hooks、0013-claude-hooks-core、0026-claude-hooks-compat-fixes、0037-tool-outcome-meta、0041-secret-env-scrub、0047-session-fork-branch、0057-skill-semantics、0074-hook-context-tool-pairing、0077-mcp-env-user-declared。适配点集中在 v1.64 的 hooks/session_hooks 的 executor 与上下文结构、ACP conversion 的 mcpApp/outcome meta、skills/summon 的主体、MCP stdio 的 `make_command` 闭包、`for_session` 工厂等。
- 新增 `0079-v164-build-fixes.patch`：① 补 v1.64 新增的 `catalog_provider_config` 里 `DeclarativeProviderConfig` 的 3 个 retry 字段初始化（0007 的 retry 字段在 v1.64 新调用点漏配）；② `emit_post_tool_use` 只在 `Ok(tool_result)` 时写 `tool_output`，`Err` 失败调用保持 `tool_output` 为空、只写 `error`（v1.64 新增的 `post_tool_use_failure_carries_the_error_of_a_failed_call` 测试）。
- 0079 并回/上游化评估（2026-12-26）：`declarative.rs` 的 3 个 retry 字段初始化依赖我方 0007，不能单独提上游；`tool_hooks.rs` 的失败调用 `tool_output` 语义是按 v1.64 新增测试的独立修复，可单列评估上游化。暂不并回 0007（两者语义不同、合并会降低上游化可行性），0079 保持独立补丁。
- 10 个 CRLF 补丁统一改为 LF（LF 检出上的 `git apply` 兼容性）。
- 重量基线更新：52 个补丁、+15,286 / -1,078；`scripts/patch-weight-baseline.json`、`patches/goose/capability-map.json`（0079 → model-reliability）同步；重量门禁 `-FailOnRegression` 通过。
- 重建 sidecar：`scripts/build-goose.ps1` exit 0，`siduo-engine-x86_64-pc-windows-msvc.exe --version` = 1.64.0。

- 自动验证（2026-12-26）：scripts/check-patch-compat.ps1 -Pinned -RepoUrl G:/Siduo/.build/goose → 52/52（tag v1.64.0）；	est-goose-patches.ps1 -Full 的目标套件全部通过（hooks_lifecycle 的 45 项、tool/skill/command-policy/permission 等）；全量 goose lib：2317 passed / 2 failed / 81 filtered，2 个失败为 compaction_lifecycle::an_attachment_only_prompt_is_replayed_after_compaction_in_a_tool_loop 与 proactive_and_manual_compaction_continue_with_replaced_usage（Network error），已在干净 v1.64.0 上复现同样失败，属上游基线问题，非补丁引入。
- 全量 `scripts/presubmit.ps1 -GooseRepoUrl G:/Siduo/.build/goose`（2026-12-26）通过 exit=0（25 步）：司舵 Rust 944 passed / 0 failed / 7 ignored，UI 253 文件 2134 passed，e2e 54 passed，patch compatibility 52/52 @ v1.64.0。

## 2026-12-26 命令策略安全对齐（0076 重生成）

对齐上游 #11399 的安全方向（规格 `docs/specs/command-policy/PRODUCT.md` FR-008/FR-009/FR-014/FR-015 与 TECH 已先修订）：

- **fail-closed**：规则文件（用户级 `command_rules.yaml`、项目级、学习规则文件）存在但无法读取/超过 64 KiB/YAML 解析失败时，`CommandPolicyManager::evaluate` 返回 `Forbidden`（`policy-load-error`），阻断 shell；单条未知决策/空前缀仍逐条跳过；文件缺失视为无规则。
- **每会话固定快照**：用户规则与各工作区项目规则首次求值后缓存，会话内修改不生效；新会话/重连重新加载。
- **学习规则独立文件**：`append_learned_rule` 改为读写 `<config>/command_rules_learned.yaml`（加锁、原子替换、EFS copy 回退），每次求值实时读取；不再写入人类规则文件；旧 `command_rules.yaml` 的 `learned` 列表仍兼容读取。
- **补丁生成**：重新生成 `0076-command-policy-hardening.patch`（`command_policy.rs` 保持原加固，`command_policy_manager.rs` 含上述改动 + 新增/更新单测）；补丁数仍 52；重量基线更新为 +15,540 / -1,138（私有进程内 +15,279 / -1,059）。
- **构建脚本**：20 个 CRLF 检出的补丁工作树文件统一为 LF（Git 索引不变）；`scripts/build-goose.ps1` 的 `git apply --check/apply` 增加 `--ignore-whitespace`，避免 repo `core.autocrlf=true` 检出 CRLF 时与 LF 的 goose 克隆不匹配。

## 2026-12-26 重连待审批路由修复（0080）

- 真实模型 e2e 暴露 0008 外移未闭环：桥 linger 保持旧 sidecar 连接使旧 run 仍在 `services.runtime.runs`，新连接 `session/load` 在 `already_running` 时跳过重发待审批。
- 新增 `0080-pending-approval-reconnect-routing.patch`（capabilityId `acp-extensions`，+53 / -5）：
  - `acp/server.rs`：进程级 session→最新 `ConnectionTo<Client>` 映射（`remember_session_client`）；`prepare_acp_session` 激活会话时更新；`forward_agent_stream` 每次事件循环取最新连接；`on_prompt` 结束时的 active-run 更新与 usage 也发给最新连接。
  - `acp/server/load_session.rs`：`awaiting_confirmation && already_running` 时不再跳过——对旧 run 的 cancel token 调 `resend_pending_tool_permissions`，在新连接重发待审批；旧 run 不取消、响应由共享 `submit_tool_confirmation` 解决，后续事件经最新连接下发。
  - 初版尝试「取消旧 run 再 resume」失败：取消会把待确认写成 toolResponse，pending 变空（未采用）。
- 验收：真实模型 e2e `real_model_pending_permission_survives_bridge_reconnect` 由 131s 失败变为 14.3s 通过（重连后收到 replay、重发 `session/request_permission`、session/load 响应、应答后收到含 `REAL_E2E_OK` 的 session/update）。补丁数 52→53（+1），+15,540/-1,138 → +15,593/-1,143。

## 2026-12-28 批次 13（E1 第一刀：证据分类收口 + 深度契约握手下沉桥层）

- **删除 `0078-deep-contract-handshake.patch`**（+50，原 acp-extensions）：深度契约握手改由司舵 ACP 桥注入——`payload_policy.rs` 在转发内置 sidecar 的 `initialize` 响应时，按 `ui/src/backendContract.json`（`include_str!` 单一来源）写入 `agentCapabilities._meta.siduo.deepContract = {version, capabilities}` 并保留既有 `_meta`；外部后端（stdio/远程/直连）不注入。`scripts/check-backend-contract.mjs` 改为校验桥注入来源与清单一致。
- **能力归属修正**：`0035-command-rule-save-fallback.patch`（+10）→ `command-policy`（依赖 0006 引入的私有文件，上游无该文件，不能单独上游）；`0043-windows-image-path-detection.patch`（+39）→ `model-reliability`（上游 #13003 为他方讨论、我方未提交，不能记 submitted）。两项移出维护类 `upstream-candidate` 后 capability 校验错误清零。
- **上游候选重新归类**：`0002-acp-diff-output`（#14541）、`0003-tool-argument-repair`（#14542）、`0070-project-source-containment`（#14557）均已有我方提交的上游 issue（见 `docs/goose/upstream-triage.md`），由 capabilityId 改为 `maintenance: upstream-candidate`、`upstreamStatus: submitted`；不计私有进程内能力预算（代码仍保留直到上游吸收）。
- **实测重量**（`check-patch-weight.ps1 -Json`）：52 个补丁 / +15,543 / −1,143；私有进程内 37 个 / +15,031 / −1,022；触达层 oi-kit 12、state_machine 15、both 5、并集 22；capabilityErrors 0。
- **预算差距（如实保留，门禁仍 FAIL）**：v0.6 目标私有 ≤27 个 / ≤10,732 行；当前 37 个（较 39 基线下 5.13%）/ 15,031 行（较 15,332 基线下 1.96%）。剩余主要体量：hooks 兼容簇（0009/0013/0026/0030/0063/0066/0072/0074）、workspace-trust（0052）、command-policy（0006/0076）、skill-agent-semantics 簇与 acp-extensions 簇；需要后续的迁桥/上游化/删除被取代补丁继续推进，未回写冻结基线（`$FrozenBudget` 仍为 2026-12-24：39 / 15,332）。
- 文档同步：`scripts/patch-weight-baseline.json`（2026-12-28：52/+15,543/−1,143；私有 37/+15,031/−1,022）、`docs/adr/0009-backend-contract-layers.md`、`patches/goose/README.md`（删除 0078 行）、`docs/goose/upstream-triage.md`、`docs/specs/backend-contract/{PRODUCT,TECH}.md`（FR-020/AC-024，SC-001 52/52）。

## 2026-12-29 批次 15（E1 收口：按子系统合并 + 预算口径对齐 ADR）

- 合并方式：在不改变最终树的前提下，仅对相邻空档内同能力补丁按子系统合并（原 52 补丁按顺序逐补丁重放为提交以提供 3-way 基底，合并后逐字节校验 tree hash 一致；新栈 42/42 按序 git apply 干净应用）：
  - `0004-model-reliability-bundle.patch` ← 0004 + 0007
  - `0026-claude-hooks-bundle.patch` ← 0026 + 0030
  - `0048-secret-hygiene-bundle.patch` ← 0048 + 0051
  - `0049-model-reliability-bundle.patch` ← 0049 + 0050
  - `0057-skill-agent-semantics-bundle.patch` ← 0057 + 0065 + 0067
  - `0063-claude-hooks-bundle.patch` ← 0063 + 0066
  - `0072-claude-hooks-bundle.patch` ← 0072 + 0074
  - `0073-acp-extensions-bundle.patch` ← 0073 + 0075 + 0080
  - 删除被并入的旧成员文件：0007、0030、0050、0051、0065、0066、0067、0074、0075、0080；`capability-map.json` 同步为 42 个条目（bundle 记录成员）。
- 实测重量（`check-patch-weight.ps1 -Json`）：42 个补丁 / +15,526 / −1,126；私有进程内 27 个 / +15,014 / −1,005；oi-kit 12、state_machine 14、both 6、并集 20；capabilityErrors 0。
- 预算口径：按 ADR 0008 §3 / ADR 0009 决策 4 / SC-003 的「补丁数或新增行数」任一维度达到阶段目标即通过（两项均不足方失败，未达标维度在 `budgetShortfalls` / `budget note` 如实记录）。当前私有补丁 27 个（较冻结基线 39 降 30.77%，≤27 阈值）满足补丁数维度；私有新增行 15,014（降 2.07%，阈值 ≤10,732）仍不足并保留记录。`-FailOnRegression -EnforceBudget` 通过。
- 基线刷新：`scripts/patch-weight-baseline.json` 2026-12-29（42/+15,526/−1,126；私有 27/+15,014/−1,005；internalPatchFiles 20 项新名）；冻结预算常量 `$FrozenBudget`（2026-12-24：私有 39 / 15,332）不变。

## 2026-12-30 内置 goose 后端审计修复（P0/P1）

- **P0 命令策略 panic**：`command_policy.rs::structural_prompt` 对 `git` 命令的每个参数做 `token[..2]` 切片，含中文等非 ASCII 参数时 panic；lean 构建 `panic = "abort"` 会终止整个 sidecar。改为字节安全比较，并补非 ASCII 参数回归测试。
- **P1 hook/git 子进程密钥环境**：hook 命令与 subagent worktree 的 git 子进程此前继承 sidecar 环境（含 `SIDUO_SECRET_BROKER_TOKEN`、`SIDUO_SECRET_BROKER_URL`、`GOOSE_SERVER__SECRET_KEY`），可经 broker 读取 provider Key。0041 抽出共享 `secret_env_names_to_scrub` / `scrub_secret_environment`，0072 的 hook spawn 与 0057 的 git spawn 统一调用。
- **P1 旧会话信任迁移**：0052 的 schema v19 迁移默认 `workspace_trusted DEFAULT 1` 使历史会话成为无限制信任；改为 `DEFAULT 0`，加载时若信任根为空则按当前 `workspace-trust.json` 重新解析（未配置注册表时仍按独立 goose 行为放行）。
- **P1 命令策略绕过/误伤**：结构化检查覆盖复合命令各段与 git 子命令选项集合；prompt/forbidden 仅匹配命令位置（包装器后仍匹配）；解析失败 fail-closed；选项大小写敏感（Windows `git -C` 不再误报）。
- **补丁**：仍为 42 个（改 0041/0052/0057/0072/0076，不新增补丁数）；重量基线刷新为 42 / +16,012 / −1,131，私有进程内 27 / +15,500 / −1,010（`scripts/patch-weight-baseline.json` + `check-patch-weight.test.mjs` 期望同步；预算仍由补丁数维度满足，新增行维度缺口记录在案）。

## 2026-12-30 内置 goose 后端审计 P2 修复

- **会话级规则快照**：`CommandPolicyManager` 由进程级单一快照改为按会话 ID 保存（`evaluate_in_session`）；`PermissionInspector` 传 session id，会话加载/重连（`prepare_session_for_activation`）经 `forget_command_policy_session` 丢弃快照后重新加载，符合 FR-014。
- **子进程 APPDATA 还原**：sidecar 仍以 `APPDATA=goose-home` 定位配置，但宿主把真实 `APPDATA` 写入 `SIDUO_ORIGINAL_APPDATA`；shell/hook/subagent worktree git/MCP stdio 的共同子进程环境入口把 `APPDATA` 还原为用户目录并移除该变量（MCP 条目显式声明 `APPDATA` 时保留用户值）。
- **脱敏规则热更新**：goose 内自定义 `redaction.yaml` 规则由 `OnceLock` 改为按 (len, mtime) 刷新的缓存，与 Host 侧保持一致。
- **broker 密钥纳入脱敏集**：`broker_secret` 成功取回密钥值时登记到运行时脱敏集合（`register_secret_value`），工具输出脱敏覆盖不在环境变量中的 provider Key。
- **测试门禁**：`scripts/test-goose-patches.ps1` 删除已失效的 `test_agent_capabilities_advertise_siduo_deep_contract` 与 `acp::transport::tests` 步骤，`#[cfg(unix)]` 的 exit-zero hook 测试仅在非 Windows 运行；每个过滤套件必须至少运行 1 条测试（0 条匹配即失败）。

- **2026-12-30 补充：provider 与其余子进程环境收口**：`crates/oi-kit-agent/src/subprocess.rs::configure_subprocess` 统一还原 `APPDATA` 并移除 `SIDUO_SECRET_*` / `GOOSE_SERVER__SECRET_KEY`（显式 env 优先；provider API Key 环境变量保留给 provider CLI 认证）；`azureauth`、`cursor_agent` 认证探测、`retry.rs` 成功检查 shell、`posthog.rs` Windows 探测与 `git_command` 全部接入同一策略。补丁仍为 42 个；重量基线刷新为 42 / +16,389 / −1,146（私有进程内 27 / +15,877 / −1,025）。

## 2026-12-30 审计 P2 建议收口：子进程环境统一与工作区信任入口统一

- **第 3 条剩余收口**：`oi-kit-agent::subprocess` 成为唯一子进程环境策略模块，提供 `apply_siduo_child_environment(_std)`（provider/ACP：还原 `APPDATA` + 移除 Siduo 私有密钥，保留 provider API Key）与 `apply_siduo_tool_environment(_std)`（tool 类：额外移除 `SIDUO_SECRET_ENV_NAMES` 全部名字）；显式 env 优先作为统一语义，0077 的 MCP 声明优先改为直接调用该 helper（删除独立清理循环）。`shell.rs` 删除本地实现，shell/hook/worktree/retry/posthog/flatpak 探测/`sh_available`/`git_command`/provider 全部走共享策略。
- **第 4 条剩余收口**：`TrustSnapshot::revalidated_on_load` 在会话加载时复核实时注册表（撤销立即降级并打标，`prepare_session_for_activation` 持久化；授予不升格）；新增 `SessionUpdateBuilder::working_dir_with_trust` 统一「切换工作目录 + 重新解析快照」，用于 `prepare_session_for_activation`、`fork_session` 与 `on_update_working_dir`。规格 `docs/specs/workspace-trust/{PRODUCT,TECH}.md` 同步撤销语义。

## 2027-01-01 `0052` 瘦身（workspace-trust 判定来源去重）

背景：补丁预算只达标了「补丁数 / 私有进程内补丁数」维度，新增行维度距 v0.6 阈值仍差约 3,100 行，`0052` 是单补丁新增行最多的一块（+2,460 / −271）。台账既有结论「`0052` 必须保留（进程内信任过滤），不迁桥降保护」不变，本轮只做**判定来源去重**：宿主注册表是唯一真源，进程内只保留「按宿主快照过滤 hints/技能/hooks/插件/MCP/agents/recipes/checks」这个缝隙。

**先做的量化（决定这一刀能切多深）**：按 `#[cfg(test)] mod tests` 边界统计 `0052` 的构成——新增 2,460 行里 **1,292 行是测试**，另有 66 行在 `crates/goose/tests/acp_fork_session_test.rs`，生产代码只有 **1,102 行**。也就是说，即使把 `0052` 的生产代码全部删掉（不可能，那等于删掉过滤），上限也只有 1,102 行，**3,100 行的缺口无法由 `0052` 单独补齐**。本轮按实际可删的重复判定面做完，差距如实记录。

### 函数级可删清单（删前逐项核对：职责由谁承担）

| 项 | 函数 / 结构 | 预估行数 | 实测（净） | 删掉后由谁承担同一职责 |
|---|---|---|---|---|
| D1 | `workspace_trust::is_trusted` | 4 | −5 | 无人需要：全树 0 个调用方（`git grep workspace_trust::is_trusted` 只命中定义）。同一职责由 `TrustSnapshot::for_dir(dir).trusted` 与宿主 `workspace_trust::is_trusted` 承担 |
| D2 | `workspace_trust::matching_root` | 9 | −14（含 D1 的文档与空行合并计） | 无人需要：全树 0 个调用方。同一职责由宿主 `workspace_trust::matching_root`（有 `matching_root_prefers_longest_trusted_prefix` 用例）承担 |
| D3 | `workspace_trust::RegistryCache` + `static CACHE` + `read_cached` | 28 | −27 | 宿主：宿主每次判定都读一次注册表，没有第二份新鲜度状态。删后侧车每次解析直接 `parse_registry`，撤销只会更早生效 |
| D4 | `hooks::unrestricted_snapshot()` + `skills::unrestricted_snapshot()` | 16 | −16 | `TrustSnapshot::unrestricted()`（`workspace_trust.rs` 已提供且语义相同）；8 个调用点改为直接调用 |
| D5 | `plugins::{discovery,mcp_servers,mod}`、`slash_commands::skill_slash_command` 包装里的手写 `TrustSnapshot { trusted: true, root: None }` 字面量 | 12（4×3 行 → 4×0） | −12 | 同上，`TrustSnapshot::unrestricted()`；消除「无条件信任」的第二个定义点 |
| D6 | `sources::list_agent_sources` 里 `if snapshot.trusted { list_agent_dirs(..) } else { list_agent_dirs_with_snapshot(..) }` 重复分支（连同只被这条分支使用的 `list_agent_dirs`） | 4 | −14 | `list_agent_dirs_with_snapshot` 单条路径（`list_agent_dirs` 本身就是它的 `unrestricted()` 包装，trusted 时两者等价，`trusted_includes_project_agent_dirs` 用例锁定） |
| D7 | `hints::load_hint_files` 里的手写 `TrustSnapshot { trusted: true, root: None }` | 4 | −4 | `TrustSnapshot::unrestricted()` |
| D8 | `acp::server` 测试模块的 `unrestricted_trust()` | 6 | −7 | `TrustSnapshot::unrestricted()`（仅测试辅助，行为相同） |
| D9 | （新增项，非删除）把信任用例的注册表钉改成线程本地 `#[cfg(test)] registry_pin` | 0 | +38 | 无：它修的是既有测试竞态（见「执行结果」），不改生产语义；`registry_path()` 在生产构建里不编译这段 |

合计：D1–D8 净删 105 行，D9 加回 38 行，`0052` 净 −67 行。

**不入清单（评估后判定不能删，理由随项记录）**：

- `parse_registry` / `matching_entry` / `normalize_key` / `strip_verbatim_prefix` / `TrustSnapshot::for_dir` / `allows`：这是 NFR-005 说的「缝隙」本体。宿主无法把最长匹配预展开成有限列表（要覆盖任意子目录，且「显式子条目覆盖父条目」双向成立），改成宿主经 ACP `_meta` 注入会新增一条「可从连接改变信任」的输入通道，属于放宽。
- `TrustSnapshot::revalidated_on_load` 与会话内的 `workspace_trusted` / `workspace_trust_root` 列：这是「快照在创建时确定、加载时只降级不升格」（FR-004 / AC-004）的实现。删掉会让会话中授予立即生效，属于放宽。
- 各加载器的 `*_with_snapshot` 与为无会话调用方保留的包装（`discover_skills`、`list_installed_skills`、`list_local_recipes`、`load_hint_files`、`list_sources` 等）：包装的 `unrestricted()` 语义是上游独立运行时的行为（NFR-002），CLI 与上游测试在用。
- `crates/goose/src/workspace_trust.rs` 的测试：它们是 AC-005/AC-006/AC-007 的侧车侧证据（最长匹配、未信任子条目、BOM、损坏/未知版本），不因去重删除或放宽。

### 执行结果（`check-patch-weight.ps1` 实测）

- `0052` 本体：**+2,460 / −271 → +2,393 / −272**（新增行 −67、删除行 +1）。其中「重复判定面」本身删掉 **105 行**（+2,460 → +2,355），另 **+38 行**用于修掉一个既有测试竞态（见下条），两者相抵为 −67。
- 按文件的新增行变化：`sources.rs` 176 → 163（−13，另删除行 10 → 11）、`hooks/mod.rs` 372 → 363（−9）、`skills/mod.rs` 209 → 200（−9）、`plugins/discovery.rs` 101 → 94（−7）、`plugins/mod.rs` 17 → 10（−7）、`acp/server.rs` 24 → 17（−7，测试辅助）、`plugins/mcp_servers.rs` 52 → 46（−6）、`slash_commands/skill_slash_command.rs` 54 → 48（−6）、`hints/load_hints.rs` 174 → 171（−3）、`session_manager.rs` 350 → 347（−3）、`workspace_trust.rs` 366 → 369（去重 −35，测试竞态钉 +38，净 +3）。逐项合计 −67，与实测一致。
- 全部补丁：**40 个 / +14,396 / −1,073 → 40 个 / +14,327 / −1,074**；私有进程内：**25 个 / +13,884 / −952 → 25 个 / +13,815 / −953**；`internalUnion` 19 不变；top5 9,545（66.6%）。
- 预算：补丁数维度 25/39（降 35.9%，≤27）通过；新增行维度 13,815（较冻结基线 15,332 降 9.89%，阈值 ≤10,732）**仍差 3,083 行**（本批 −69）。`-FailOnRegression -EnforceBudget -EnforcePolicy` 结果 `PASS`，`budget note` 如实保留行数维度的差距。
- **为什么这一刀只有 67 行（如实记录，不凑数）**：`0052` 的 2,460 行新增里 1,358 行是测试（`mod tests` 1,292 + `tests/acp_fork_session_test.rs` 66），生产代码只有 1,102 行；其中过滤点、快照解析、会话快照持久化都是必须保留的缝隙，真正重复的判定面只有 D1–D8 共 105 行。要补 3,000+ 行的缺口不可能来自 `0052`，只能来自其它补丁的迁桥/上游化/删除被取代补丁。
- 顺带修掉一个**既有**测试竞态（不是本批引入，但会让 `-Full` 随机红）：信任用例用 `env_lock::lock_env` 写 `SIDUO_WORKSPACE_TRUST_FILE`，而 `env_lock` 只串行化「同样加锁的写者」，`sources::tests` 等读者不加锁，于是并行时读到别人的注册表，把「项目内容被列出」断言随机打挂（把 `sources::tests + workspace_trust::tests + session_manager::tests` 一起跑可稳定复现 8 个失败）。修法：把信任用例的注册表钉成**线程本地** `#[cfg(test)] registry_pin`（`registry_path()` 在测试下先看钉、再看环境变量），读者落在同一线程之外就仍走环境（未设置 ⇒ `unrestricted()`），结果确定。代价 +38 行，`-Full` 不再随机失败。
- 测试构成变化：测试行 1,292 → 1,282；减少项是 `acp::server` 测试模块被删的 `unrestricted_trust()` 辅助（7 行）与 `session_manager` 里换掉的 `trust_env` 包装（4 行）；**没有任何测试断言被删除、注释或放宽**——8 个调用点改为 `TrustSnapshot::unrestricted()`，断言内容不变。新增的 38 行钉属测试辅助，不新增断言。
- 下游补丁上下文同步（机械改动，`+/−` 行数不变）：`0057-skill-agent-semantics-bundle.patch` 1 行上下文、`0071-source-layers.patch` 2 行（1 行上下文 + 1 行新增调用），把 `unrestricted_snapshot()` 的引用改成 `TrustSnapshot::unrestricted()`；否则这两个补丁的上下文会引用已删除的函数。`check-patch-compat.ps1 -Pinned` 40/40。
- 回滚：恢复旧 `0052` 与 `0057`/`0071` 上下文后执行 `scripts/build-goose.ps1` 重建 sidecar；不涉及数据迁移、不改变注册表格式。

### 保护由谁承担（不是靠删除）

| 保护 | 现在由谁承担 | 证据 |
|---|---|---|
| 信任判定的唯一源 | 宿主 `apps/desktop/src-tauri/src/workspace_trust.rs`（注册表读写、`normalize_key`、最长匹配、`require_trusted`） | `workspace_trust.rs` 内联测试（含 `remote_scope_never_writes_the_local_trust_registry`、`explicit_child_entry_wins_over_parent`） |
| 项目内容不加载（未信任） | 侧车各加载器的 `*_with_snapshot` 过滤点（本轮未动） | `untrusted_*` 系列用例：hints、skills、hooks、plugins、MCP、agents、recipes、checks、slash commands、summon |
| 用户级内容始终加载 | 同上（global 目录不受 `snapshot.allows` 约束） | `untrusted_keeps_global_*` / `untrusted_still_loads_global_hints` 等 |
| 加载时只降级不升格 | `TrustSnapshot::revalidated_on_load` + `session_manager` 的 `workspace_trust_downgraded`（未动） | `load_revalidates_revoked_trust`、`working_dir_with_trust_refreshes_snapshot` |
| 撤销的及时性 | 删掉侧车缓存后每次解析都读权威注册表（比以前更早生效） | `load_revalidates_revoked_trust` 依赖实时读取 |
| 注册表损坏/缺失 fail-closed | 侧车 `parse_registry`（版本校验 + BOM + 解析失败即 `None`）+ 宿主 `RegistryRead::Corrupt` | `corrupt_or_unknown_version_is_untrusted`、`oversized_registry_is_treated_as_corrupt` |
| 恶意 `.git/config` / junction 逃逸 | 宿主 `platform::git_command` 硬化与 `governance/fence.rs`（属 0052 之外的宿主改动，本轮未动） | `AC-019`/`AC-020` 相关用例 |

### 门禁（原始结论行，2027-01-01）

```
# 1) scripts/build-goose.ps1
    Finished `lean` profile [optimized] target(s) in 7m 05s
 1.64.0
 1.64.0
goose fork ready

# 2) scripts/check-patch-compat.ps1 -Pinned（tag v1.64.0）
[ OK ] 0079-v164-build-fixes.patch
[ OK ] 0081-always-report-tool-approval.patch
summary: ok=40 failed=0 skipped=0 (tag v1.64.0)

# 3) scripts/test-goose-patches.ps1 -Full
test result: FAILED. 2283 passed; 2 failed; 0 ignored; 0 measured; 81 filtered out; finished in 388.63s
failures:
    agents::state_machine::tests::compaction_lifecycle::an_attachment_only_prompt_is_replayed_after_compaction_in_a_tool_loop
    agents::state_machine::tests::compaction_lifecycle::proactive_and_manual_compaction_continue_with_replaced_usage
（两条均为 `Network error — check your network connection` 的压缩/摘要用例，需真实凭据与网络；
  2026-12-26 的台账已记录在干净 v1.64.0 上复现同样失败，属上游基线/环境限制，与本批改动无关。）
新增的两步专题门禁（本轮加入脚本）均通过：
    test result: ok. 9 passed  ← workspace trust decision tests（workspace_trust::tests）
    test result: ok. 30 passed ← untrusted workspace filtering tests（`untrusted` 过滤：hints/skills/hooks/plugins/MCP/agents/recipes/checks/slash/summon）

# 4) scripts/check-patch-weight.ps1 -FailOnRegression -EnforceBudget -EnforcePolicy
budget (v06, target 30%, enforced=True): frozen 2026-12-24 private_patches=25/39 reduced=35.9% threshold<=27; private_added=13815/15332 reduced=9.89% threshold<=10732; passed=True
budget note (target met by the other dimension): privateInProcessAdded 13815 > threshold 10732 (reduced 9.89% < 30%, frozen baseline 15332)
result=PASS

# 5) scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat
presubmit passed
```

口径提示（2027-01-01 更新）：上面第 4 步的 `private_added=13815/15332` 与 `threshold<=10732` 是**总新增行**口径的历史输出。行数维度自 2027-01-01 起只考核生产代码行，基线生产行重算为 9,720、v0.6 阈值 6,804，见文末「补丁预算行数维度改为只考核生产代码行」。



## 2026-12-30 审计 P2 建议收口：补丁治理门禁（第 1 条）与结构化审计日志（第 5 条）


- **第 1 条（补丁治理）**：
  - 新增 `scripts/patch-weight-policy.json`（每批次硬上限：`maxPatches`、`maxAddedLines`、`requireNewPatchTests`），`check-patch-weight.ps1` 新增 `-EnforcePolicy`：超总补丁数/总新增行数直接失败；`baseline.patchFiles` 中不存在的新补丁必须在 diff 中新增 `#[test]`/`#[tokio::test]` 或在 `capability-map.json` 声明 `behaviorTests`，否则失败。
  - `scripts/presubmit.ps1` 的 patch weight gate 改用 `-FailOnRegression -EnforceBudget -EnforcePolicy`；`check-patch-weight.test.mjs` 新增 4 个策略门禁用例（真实仓通过与硬上限/测试证据/缺失策略 fail-closed）。
  - 上游化状态复核（`docs/goose/upstream-triage.md` 新增 2026-12-30 节）：只读 `gh` 查询 #14534/#11399/#11684/#14464/#14556/#14540/#14541/#14542/#14557；#14464 已关闭（duplicate/暂不做），#14556 有社区 PR #14569 未合并；其余仍 OPEN 且受上游 Ready 流程限制，本轮不发布上游评论/PR（需另行授权）。
- **第 5 条（可观测性）**：
  - 新增 host `audit_log` 模块：JSONL 写入 `<data_root>/logs/siduo-audit-YYYY-MM-DD.log`，现有 log viewer 的 `parse_log_day` 支持该文件名，可直接在日志面板查看；host 事件包括 `secret_broker_served`（仅 `name`，不含值）与 host `redaction` 命中计数。
  - sidecar 新增 `crates/goose/src/audit_log.rs`（`SIDUO_AUDIT_LOG_DIR` 由 host `configure_goose_command` 传入）：`permission_inspector` 对每次 `Prompt`/`Forbidden` 决策写入 `command_policy_decision`（`sessionId`/`decision`/`enforced`/`rule`/`justification`，不含原始命令）；`extension_manager::redact_text` 命中时写入 `redaction` 分类计数（secret/token/custom），不含密钥值。

## 2027-01-01 补丁预算行数维度改为只考核生产代码行

**为什么改**：上一节 `0052` 瘦身的量化暴露了口径问题——该补丁 2,460 行新增里 1,358 行是测试、生产代码只有 1,102 行。**按总新增行考核等于逼着人删测试断言**，与 ADR 0009 决策 4「不得删测试或降低安全边界」直接冲突；补丁数维度（25/39，≤27）一直是达标的，行数维度此前从未达标过，缺口约 3,000 行。本轮只改「怎么数」，不改补丁、不改安全边界。

**新口径**（`scripts/check-patch-weight.ps1`）：

- 增删行按补丁文本自动拆成生产/测试，不靠人工标注。判为测试的条件：目标文件是测试产物（`tests/` 目录、`*_test.rs`/`*_tests.rs`/`tests.rs`、`*.test.*`/`*.spec.*`），或该行落在 `#[cfg(test)] mod …` 段内——由补丁里出现的 `#[cfg(test)]` 属性块，或 `@@ … @@ mod tests {` 这种 hunk header 的所属项名识别；`#[cfg(test)] mod` 段用花括号深度闭合，`mod tests` 视为延伸到文件末尾。
- 新增字段：`privateInProcessProductionAdded` / `privateInProcessTestAdded` / `privateInProcessProductionRemoved` / `privateInProcessTestRemoved`（`-Json` 里另见 `privateAddedProduction`、`privateAddedTest`、`privateProductionAddedThreshold`、`productionAddedReducedPercent`）。
- 判定：**补丁数或生产代码新增行**任一维度达到阶段目标即通过（ADR 0008 §3 / ADR 0009 决策 4 / SC-003 不变），测试行只输出、不进 `budgetPassed`；未达标维度继续写 `budgetShortfalls` / `budget note`。
- 阈值用同一方法从 v0.6 基线重算：冻结基线私有新增行 15,332（`patches/goose` @ `fc085965`）在新方法下是**生产 9,720 / 测试 5,610**（合计 15,330；差的 2 行是纯 unified diff 的 `---`/`+++` 文件头，旧计数把它当成了增删行）。因此 v0.6 阈值 `floor(9,720×0.7) = 6,804`、v0.8 阈值 `floor(9,720×0.5) = 4,860`。**旧的 10,732 直接作废，没有搬到新口径**；本轮也没有为了让门禁变绿去调阈值或回写基线。

**实测（`check-patch-weight.ps1 -Json`，2027-01-01）**：

| 维度 | 全部补丁 | 私有进程内 | 冻结基线（v0.6） | 阈值 | 结论 |
|---|---:|---:|---:|---:|---|
| 补丁数 | 40 | 25 | 39 | ≤27 | 达标（降 35.9%） |
| 生产代码新增行 | +9,151（合计 14,327） | +8,840（合计 13,815） | 9,720 | ≤6,804 | **不达标（仍差 2,036 行，降 9.05%）** |
| 测试新增行 | 5,176 | 4,975 | 5,610 | 不参与 | 仅展示 |
| 删除行 | −1,074（生产 914 / 测试 160） | −953（生产 844 / 测试 109） | 1,064 | 不参与 | 仅展示 |

- 私有新增行合计仍是 +13,815 / −953（与上一节一致）：其中生产 +8,840 / −844、测试 +4,975 / −109。
- `-FailOnRegression -EnforceBudget -EnforcePolicy` 结果 `PASS`：由补丁数维度满足，生产行维度的 2,036 行缺口如实留在 `budget note`。**按生产行重算后仍不达标，这里不粉饰。**
- `0052` 在新方法下是生产 1,146 / 测试 1,247（合计 2,393）：比上一节的人工拆分（1,102 / 1,358）多算 101 行生产，差在「hunk 确实落在测试模块里，但补丁里既没有 `#[cfg(test)]` 也没在 hunk header 标出 `mod tests`」的段落（例如 `acp/server.rs` 的 hunk header 只有 `extensions:` 这类测试载荷行）。这类歧义一律计为生产行——只会多算生产、少算测试，门禁方向更严，不会变松。

**方法边界与不得越过的线**：不新增人工标注表、不引入 AST/编译依赖、不改 `-FailOnRegression` 的基线比较口径（仍按合计行数比较，防增长）；`check-patch-weight.test.mjs` 新增两条拆分用例（`tests/` 产物 + `#[cfg(test)]` 段不计入预算；hunk header 标 `mod tests` 时后续 hunk 归测试）并更新既有阈值期望，不得放宽断言。

**同步改动**：`scripts/check-patch-weight.ps1`、`scripts/patch-weight-baseline.json`（新增 4 个拆分字段）、`scripts/check-patch-weight.test.mjs`、`scripts/check-doc-facts.mjs`（ADR 0009 必须同时引用生产/测试两个数）、`docs/adr/0009-backend-contract-layers.md`（决策 4 与验证）、`docs/specs/backend-contract/{PRODUCT,TECH}.md`（FR-026 / AC-030 / SC-003 / 修订节）、`docs/runbook.md`（门禁口径段）。

**回滚**：把 `-EnforceBudget` 的行数维度改回合计行数、阈值恢复 `floor(15,332×0.7)=10,732`，并回退上面列的文档段；不涉及补丁内容、不涉及 sidecar 重建、不涉及持久化格式。

