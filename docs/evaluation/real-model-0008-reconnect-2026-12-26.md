# 0008 断线待审批重放：真实模型端到端验证（2026-12-26）

结论：**初测未通过；同日已由新增补丁 `0080-pending-approval-reconnect-routing.patch` 修复，真实模型 e2e 通过（14.3s）**。以下保留初测失败的现象与根因分析，文末给出修复与复测结果。

## 复现

- 新增 ignored 测试：`apps/desktop/src-tauri/src/acp_bridge.rs::tests::real_model_pending_permission_survives_bridge_reconnect`（需 `ZODER_E2E_REAL_MODEL=1`、`GOOSE_PROVIDER`/`GOOSE_MODEL`、provider key 环境变量与 bundled sidecar）。
- 环境：当前 bundled sidecar（v1.64.0，52 补丁，含 0008 外移后的桥与 2026-12-26 命令策略修订）；`zoder-deepseek / deepseek-flash`；`GOOSE_MODE=approve`；`APPDATA=%LOCALAPPDATA%\\Zoder\\goose-home`；`GOOSE_SHELL=powershell`；`GOOSE_DISABLE_TRACE` 无。
- 步骤：
  1. `AcpBridge::start` 连接真实 `zoder-engine serve` 进程；客户端 A 经桥 WebSocket 完成 `initialize`、`session/new`，发送 prompt 要求用 shell 运行 `node -e "console.log('REAL_E2E_OK')"`。
  2. 模型发起 shell 调用并触发命令策略 prompt → 上游向客户端 A 发送 `session/request_permission`。客户端 A **不应答**，直接断开 TCP（无 Close 帧）。
  3. 2 秒后客户端 B 用同一 ticket 重连，发送 `initialize` + `session/load`（与 UI 重连流程一致），期望收到重发的 `session/request_permission`，应答后收到包含 `REAL_E2E_OK` 的最终输出。

## 实际观测（2026-12-26 17:47 运行，持续约 131s）

- 客户端 A 成功收到首个 `session/request_permission`（sidecar 日志 09:47:12 的 PermissionRequest hook 与 DB `messages` 中 `actionRequired: toolConfirmation` id `call_00_WZxb344mBTtwG6hsjKYD7919` 均存在）。
- 客户端 B 重连后：`initialize`、`session/load` 均经桥转发；收到若干 `session/update`（会话回放）与 `session/load` 的响应（id=11）；**没有收到 `session/request_permission`**。
- 之后客户端 B 静默等待；约 120 秒后桥/连接关闭（UnexpectedEof），测试失败。sidecar 日志在 `load session request` 与 replay/slash_commands 警告之后没有 `resume`/重发相关活动。
- 证据日志（构建脚手架，不入库）：`.build/eval-v163/e2e-0008-run2.log`（含桥的 `acp-audit` 与测试 `E2E-RX` 记录）、`.build/eval-v163/e2e-sidecar-debug.log`（空，由于日志走 goose 文件日志）、goose-home `data/logs/cli/2026-12-26/20261226_174702.log`（含 `load session request` 与 replay 后的空档）。

## 根因（代码取证）

- `crates/goose/src/acp/server/load_session.rs::handle_load_session` 只在 `awaiting_confirmation && !is_subagent && !already_running` 时调用 `start_resumed_state_machine_turn`；`resend_pending_tool_permissions` 只在 `start_resumed_state_machine_turn` 内被调用（该文件唯一调用点）。
- `already_running` 来自 `self.runs().agent_run_id(&session_id)`，而 `AcpConnection::runs()` 返回 `self.services.runtime.runs`（跨连接共享的 run 注册表）。
- 桥的 linger 故意保持旧 sidecar 连接不关闭，因此旧 prompt run 仍注册在 `runtime.runs` 中 → 新连接的 `session/load` 看到 `already_running == true` → 跳过 `start_resumed_state_machine_turn` → 不重发 pending permission。`awaiting_confirmation` 本身为真（DB 中 `actionRequired` 仍在），不是 pending 提取问题。
- 即使跳过 `already_running` 强行重发，旧连接 `forward_agent_stream` 的事件仍发往旧 `cx`（已断开客户端），新连接也收不到后续；所以这不是一行条件修复，需重新设计重连接管。

## 影响

- 断言「客户端在审批未应答时断线 → 桥保持 600s → 重连 `session/load` 重放待审批 → 批准后继续」在当前 v1.64.0 构建上**不成立**：重连 UI 会看到 `session/load` 成功与历史回放，但**看不到待审批卡片**；prompt 留在原连接直到宽限期结束/桥停止后取消。
- 现有两条 socket 级单测仍通过（桥确实没有向 sidecar 发 FIN / 不透传 Close）；缺的是跨连接重放/接管的上游或桥层实现。

## 可行修复方向（未在本轮实现）

1. **上游方向（#11684）**：让 ACP prompt run 与传输解耦，客户端断开时保留 pending 确认；新连接 `session/load` 在 run 仍 active 时也能向新连接重发待审批，并把该 run 的后续事件路由到新连接（或重新启动可恢复 run 并去重）。
2. **桥层方向**：linger 时缓存完整的待审批请求帧；新客户端重连后让其复用旧 sidecar 连接（或做连接接管），把缓存请求重放给新客户端，并让旧连接后续事件流向新客户端；需处理 UI 重连会重新 `initialize` 的协议细节。
3. **回退选择**：恢复 goose 内 0008 补丁（原先 `Permission::Cancel` → 保留待审批）并评估与上游升级冲突；或如实把该能力标为未交付。

## 当前状态

- 该 ignored 测试保留为可复现用例（默认不跑；设置前述环境变量后运行 `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml real_model_pending_permission_survives_bridge_reconnect -- --ignored --nocapture`）。
- 已在 `docs/specs/attention-queue`、`docs/specs/backend-contract/TECH.md`、`patches/goose/LEDGER.md`、`upstream-triage.md`、`patches/goose/README.md` 记录未闭环状态；修复前不得宣称断线审批重放已交付。

## 修复（2026-12-26 晚，补丁 0080）

初版尝试「取消旧 run 再 resume」失败：取消会把待确认写成 toolResponse，pending 变空（已在 `load_session.rs` 试过并放弃）。最终采用「保留旧 run + 新连接重发待审批 + 事件路由到最新连接」：

- `crates/goose/src/acp/server.rs`：
  - 新增进程级 session→最新 `ConnectionTo<Client>` 映射（`remember_session_client` / `current_session_client`）；`prepare_acp_session`（`session/load`、`session/new`）激活会话时更新；
  - `forward_agent_stream` 每条事件用该会话最新连接发送 `session/update` 等通知；`on_prompt` 结束时的 active-run 更新与 usage 也发给最新连接。
- `crates/goose/src/acp/server/load_session.rs`：`awaiting_confirmation && !is_subagent && already_running` 时不再跳过：用旧 run 的 cancel token 调 `resend_pending_tool_permissions` 把待审批发到新连接；旧 run 不取消，用户应答经共享 `submit_tool_confirmation` 解决其等待，后续事件由 `forward_agent_stream` 路由到新连接。
- 打包为 `patches/goose/0080-pending-approval-reconnect-routing.patch`（capabilityId `acp-extensions`，+53 / -5；补丁数 52→53，私有进程内 38→39）。

## 复测（2026-12-26 18:41，真实 `zoder-deepseek / deepseek-flash`）

- `real_model_pending_permission_survives_bridge_reconnect` 通过：`test result: ok. 1 passed; 0 failed`，14.29s，exit 0。
- 消息序列符合预期：重连 `initialize` → `session/load` → replay `session/update` → **重发 `session/request_permission`**（新连接）→ `session/load` 响应 → 应答 → 后续 `session/update` 包含 `REAL_E2E_OK`。
- 测试断言更新：不再等待旧连接上 prompt 请求 id=3 的响应（它仍回给旧连接），改为断言「应答后」收到的 `session/update` 文本包含工具输出 `REAL_E2E_OK`。
- 与旧 v1.63/v1.64 对照无关；命令策略、v1.64 适配保持通过（见完整 presubmit 记录）。

## 最终状态（2026-12-26）

- 已修复并验证：桥 linger + 补丁 0080 让重连 UI 在 `session/load` 后看到待审批卡片，批准后原 run 继续，事件回到新连接。
- 不再宣称「未闭环」；`docs/specs/attention-queue`、`backend-contract/TECH.md`、`upstream-triage.md`、`LEDGER.md`、`patches/goose/README.md` 已同步为已修复并附带 e2e 证据。
