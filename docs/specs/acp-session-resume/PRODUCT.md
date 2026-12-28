# ACP 会话恢复（session/resume）

- ID：`acp-session-resume`
- 状态：已实现
- 关联规格：`docs/specs/external-backend/`、`docs/specs/acp-transcript-fidelity/`
- 来源：本地借鉴报告 `参考/acps-three-projects-borrowing-report.md` §7.4

## 意图

部分标准 ACP 外部后端（如 DeepSeek Harness 官方 ACP 服务器）只声明 `sessionCapabilities.resume`、实现 `session/resume`，不实现 `session/load`。司舵原先打开/重连会话一律调用 `session/load`，这类后端在切换会话、重连、重启后恢复时都会失败。本规格让既有会话按后端握手声明选择恢复方法：优先 `session/load`（带历史回放），缺少 load 能力而声明了 resume 时回退到 `session/resume`（无历史回放）。

## 目标

- 声明 `sessionCapabilities.resume` 且未声明 `loadSession` 的后端，可用 `session/resume` 恢复已有会话，不再因缺少 `session/load` 直接报错。
- 支持 `session/load` 的后端行为不变（仍走 load 与回放）。
- resume 不提供历史回放；司舵不因此清空本地已有视图，也不伪造历史。

## 非目标

- 不为 resume-only 后端做跨重启的本地历史重建/持久化：重启后本地视图快照为空，首次恢复以空视图开始（会话上下文由后端保留）。
- 不改变内置 goose 的恢复路径与回放语义。
- 不在恢复失败时自动新建空会话。
- 不新增界面开关或设置项。
- 不实现 `session/resume` 之外的其它恢复扩展（如 `session/close` 协商）。

## 功能需求

- **FR-001**：恢复既有会话时必须按握手声明的能力选择方法：`agentCapabilities.loadSession === true` → `session/load`；否则 `agentCapabilities.sessionCapabilities.resume != null` → `session/resume`；两者都不满足时保持既有行为（调用 `session/load` 并呈现既有错误）。判断只依据能力声明，不按 agent 名称或版本。
- **FR-002**：`session/resume` 请求必须携带 `sessionId`、`cwd` 与 `mcpServers`；当后端声明标准系统提示能力（与 `session/new` 相同的判定：`systemPromptTransport` 为 `standard`）时，携带与新建会话相同的 `systemPrompt` 指令。不发送 `configOptions`。
- **FR-003**：`session/resume` 没有历史回放：走 resume 恢复时不得清空当前会话已有视图/快照；不得把「没有回放」误判为空会话或替换为空白；不登记回放捕获。
- **FR-004**：resume 响应中的 `modes` 与 `configOptions` 必须被消费（与 load 相同：记录能力探针、更新状态、缺 `configOptions` 时按既有 `_meta` provider/model 回退逻辑尝试设置、保存最后会话与后端模型）。
- **FR-005**：resume 失败时的用户可见行为与 load 失败一致：`status` 置为 `error` 并显示错误消息；重连路径还原快照；不得静默新建会话或清空已有视图。
- **FR-006**：对同一后端，「切换到其它会话再切回」与「恢复当前会话」行为一致：resume-only 后端保留切走前的本地视图（进程内快照）；重连时保留当前视图。
- **FR-007**（2026-12-28 修订）：`session/resume` 的 `mcpServers` 经司舵桥转发时必须与 `session/new`、`session/load` 走同一凭据解析、目标校验与司舵 MCP 注入（`multi-backend` FR-024）；解析、目标校验或授权失败必须拒绝整条 resume 请求并给出可见错误，不得放行原始 `${secret:...}` 占位符或未授权条目；注入幂等（已有司舵 MCP 条目时只刷新令牌，不重复添加）。
- **NFR-001**：不新增依赖、不新增 Tauri/Rust 命令、不改 goose 补丁；`AcpConnection` 的 `resumeSession` 为可选方法，现有测试替身与后端无需实现。
- **NFR-002**：能力缺失或未声明（`undefined`/`null`）时按不支持处理，不得因字段缺失误选 resume。

## 验收标准

- **AC-001**（FR-001）：fake 后端 `initialize` 返回 `loadSession:false` + `sessionCapabilities.resume` 时，`openSession` 调用 `resumeSession` 且不调用 `loadSession`；`loadSession:true`（即便同时声明 resume）的 fake 仍走 `loadSession`。
- **AC-002**（FR-002）：`connection.resumeSession` 发送 `session/resume`，含 `sessionId`/`cwd`/`mcpServers`；声明标准系统提示能力时含 `systemPrompt`，否则不含。
- **AC-003**（FR-003、FR-006）：resume-only 后端打开会话后，本地快照中的既有条目保留；切到其它会话再切回不走回放替换、不被清空，仍以 resume 恢复。
- **AC-004**（FR-004）：resume 响应的 `modes`/`configOptions` 落到状态（含无 configOptions 时既有 provider/model 回退）；响应缺少字段时不报错。
- **AC-005**（FR-005）：resume 拒绝时状态为 `error` 且错误消息可见；不调用 `newSession`；重连场景还原快照。
- **AC-006**（NFR-001、NFR-002）：`npm --prefix ui test -- --run` 通过；不新增依赖、Tauri 命令与补丁文件变更。
- **AC-007**（FR-007）：resume-only 后端的 `session/resume` 携带 `${secret:...}` 时，桥解析为真实值（日志/帧中不出现秘密）；把已授权 MCP 名称改成其他目标时被拒且不注入凭据；司舵 MCP 已存在时不重复添加、令牌刷新；resume 请求未获授权时被拒并显示错误。

## 成功标准

- **SC-001**：resume-only fake 与 load-capable fake 的恢复路径选择各有 1 条自动化测试通过（100% 断言覆盖）。
- **SC-002**：[非构建型] `docs/compatibility/acp-backends.md` 的方法表、降级规则记录 `session/resume` 能力与 resume-only 后端的恢复行为。
- **SC-003**：初始实现改动仅限前端（`connection.ts`、`store.ts`、测试、文档与规格），0 新增依赖、0 新增 Tauri 命令；2026-12-28 审计修订（FR-007）把 `session/resume` 纳入桥层凭据改写与司舵 MCP 注入，白名单同步扩展到 `session/resume`，不新增依赖与 Tauri 命令。

## 不变量

- `session/load` 的后端仍走 load，回放替换预览语义不变。
- 会话恢复失败绝不自动新建空会话。
- 不因 resume 清空本地视图，不把未回放的视图写入回放替换路径。
- 对不支持恢复的后端，既有错误行为不变。

## 假设

- 外部后端按 ACP SDK `AgentCapabilities.loadSession` 与 `sessionCapabilities.resume` 声明能力；未声明即视为不支持。
- resume-only 后端（如 DeepSeek Harness）的 `session/list`、会话标题与历史由后端自行维护；司舵只负责恢复连接与继续对话。
- 跨重启的历史展示不在本规格范围：重启后本地快照为空，首次恢复以空视图开始（可由后续规格做本地转录持久化）。
