# ACP 会话恢复（session/resume） — Tech

- 关联 `PRODUCT.md`：`docs/specs/acp-session-resume/PRODUCT.md`

## 现状代码

- `ui/src/acp/connection.ts`：`AcpConnection` 只有 `loadSession`（:123、:511 调用 `session/load`）；`initialize` 已保存握手 `handshake`（:437、:459-477），`agentCapabilities` 里的 `sessionCapabilities.resume` 未使用。
- `ui/src/state/store.ts`：恢复既有会话有三处加载调用——`openSession`（:4183）、重连（:1188）、非当前会话取条目 `loadSessionItems`（:4087）。`openSession` 依赖回放重建视图（`openReplayCaptures`，:4174-4206），`loadSessionItems` 用 `replayCaptures` 收集回放。
- 进程内视图快照 `ui/src/state/sessionSnapshots.ts`（仅内存，最多 8 个），跨重启无本地转录持久化；`ui/src/transcripts.ts` 只做压缩归档，不是实时存储。
- SDK：`@agentclientprotocol/sdk/unstable` 提供 `methods.agent.session.resume`（`session/resume`）与 `ResumeSessionRequest/Response` 类型（`sessionCapabilities.resume?: SessionResumeCapabilities | null`）。
- 兼容性基线：`docs/compatibility/acp-backends.md` 方法表未列 `session/resume`。

## 方案要点

- `connection.ts`：`AcpConnection` 新增可选 `resumeSession?(sessionId, cwd, mcpServers)`；实现调用 `conn.agent.request(methods.agent.session.resume, ...)`，请求体与 `loadSession` 对齐（`sessionId/cwd/mcpServers` + 标准 systemPrompt 条件），返回 `ResumeSessionResponse`（FR-002）。
- `store.ts`：新增内部函数 `sessionRestoreMethod()`：`loadSession === true` → `"load"`；否则 `sessionCapabilities?.resume != null` → `"resume"`；否则 `"load"`（保留既有错误路径）（FR-001、NFR-002）。
- `openSession`：先读恢复方法；resume 时不建立 `openReplayCaptures`、不执行回放替换，保留快照视图；调用 `resumeSession` 后仍做 `modes`/`configOptions` 探针记录、状态落盘与既有 `_meta` 回退（FR-003、FR-004）。
- 重连路径：resume 时不 `set({ items: [] })`，调用 `resumeSession`；失败沿用现有 catch（置 error + 快照还原）（FR-005、FR-006）。
- `loadSessionItems`：resume-only 时不再期待回放；调用 `resumeSession` 并返回 `[]`（导出路径无本地历史可用，不报错）（FR-003）。
- 兼容性文档：`docs/compatibility/acp-backends.md` 方法表增加 `session/resume` 行、降级规则说明 resume-only 恢复；§8 记录未实测项（真实 resume-only 后端未在本机实测）。
- 未选方案：不优先用 resume 替代同时支持 load 的后端（会失去回放，跨重启历史不可见）；不在本规格做本地转录持久化（范围更大、另立规格）。

## 宪法检查

- [x] I. 规格先行：PRODUCT 已写恢复方法选择、无回放保留视图、失败行为与边界。
- [x] II. 验证门禁：新增 `sessionResume.test.ts` 与 `connection.test.ts` 用例；跑 ui 测试与 build、check:specs、可跑的 presubmit 部分。
- [x] III. 安全边界：不改变密钥、路径、命令权限；不新增网络面。
- [x] IV. 补丁与依赖：不新增依赖、不改 goose 补丁。
- [x] V. 许可证与来源：只按 ACP SDK 类型与上游文档实现，无外部源码复制。
- [x] VI. 界面与文案：无新增用户可见文案/界面；错误沿用既有展示。
- [x] VII. 简单优先与可回滚：只加一个可选方法与一个选择分支；回滚即还原几个文件。

## 风险

- 跨重启历史不可见：resume 不回放且司舵无本地转录持久化；重启后首次打开该会话为空视图（会话上下文仍在后端）。已在 PRODUCT 非目标/假设中显式说明，后续可用本地转录存储补齐。
- `session/resume` 的响应字段（modes/configOptions）形状依赖 SDK 类型与后端实现；未声明字段时按现状容忍。
- 对同时声明 load 与 resume 的后端始终走 load，避免行为回退；若未来某后端两项都支持但 load 有缺陷，需单独评估。
- 真实 resume-only 后端（DeepSeek Harness）未在本机安装实测；仅用 fake 连接验证协议路径（未验证项）。

## 测试

- `ui/src/state/sessionResume.test.ts`：fake 后端覆盖方法选择（load-capable vs resume-only）、视图保留（切换后返回）、resume 响应消费、resume 失败的 error 状态与不新建会话（AC-001/003/004/005）。
- `ui/src/acp/connection.test.ts`：新增 resumeSession 请求形状测试（是否携带 systemPrompt，取决于能力声明）（AC-002）。
- 门禁：`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`、`scripts/presubmit.ps1`（按仓库说明）。

## 回滚

- 全部为前端改动；回滚 = 还原 `ui/src/acp/connection.ts`、`ui/src/state/store.ts`、新增测试、规格与 `docs/compatibility/acp-backends.md`（及规格索引）。无持久化/配置格式变更，无迁移。

## 复杂度跟踪

无（未新增模块、依赖、持久化或抽象；仅一个可选协议方法与一个能力判断分支）。
