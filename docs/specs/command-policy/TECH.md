# 命令级审批策略 — Tech

- 关联 `PRODUCT.md`：`docs/specs/command-policy/PRODUCT.md`

## 现状代码

- `patches/goose/0006-command-policy.patch`：**2026-12-31（G4）已删除**；sidecar 侧只剩 `0081-always-report-tool-approval.patch`（`developer__shell` 一律 `RequireApproval` 上报，不含规则匹配或决策）。
- 历史实现位置：`.build/goose/crates/goose/src/permission/command_policy.rs` 与 `command_policy_manager.rs`（随 0006/0076 删除），以及 `permission_inspector.rs`、`tool_inspection.rs`、`tool_approval.rs`。
- 宿主侧现状：`apps/desktop/src-tauri/src/governance/policy.rs`（单一求值器：规则 v1/v2、内置规则集、fail-closed 与 50 ms 预算）、`governance/bridge.rs`（读 `toolCall.rawInput`、移除 `allow_always`、写 `_meta.siduo.governance`、对内置 sidecar 的 `allow` 自动选 `allow_once`）；`acp_bridge/payload_policy.rs` 只做帧脱敏。等价性由 `docs/goose/backport-candidates/vectors-host.json`（50 条）与 `scripts/check-policy-parity.mjs` 保证。
- `ui/src/state/store.ts`：审批状态增加策略说明字段。
- `ui/src/components/PermissionDialog.tsx`：在标题与原始参数之间显示策略原因（优先 `_meta.siduo.governance.reasonKey`，回退旧 `destroy-command` 文案）。
- `ui/src/bridgePolicyNotice.ts`：读新键 `governance`，回退旧键 `bridgePolicy`。
- `patches/goose/README.md`：规则文件位置与决策说明。
- 求值权威（2026-12-31 起）：`apps/desktop/src-tauri/src/governance/policy.rs`（见 `tool-governance-gateway/TECH.md`）；本规格的 FR-016 至 FR-019 由该模块承载。

## 方案要点

- 纯函数层解析命令并按段匹配：干净命令从前缀匹配，复合命令按 shell 分隔符分段并在命令位置（段首、包装器后）寻找连续子序列（FR-003、FR-011）。
- 首 token 取 basename 并在 Windows 下折叠大小写（FR-004）。
- prompt 与 forbidden 规则只在命令位置匹配（行首、shell 分隔符之后、`find -exec`/`xargs`/`env`/`sudo` 等包装器之后），`echo rm` 这类普通参数不误报；allow 规则在干净命令下只锚定首 token（FR-011）。复合命令的 allow 仍由“复杂命令不自动放行”守卫转为 prompt。
- 选项 token 大小写敏感（`git -C` 不与 `-c` 混同）；shell 引号解析失败时返回 `Prompt`（`matched_pattern = ["unparsed-command"]`），不当作无规则命令放行（NFR-003）。
- 结构化检查在 `evaluate` 内实现：按 shell 段遍历，`git` 任意位置的 `-c`/`--config-env` 配置覆盖、`find` 的 `-exec`/`-execdir`，以及 `git` 高危子命令的选项集合（reset --hard、clean -f*、push --force/+refspec、branch --delete/-d/-D、restore、checkout --/-f、stash drop/clear、config alias.*），返回带固定说明的 prompt（FR-012）。
- 规则合并顺序为内置规则、用户规则（人类快照，含旧文件内嵌 `learned` 兼容读取）、项目规则（人类快照）、学习规则（`command_rules_learned.yaml`，每次求值读取）；求值取最严格决策（FR-002）。
- 人类规则快照：`CommandPolicyManager` 按会话 ID 保存快照，会话首次求值加载并缓存用户规则与各工作区的项目规则（项目优先 `.siduo/command_rules.yaml`，缺失回退 `.rustcode/command_rules.yaml`），同一会话内不再重读；新会话使用新快照，会话加载/重连（`prepare_session_for_activation`）调用 `forget_command_policy_session` 清除快照后重新加载（FR-013、FR-014、NFR-001）。
- 审批检查器在工具级权限之前求值；forbidden 直接拒绝，prompt 在 Auto 模式转拒绝，否则要求审批；allow 仍受工具级拒绝约束（FR-005 至 FR-007）。
- 学习路径只接受非解释器、非复合命令的前缀，且始终允许时若命中内置 prompt 则不写文件；学习结果写入独立文件 `<config>/command_rules_learned.yaml`（加锁、原子替换、EFS copy 回退），从不读写 `command_rules.yaml` 的人类规则（FR-008）。
- 规则文件加载：文件缺失视为空；文件存在但读取失败、超过 64 KiB 或 YAML 解析失败时返回 `Forbidden` 的 `PolicyMatch`（`matched_pattern = ["policy-load-error"]`，说明含失败原因），由检查器转 Deny 阻断 shell（fail-closed，FR-009、FR-015）；单条规则解析失败仍跳过该条并记录警告。学习规则文件损坏同样 fail-closed。
- 未选方案：只做整工具权限或只匹配干净前缀；两者都会留下复合命令绕过。

### 2026-12-31 求值迁到宿主治理网关（FR-016 至 FR-019）

- **单一求值器**：新增 `apps/desktop/src-tauri/src/governance/policy/`，把 `0006`/`0076` 里的纯函数（分段、命令位置匹配、结构化检查、最严决策）迁入；共享夹具以 `docs/goose/backport-candidates/vectors-11399/*.yaml` 五个上游向量为**基线**，另按 18 条 DIRECT 命令、git 8 类结构检查、`find -exec`、robocopy `/MIR` 补齐等价向量；迁移前后同一向量集必须逐条一致（差异为 0 才允许切主裁决）。只有五个向量不足以证明等价。
- **规则 v2**：在 `{prefix, decision, note}` 上增加 `version`、`id`、`match.tool`、`match.command`、`match.pathPrefix`、`reasonKey`；缺省 `version` 视为 v1；未知版本按 v1 读取并记一次警告。`reasonKey` 全部进 `ui/src/i18n.ts`，未知 key 有兜底文案（FR-017、FR-019）。
- **补丁退化为缝隙**：`0006` 的求值删除后，goose 只把工具意图暴露给桥（现成载体是 `session/request_permission` 的 `toolCall.rawInput` 与 `session/update` 的工具通知），补丁改为「策略恒为 always-prompt（一律上报）」，由宿主裁决后回填 allow/deny。`0076` 的 fail-closed / 会话快照 / 学习文件分离随求值一起迁入宿主；`0035` 只补 `0006` 新增的 `command_rules_manager` 的人类规则保存回退（改 `self.user_rules_path`，与学习文件无关），`0006` 删除后该文件不存在而自然失效；若宿主接管人类规则保存，需保留等效的 EFS/跨盘 copy 回退。
- **`bridge_policy.rs` 退场**：18 条常量与匹配函数改为读取内置规则集的薄适配器；`_meta.siduo.bridgePolicy` 兼容保留一个版本。
- **`allow` 语义**：仅 `Upstream::Sidecar` 自动 `allow_once`；`ChildStdio` / `RemoteWs` 降级为 `prompt`（FR-018）。自动选择自 2026-12-31（G4）生效：sidecar 求值器已删除，不存在双重裁决。
- **迁移顺序**：宿主求值 + 旁路比对（只记录不裁决，比对两方结果）→ 切为宿主裁决 → 删除补丁求值 → 删 `bridge_policy` 常量。旁路差异归零需连续 1 周，属待验证前提。
- **一致性门禁**：`scripts/check-policy-parity.mjs` 断言向量集一致、内置规则集同源、删除后侧车不再有求值入口。

## 宪法检查

- [x] I. 规格先行：命令决策、审批原因与学习行为已写入 PRODUCT。
- [x] II. 验证门禁：补丁内测试覆盖复合命令、显式拒绝、学习与坏规则；补丁兼容检查属门禁。
- [x] III. 安全边界：决策只能收紧不能放宽，显式拒绝不被覆盖。
- [x] IV. 补丁与依赖：以单个补丁交付，不新增依赖（2026-12-31 起 `0006`/`0076`/`0035` 已删除，求值由宿主管网承载，见「方案要点」与 `patches/goose/LEDGER.md`）。
- [x] V. 许可证与来源：设计参考仅借鉴思路，未复制外部代码。
- [x] VI. 界面与文案：策略原因在界面用本地化标签包裹，新增文案走 `t()`。
- [x] VII. 简单优先与可回滚：无规则编辑器与沙箱；移除补丁即回到整工具权限。

**结论**：无违反。

## 风险

- shell 语法复杂，复合命令解析可能出现未覆盖的绕过形式。
- 规则文件由用户手写：单条坏规则跳过；整文件不可读/超限/语法错误时 fail-closed 拒绝 shell（宁可暂时阻断，也不静默降级为 SmartApprove）。
- 学习前缀仍有被误用的可能，因此解释器与复合命令一律不学习。

## 测试

- `command_policy` 内联测试：前缀匹配、最严格决策、复合命令、引号、非 shell 工具、Windows 路径、全位置匹配、allow 锚定、结构化 `git -c` 与 `find -exec`（FR-002 至 FR-004、FR-010 至 FR-012）。
- `command_policy_manager` 内联测试：项目规则收紧、单条坏规则跳过、超限/语法错误/读取失败 fail-closed、会话固定快照、学习写入独立文件且不改人类规则文件、学习规则实时生效、前缀提取、`.siduo` 主目录与 `.rustcode` 回退（FR-001、FR-008、FR-009、FR-013 至 FR-015）。
- `permission_inspector` 与 `tool_approval` 内联测试：prompt 转审批、forbidden 拒绝、显式拒绝不被覆盖、Auto 模式拒绝、拒绝原因透传（FR-005 至 FR-007）。
- `PermissionDialog.test.tsx`、`permission.test.ts`：策略说明渲染与状态保存（FR-005）。
- `scripts/check-patch-compat.ps1 -Pinned` 与 `scripts/test-goose-patches.ps1`（SC-002）。

## 回滚

- 移除 `0081-always-report-tool-approval.patch` 并重建 sidecar，即回到上游 goose 的整工具权限（auto 模式下不再上报审批）。
- 2026-12-31 起（G4 已执行）：`0006`/`0076`/`0035` 已删除，回滚需先关闭宿主裁决（发布级回滚单位是版本），再恢复这三个补丁、移除 `0081` 并执行 `scripts/build-goose.ps1`；回滚补丁前必须确认桥层裁决已关闭，否则出现双重裁决。
- 用户与项目规则文件保留但不被读取，可随时删除；规则文件保持向后兼容读取，回滚不丢用户规则。
- 界面策略说明在无原因时自然不渲染，无需数据迁移。

## 复杂度跟踪

无。
