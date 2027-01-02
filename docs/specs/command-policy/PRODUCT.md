# 命令级审批策略

- ID：`command-policy`
- 状态：已实现
- 关联计划：`docs/superpowers/plans/2026-12-04-command-policy.md`
- 关联任务：无
- 关联 ADR：`docs/adr/0011-tool-invocation-governance-gateway.md`（已采纳；求值权威已迁到共享网关，本规格定义规则语义而非求值位置）、`docs/adr/0012-dual-host-parity-client-tiers.md`（提议；同一规则集将被两个宿主消费，语义与强度不变；`allow` 自动放行仍仅内置 goose）
- 关联规格：`docs/specs/host-parity/PRODUCT.md`（待批准）、`docs/specs/tool-governance-gateway/PRODUCT.md`

## 意图

把 shell 审批从“整工具开关”升级为按命令前缀的 allow / prompt / forbidden 规则，并在审批界面显示命中的规则与原因。

## 目标

- 用户级与项目级规则文件定义命令前缀与决策。
- 决策强度 forbidden > prompt > allow，多条命中取最严格。
- 复合命令里的危险段同样命中规则。
- 审批弹窗显示策略原因；拒绝原因回到模型。
- “始终允许/拒绝”只学习可复用前缀，不把整个 shell 工具永久放行。
- 人类规则按会话固定快照加载；规则文件加载失败时阻断 shell 执行（fail-closed）；学习结果写入独立运行时文件，不改写人类规则。
- 求值权威在宿主治理网关：同一规则在内置 goose、外部 ACP 后端与终端托管后端上得到同一决策（2026-12-31 修订，见 `tool-governance-gateway`）。

## 非目标

- 不做规则编辑器图形界面，也不做按工作区切换规则的图形入口。
- 不提供真正的执行隔离或沙箱；本功能仍依赖用户审批，不是隔离执行。
- 首版只对 shell 工具生效；2026-12-31 起扩展到写文件（`write`/`edit`）与 MCP 工具名/参数的匹配，但解释器内嵌与编码执行仍不在本范围（与 `tool-governance-gateway` 非目标一致）。

## 功能需求

- **FR-001**：必须支持用户级与项目级规则文件，每条规则包含前缀、决策与可选说明。
- **FR-002**：多条规则命中时取最严格决策；同强度时取最长前缀的说明。
- **FR-003**：复合命令（管道、`&&`、`;`、重定向、反引号等）中的危险段必须仍能被规则匹配，不能因不是干净前缀而整体跳过。
- **FR-004**：首 token 匹配必须使用 basename，且 Windows 下不区分大小写；带路径的 `CMD.EXE` 必须命中 `cmd.exe` 规则。
- **FR-005**：审批弹窗必须显示命中的策略原因与规则；拒绝时原因必须回到模型与工具结果。
- **FR-006**：Auto 模式下 prompt 规则必须转为拒绝，并说明需切换模式或添加 allow 规则。
- **FR-007**：工具级显式拒绝不得被 allow 规则覆盖；forbidden 与 prompt 可以继续收紧。
- **FR-008**：“始终允许/拒绝”只学习非解释器前缀；解释器与复合命令不学习，绝不把整个 shell 工具写入永久放行。学习结果写入独立运行时文件 `command_rules_learned.yaml`，不修改人类规则文件。
- **FR-009**：单条坏规则（未知决策、空前缀）必须逐条跳过，其余规则仍生效，进程不崩溃；但规则文件存在却无法读取、超过 64 KiB 或 YAML 解析失败时必须 fail-closed 拒绝 shell 工具调用（FR-015）。
- **FR-010**：内置 prompt 规则必须覆盖删除、磁盘、关机、注册表、强制重置、发布、脚本宿主与安装器等高风险命令，包括 PowerShell 的删除别名与 Git 的等价丢弃/强推写法。
- **FR-011**：prompt 与 forbidden 规则必须在命令位置匹配（行首、shell 分隔符之后，以及 `find -exec`/`-execdir`、`xargs`、`env`、`sudo` 等包装器之后），危险意图不得藏在包装命令中（如 `find . -exec rm {} +`），但 `echo rm` 这类普通参数不得误报；allow 规则只锚定首 token，学习到的 allow 不得因包装命令命中而放行。
- **FR-012**：必须按 shell 段（`&&`/`||`/`;`/管道等）遍历命令并结构化识别高风险形态：`git` 任意位置的 `-c`/`--config-env` 配置覆盖（含 `-c<键>=<值>` 连写）与 `find` 的 `-exec`/`-execdir`；`git reset --hard`、`git clean -f*`、`git push --force`/`+refspec`、`git branch --delete`/`-d`/`-D`、`git restore`、`git checkout --`/`-f`、`git stash drop/clear`、`git config alias.*` 按子命令与选项集合识别，不受全局选项或选项顺序影响。选项比较大小写敏感（`git -C` 不等于 `-c`，`-D` 不等于 `-d`）。
- **FR-013**：项目规则优先读取工作区 `.siduo/command_rules.yaml`；不存在时兼容读取 `.rustcode/command_rules.yaml`（旧目录名），两者都不存在时无项目规则。
- **FR-014**：用户级、项目级人类规则按每会话固定快照加载：同一会话内首次求值后，规则文件的后续修改不影响本会话判定；新建会话/重连后重新加载。学习规则文件不属快照，每次求值读取，修改后立即生效。
- **FR-015**：显式存在的规则文件（用户级、项目级或学习规则文件）加载失败（读取失败、超过上限、YAML 解析失败）时，shell 工具调用必须被拒绝（fail-closed），拒绝原因标明策略加载失败，不得回退到空规则继续走 SmartApprove。
- **NFR-001**：规则文件单文件上限 64 KiB；人类规则（用户级、项目级）按会话固定快照加载；学习规则文件每次求值读取，修改后立即生效。
- **NFR-002**：不新增第三方依赖，使用已有的解析、序列化与文件锁库。
- **NFR-003**：命令参数含非 ASCII 字符（如中文）时策略求值不得 panic；shell 引号解析失败时按 prompt fail-closed（`unparsed-command`），不得当作无规则命令放行。
- **FR-016**（2026-12-31 修订）：求值权威必须在宿主治理网关。goose 侧补丁只保留「工具意图一律上报审批」的缝隙，不得在进程内再求值一次；同一命令在内置 goose、外部 stdio/远程后端与终端托管后端上必须得到同一 `decision` 与同一 `ruleId`；在某一层不可达的后端必须如实标注，而不是给出不同决策。
- **FR-017**（2026-12-31 修订）：规则文件必须升级为 v2 且向后兼容：新增 `version`、`id`（稳定规则 ID）、`match.tool`（`shell`/`mcp`/`write`/`edit`/`terminal`/`any`）、`match.pathPrefix` 与 `reasonKey`；缺省 `version` 视为 v1 按既有语义读取，未知版本按 v1 读取并记一次警告（不阻断）；非 shell 工具（写文件与 MCP 参数）同样受规则约束。
- **FR-018**（2026-12-31 修订）：`allow` 决策的自动放行只对内置 goose 生效（自动选择 `allow_once`）；外部与远端后端即使求值结果为 `allow` 也必须降级为 `prompt` 并保留人工审批。未命中任何规则的默认 `allow` 只在 shell 命令上自动放行；写文件/编辑在无匹配规则时仍保留人工审批（审批模式下不静默放行）。`forbidden` 与 `prompt` 对所有后端一致执行。**该自动放行自 2026-12-31（G4）起已生效**：`0006` 的 sidecar 求值器已删除，桥的 `allow_once` 不再覆盖 sidecar 的 `prompt`（无双重裁决）。
- **FR-019**（2026-12-31 修订）：策略原因必须以 `reasonKey` 交给界面：审批弹窗按 `reasonKey` 查 i18n 表渲染（不再只认单一 `reason` 字面量），转发层只透传 `reasonKey`，未知 key 必须落到通用兜底文案；治理原因写入 `_meta.siduo.governance`，旧 `_meta.siduo.bridgePolicy` 兼容保留一个版本。
- **NFR-004**（2026-12-31 修订）：fail-closed 与 64 KiB 上限沿用网关实现；单条审批求值预算 50 ms（内存求值，不含磁盘 I/O），超时按 `forbidden` 处理并记录 `governance-timeout`，不得降级为 `prompt`。

## 验收标准

- **AC-001**（FR-001）：用户级与项目级规则文件均被读取，前缀命中后返回对应决策。
- **AC-002**（FR-002）：同时命中 allow 与 forbidden 时返回 forbidden，并使用更具体规则的说明。
- **AC-003**（FR-003）：`echo hi && rm -rf /` 命中 `rm` 规则并触发拒绝或审批。
- **AC-004**（FR-004）：`C:\Windows\System32\CMD.EXE /c dir` 命中 `cmd.exe` 的 prompt 规则。
- **AC-005**（FR-005）：命中 prompt 规则时审批弹窗显示规则说明；拒绝后模型收到对应原因。
- **AC-006**（FR-006）：Auto 模式下命中 prompt 规则返回拒绝，原因包含无法审批的说明。
- **AC-007**（FR-007）：工具级设为从不允许时，allow 规则不得放行。
- **AC-008**（FR-008）：对 `powershell -Command ...` 或 `node -e ...` 选择始终允许，不写入任何规则，也不退化为整工具放行；普通命令的始终允许写入 `command_rules_learned.yaml`，不修改 `command_rules.yaml`。
- **AC-009**（FR-009）：含一条未知决策与一条合法规则的规则文件，合法规则仍生效；超过上限、YAML 语法错误或读取失败的规则文件使任何 shell 调用被拒绝（fail-closed），原因包含策略加载失败。
- **AC-010**（FR-010）：`rm`、`format`、`git reset --hard`、`ri`、`cscript`、`msiexec`、`git restore .`、`git push --force` 等命令命中内置 prompt 规则。
- **AC-013**（FR-011）：`find . -exec rm {} +` 命中 prompt；`echo rm` 与 `echo python` 不命中；allow 规则 `cargo test` 不得因 `echo cargo test` 这类包装命中而放行。
- **AC-014**（FR-012）：`git --no-pager -c core.pager=evil.cmd log`、`echo hi && git --no-pager -c core.pager=evil.cmd log` 命中 prompt；`git push origin main --force`、`git branch --delete x`、`git -C repo reset --hard` 命中 prompt；`find . -name x -execdir rm {} +` 命中 prompt；`git -C . status` 不误报。
- **AC-018**（NFR-003）：`git commit -m "修复bug"` 等含非 ASCII 参数的命令策略求值不 panic；未闭合引号命令命中 prompt（`unparsed-command`）。
- **AC-015**（FR-013）：`.siduo/command_rules.yaml` 存在时被读取；仅存在 `.rustcode/command_rules.yaml` 时仍被读取。
- **AC-011**（NFR-001）：同一会话内修改人类规则文件不改变本会话的判定（固定快照）；修改学习规则文件后下一次求值即采用新规则。
- **AC-012**（NFR-002）：变更未新增第三方依赖。

- **AC-016**（FR-014）：同一会话已求值后把项目/用户规则文件改成放行，下一次求值仍按快照判定；新建会话后采用新内容。
- **AC-017**（FR-015）：规则文件 YAML 写坏（或超限）后，原本可放行的命令（例如 `git status`）也被拒绝，且原因包含策略加载失败。
- **AC-019**（FR-016）：同一 `rm -rf` 命令经内置 goose、fake stdio agent 与终端托管三条路径求值，返回同一 `decision` 与同一 `ruleId`；侧车补丁侧不再存在独立求值入口（结构断言）；不可达该层的后端在矩阵中标为不可用而非返回不同决策。
- **AC-020**（FR-017）：v1 格式规则文件（无 `version`）仍按旧语义命中；v2 规则用 `match.pathPrefix` 命中写文件、用 `match.tool: mcp` 命中 MCP 工具；未知 `version` 只记一次警告且不阻断；规则文件仍受 64 KiB 上限约束。
- **AC-021**（FR-018，自动放行已生效）：内置 goose 上 `allow` 规则命中后自动选择 `allow_once`；同一规则在外部 stdio 后端命中 `allow` 时仍出现人工审批弹窗；无匹配规则的写文件请求在内置 goose 上仍出现人工审批弹窗；`forbidden` 与 `prompt` 在内置与外部后端行为一致。
- **AC-022**（FR-019）：已知 `reasonKey` 在中英文界面显示对应文案；未知 `reasonKey` 显示通用兜底文案；旧 `_meta.siduo.bridgePolicy` 仍可读且不覆盖 `_meta.siduo.governance`。
- **AC-023**（NFR-004）：注入阻塞超过 50 ms 的求值桩后该审批被拒绝并记录 `governance-timeout`，不存在超时转 `prompt` 的路径；坏规则文件仍 fail-closed 且原因为 `policy-load-error`。

## 成功标准

- **SC-001**：复合命令、显式拒绝、始终允许不扩权、坏规则文件、Windows 路径五类风险各有至少 1 条测试。
- **SC-002**：添加补丁后补丁兼容检查与补丁测试 100% 通过。
- **SC-003**：新增第三方依赖 0 个。

## 不变量

- 决策强度固定为 forbidden > prompt > allow。
- 内置 prompt 规则是硬底线，用户 allow 不能覆盖同前缀的内置 prompt；prompt/forbidden 的全位置匹配不因本条被 allow 抵消。
- “始终允许/拒绝”不把整个 shell 工具写入永久放行。
- 规则匹配只用于审批，不用于实际执行命令。
- 求值只由一个求值器完成（宿主治理网关）；补丁、hooks 与界面不得再实现第二套求值。
- 治理不可用（加载失败或裁决超时）时一律拒绝，且不提供用户级关闭开关。

## 假设

- 规则文件与权限配置文件位于同一配置目录。
- 项目规则位于工作区下的 `.siduo/` 目录；`.rustcode/` 是 2026-12-24 之前的历史目录名，仅作兼容读取。
- 前缀与结构化匹配是防误伤审批边界，不是隔离执行；完整绕过面（解释器内嵌、编码执行）由审批模式与快照兜底。
- 内置原因文案沿用 sidecar 的英文，界面用本地化标签包裹。
- 学习规则存放在 `<配置目录>/command_rules_learned.yaml`；旧版写在 `command_rules.yaml` 的 `learned` 列表仍按人类快照兼容读取，但新学习不再写入人类规则文件。

## 修订记录（2026-12-26）

- 对齐上游 #11399 的安全方向：人类规则按会话固定快照加载（FR-014）；规则文件加载失败 fail-closed 阻断 shell（FR-015，取代原「超限整体忽略」）；学习规则迁到独立文件 `command_rules_learned.yaml`，不再改写人类规则文件（FR-008 修订）。

## 修订记录（2026-12-31）

- 求值权威从 goose 进程内移到宿主治理网关（FR-016）；规则文件升级 v2 并覆盖非 shell 工具（FR-017）；`allow` 自动放行只保留给内置 goose（FR-018）；策略原因改用 `reasonKey` 交给界面（FR-019）；超时按 `forbidden` 记 `governance-timeout`（NFR-004）。补丁 `0006`/`0076` 的求值逻辑迁出、`0035` 随 `0006` 删除，处置口径见 `patches/goose/LEDGER.md` 与 `docs/specs/tool-governance-gateway/TECH.md`。实现归入计划 G1。
- 2026-12-31（G4 执行）：`0006`/`0076`/`0035` 已删除，sidecar 只保留 `0081` 的上报缝隙；FR-018/AC-021 的 `allow` 自动放行随之上线（仅内置 goose），等价性由 `vectors-host.json`（50 条）与 `scripts/check-policy-parity.mjs` 锁定。
