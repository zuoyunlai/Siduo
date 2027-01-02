# 多 Provider 切换与 Key 管理 — Tech

- 关联 `PRODUCT.md`：`docs/specs/provider-ui/PRODUCT.md`

## 现状代码

- `apps/desktop/src-tauri/src/provider_models.rs`：供应商配置读写与校验（`custom_providers/*.json`）、已存密钥拉取模型、测试连接（`test_model_provider_connection`）、损坏文件上报与删除、导出/导入（`export_model_providers` / `import_model_providers`）、恢复内置默认（`reset_model_provider`）、删除回滚与 `.bak` 备份、默认供应商/模型存储（`siduo_default_model.json`）、元数据缓存与借钥审计；错误以 `siduo.provider.<code>\u001f<detail>` 返回。
- `ui/src/settings/providers.json`：六家内置供应商的唯一清单（预置 JSON、环境变量、元数据与模型能力），Rust 预置/目录与 `ui/src/modelMetadata.ts` 均由此生成或解析。
- `ui/src/settings/providerValidationCases.json`：Rust 与 UI 共用的环境变量名、URL、数值边界与上限用例；`ui/src/providerValidation.ts` 实现前端校验与回环 http 判断。
- `ui/src/providerTemplates.ts`：新建供应商模板（OpenRouter、SiliconFlow、Ollama 本地无需密钥、Azure OpenAI）。
- `apps/desktop/src-tauri/src/secrets.rs`：服务名 `siduo`（旧 `rustcode` 自动迁移）、内置 provider 短名到环境变量映射、按账号读写/清除凭据、后端环境变量与 token 账号。
- `apps/desktop/src-tauri/src/secret_broker.rs`：只监听 `127.0.0.1` 的回环 HTTP broker，恒时比较 bearer token，按名称返回 `provider_models::env_key`。
- `apps/desktop/src-tauri/src/goose.rs`：首次启动写入预置供应商 JSON（已存在时只补可靠性字段与迁移旧 ID）、注入 broker 环境、`SIDUO_SECRET_ENV_NAMES` 供补丁清洗子进程。
- `apps/desktop/src-tauri/src/engine_settings.rs`：`config.yaml` 引擎设置校验（含 `TYPESAFE_BASE_URL` 的 URL 与 YAML 安全校验）。
- `patches/goose/0041-secret-env-scrub.patch`、`0048-secret-hygiene-bundle.patch`、`0077-mcp-env-user-declared.patch`：goose 侧按需 key 代理与子进程环境清洗。
- `ui/src/components/settings/ModelSettings.tsx`：模型设置页（供应商列表、编辑/新增/删除、拉取模型、思考回放、可靠性参数、损坏文件清理、默认模型设置）。
- `ui/src/components/onboarding/FirstRunSetup.tsx`：首次配置引导（选择/新建供应商、测试连接、选择默认模型、打开工作区）。
- `ui/src/providerErrors.ts`：Rust 错误码与测试连接失败分类到中英文文案的映射。
- `ui/src/providers.ts`：默认供应商/模型的前端缓存、Rust 持久化桥接、按 `hasKey` 过滤输入框供应商选项。
- `ui/src/modelMetadata.ts`：内置模型徽标与上下文上限建议。
- `ui/src/state/store.ts`：`setProvider` / `setModel` 通过 ACP `session/set_config_option` 切换并写入默认值；`reloadAfterProviderChange` 负责重连。
- `scripts/check-provider-presets.mjs`：校验 `providers.json` 清单结构，并确认 Rust 预置/目录、`secrets.rs`、`modelMetadata.ts`、`scripts/skill-trigger-eval.mjs` 与 `scripts/run-provider-matrix.ps1` 都由该清单驱动（其中评测脚本经运行时逐模型比对，不复用文本断言）。

## 方案要点

- 凭据以内置 provider 短名或自定义 ID 为 account 写入系统凭据管理器；未知、保留账号、Windows 保留设备名直接拒绝（FR-002、NFR-001）。
- sidecar 启动只带 broker 地址/令牌与环境变量清洗名单；goose 在 `get_secret` 需要时向 broker 取 Key（FR-003、AC-003）。
- 保存后通过 `restart_backend` + soft reconnect 自动生效；进行中回合或审批时由定时器轮询延后；失败保留配置并提示（FR-005）。
- 会话内切换走 ACP 配置项，响应与 `config_option_update` 通知覆盖本地状态；输入框选项按 `list_model_providers` 的 `hasKey` 过滤（FR-006）。
- 默认供应商/模型写入 `siduo_default_model.json`，切换时同步更新，启动时回填 localStorage；默认供应商无 Key 时切换到首个带 Key 的供应商并 toast 提示（FR-008）。
- 供应商保存做全量校验：环境变量名 `^[A-Za-z_][A-Za-z0-9_]*$`、数值范围、初始退避 ≤ 上限、上下文上限 > 0、模型数 ≤ 500、输出 ≤ 1 MiB；`None` 删除对应 JSON 键；损坏文件覆盖前备份 `.corrupt`（FR-010）。
- 删除供应商先把文件改名为 `.deleting`，清 Key 失败则改回原文件（FR-010）。
- 拉取模型：用户输入的 Key 可访问任意 https 地址（回环允许 http）；从凭据借出的 Key 只允许发往该供应商保存的 `base_url`；禁重定向、响应 2 MiB 上限、错误脱敏（NFR-001）。
- 预置与元数据由 `ui/src/settings/providers.json` 单一清单驱动，`scripts/check-provider-presets.mjs` 在 presubmit 中校验清单完整性且不存在旧的手写目录；评测脚本（`skill-trigger-eval.mjs`、`run-provider-matrix.ps1`）从同一清单读取供应商与模型，守卫脚本会把评测脚本导出的预置与清单逐模型比对，写死第二份清单即失败（FR-009、FR-014）。
- 测试连接复用 `resolve_fetch_target`（借钥绑定保存地址）与 `models_endpoint`，返回耗时/状态/模型数/失败分类；失败分类不构成结构化错误码（FR-011）。
- 模板与 `requires_auth`：本地 Ollama 模板 `requires_auth=false`，可无密钥保存；Azure 部署路径映射到 `/openai/models` 并只保留 `api-version`；`validate_input` 通过 `models_endpoint` 拒绝明文远程 `http://`（FR-012）。
- 导出只输出 `ProviderSummary` 的非密钥字段；导入先校验全部条目再落盘，已存在的同 ID 记入 `skipped`；恢复默认与删除前写入 `.bak`（FR-013）。
- 借钥与密钥读取使用 `zeroize::Zeroizing`，`set_model_provider_key` 拒绝空白密钥，借钥请求写入 `audit` 方法记录（只含供应商与主机）（NFR-001）。
- 供应商元数据按目录缓存并在保存/删除/导入/恢复默认后失效；broker 的 `env_key` 不再逐项读取所有凭据，只查询目标供应商账号。
- 模型汇总包含 `extra_fields`（除已知键外的手改字段名），UI 只读展示；页面按拉取来源标记上下文上限来源，并在默认供应商/模型被删除后自动回落并提示（FR-014）。
- 未选方案：把 Key 写进 provider 配置文件或前端存储；两者都会扩大泄露面。

## 内置模型上下文上限依据

`context_limit` 只在 `ui/src/settings/providers.json` 写一次，其余层派生（FR-009）。下表是每个值的依据，核对于 2027-01-01；标「来源缺失」或「未确证」的表示没有可引用的官方页面，保留现值但不视为事实保证，取得官方数据后再改。

| 模型 | `context_limit` | 依据 | 状态 |
| --- | --- | --- | --- |
| `deepseek-flash`、`deepseek-v4-pro` | 1048576 | DeepSeek 官方定价页只标称上下文 1M，未给精确 token 数（<https://api-docs.deepseek.com/zh-cn/quick_start/pricing/>） | 未确证：按 1024×1024 取整 |
| `qwen-max` | 32768 | 阿里云百炼 qwen-max：上下文长度 32768（<https://help.aliyun.com/zh/model-studio/qwen-max>） | 已确证 |
| `qwen-plus` | 1000000 | 阿里云百炼 qwen-plus：上下文长度 1000000（<https://help.aliyun.com/zh/model-studio/qwen-plus>） | 已确证 |
| `glm-4.5` | 131072 | GLM-4.5 为 128K 上下文，GLM-4.6 才扩到 200K（<https://github.com/zai-org/GLM-4.5>） | 已确证 |
| `glm-4-plus` | 131072 | 官方模型页只有系列概览，未见上下文数值（<https://docs.bigmodel.cn/cn/guide/models/text/glm-4>） | 来源缺失：沿用 GLM-4 系列的 128K |
| `kimi-k2-0711-preview` | 131072 | Kimi 定价页：`kimi-k2-0711-preview` 上下文长度为 128k（<https://platform.kimi.com/docs/pricing/chat-k2>） | 已确证 |
| `moonshot-v1-128k` | 131072 | Kimi 模型列表：moonshot-v1-128k 上下文长度 128k；FAQ 的输出上限按 `128*1024 - prompt_tokens` 计算（<https://platform.moonshot.cn/docs/intro>） | 已确证 |
| `ep-xxxxxxxx` | 131072 | 豆包预置里是推理接入点占位 ID，实际上限取决于用户部署的模型 | 来源缺失 |
| `MiniMax-M4`、`MiniMax-M3.1-Flash`、`MiniMax-M3` | 1000000 | MiniMax 模型概览：MiniMax-M3 上下文窗口 1,000,000（<https://platform.minimaxi.com/docs/guides/text-generation>）；MiniMax-M3.1-Flash 输入上下文 1,000,000（<https://build.nvidia.com/minimaxai/minimax-m3.1-flash/modelcard>）；MiniMax-M4 为 1M 上下文（<https://arxiv.org/pdf/2612.11484>） | 已确证 |

`ui/src/modelMetadata.ts` 的 `EXTRA_MODELS` 是自定义供应商模型 ID 前缀的本地建议表，不属于内置预置清单；`minimax` 已与预置同源对齐。

### 自定义供应商建议值（`EXTRA_MODELS`）

逐条复核于 2027-01-01。前缀匹配同一值覆盖一整族模型，所以「官方有更大的数」不自动等于「该改」：一族里混着不同上限时取保守值，宁可少给也不要给超。

| 前缀 | `contextLimit` | 依据 | 状态 |
| --- | --- | --- | --- |
| `glm-4.6` | 200000（原 131072） | 智谱 GLM-4.6 模型页：上下文窗口由 128K 扩到 200K（<https://docs.bigmodel.cn/cn/guide/models/text/glm-4.6>）；阿里云百炼同模型标 202752（<https://help.aliyun.com/zh/model-studio/glm-4-6>），取厂商标称的 200K | 已确证，本次校正 |
| `glm-4` | 131072 | GLM-4 系列为 128K；`glm-4-plus` 官方页仍无精确数值（见上表） | 沿用，来源缺失 |
| `kimi-k2.5` | 262144（原 131072） | Kimi 定价页 `kimi-k2.5` 上下文窗口 262,144 tokens（<https://platform.kimi.com/docs/guide/kimi-k2-5-quickstart>） | 已确证，本次校正 |
| `kimi-k2` | 131072 | K2 系列当前为 256K（<https://platform.kimi.com/docs/api/models-overview>），但该前缀同时匹配官方标 128K 的 `kimi-k2-0711-preview`（见上表），改成 256K 会高估它 | 沿用，故意保守 |
| `moonshot-v1` | 131072 | `moonshot-v1-128k` 为 128K，是同族里最大档（见上表） | 已确证 |
| `qwen3` | 131072 | `qwen3-max` 官方为 262,144（<https://help.aliyun.com/zh/model-studio/model-qwen3-max>），但同前缀的开源 qwen3 多为 128K | 沿用，故意保守 |
| `doubao` | 131072 | 火山方舟当前 doubao-seed 系列标 256K（<https://docs.volcengine.com/docs/82379/1330310>），但该前缀同样匹配 32K / 128K 的旧模型，单值无法覆盖 | 沿用，故意保守 |
| `deepseek-chat`、`deepseek-reasoner` | 131072 | DeepSeek 定价页仍列这两个 ID，上下文 128K；官方未给精确 token 数（<https://api-docs.deepseek.com/zh-cn/quick_start/pricing/>） | 沿用，未确证 |
| `claude-3-5-sonnet` | 200000 | Claude 3.5 Sonnet 标称 200K | 沿用，已确证 |
| `claude-opus-5`、`claude-sonnet-5`、`claude-haiku-5` | 200000 | 未取得可引用的官方页面 | 沿用，来源缺失 |
| `gpt-4.1` | 1047576 | OpenAI 模型页 1,047,576 | 沿用，已确证 |
| `gpt-4o` | 128000 | OpenAI 模型页 128,000 | 沿用，已确证 |
| `gpt-5` | 400000 | 未在本轮取得可引用的官方页面 | 沿用，来源缺失 |
| `o3` | 200000 | o3 模型页 200,000 上下文（已于 2026-12-11 退役，保留为历史 ID 的建议值） | 沿用，已确证 |
| `gemini-2.5-pro`、`gemini-2.5-flash` | 1048576 | Gemini 2.5 Pro 上下文窗口 1,048,576（<https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/2-5-pro>） | 沿用，已确证 |
| `minimax` | 1000000 | 与预置清单同源，见上表 | 已确证 |

改动落在 `ui/src/modelMetadata.ts` 与 `ui/src/modelMetadata.test.ts`：只动了两条有官方依据的（`glm-4.6`、`kimi-k2.5`），其余保留原值并标注来源状态，避免把「没查到」写成「已核对」。

## 宪法检查

- [x] I. 规格先行：Key 管理、provider 切换、默认模型与错误码已写入 PRODUCT。
- [x] II. 验证门禁：Rust 内联测试、组件测试、脚本一致性测试与端到端用例覆盖。
- [x] III. 安全边界：Key 只存凭据管理器，按需 broker 取用，借钥绑定保存地址，不回显、不写日志。
- [x] IV. 补丁与依赖：子进程清洗沿用既有补丁，不新增依赖。
- [x] V. 许可证与来源：未复制外部源码。
- [x] VI. 界面与文案：新增文案走 `t()`，中英文成对，Rust 不拼用户可见文案。
- [x] VII. 简单优先与可回滚：复用现有设置页与 ACP 配置项；删除默认模型文件即回到内置默认。

**结论**：无违反。

## 风险

- 凭据管理器某些环境下不可用，`has_key` 会显示为未配置（读取失败与未配置无法区分）；界面按未配置处理。
- provider 返回的配置项结构变化可能让下拉失配，必须以服务端响应为准。
- 浏览器/远程模式无法保存 Key，需要明确提示而不是静默失败。
- 非回环明文 `http://` 在拉取模型与 TYPESAFE 地址上被拒绝；本地回环地址例外。

## 测试

- `provider_models.rs` 内联测试：保存/合并/清理数值、环境变量与保留账号校验、Windows 保留名、更新路径禁止改 ID、拉取模型地址绑定与 https 限制、测试连接分类、Azure 端点、模板所需 `requires_auth`、导出/导入、恢复默认与备份、元数据缓存、零化密钥与空白密钥、错误码、损坏文件扫描与删除、删除回滚、默认模型校验与持久化、大小上限与备份（FR-001 至 FR-014）。
- `ui/src/providerValidation.test.ts`：与 Rust 共用 `providerValidationCases.json` 的环境变量/URL/边界用例与回环 http 判断。
- `engine_settings.rs` 内联测试：设置值、URL 与 YAML 安全校验。
- `secrets.rs` / `secret_broker.rs` 内联测试：环境变量映射、未知 provider 报错、旧凭据迁移、broker 鉴权与常量时间比较。
- `ui/src/providers.test.ts`：默认供应商选择、`configuredProviderIds` 仅保留有 Key 的供应商、默认值缓存（FR-006、FR-008）。
- `ui/src/providerErrors.test.ts`：每个错误码都有中英文文案。
- `ui/src/components/settings/ModelSettings.test.tsx`：列表/编辑/保存、校验失败、并发保存保护、放弃未保存更改确认、损坏文件删除、默认模型修改、外部后端提示。
- `ui/src/components/onboarding/FirstRunSetup.test.tsx`：引导流程、重连失败重试、默认模型仅限已保存目录、新建自定义供应商。
- `scripts/check-provider-presets.test.mjs`：预置/目录/元数据一致性脚本与漂移检测（含评测脚本预置与清单的逐模型比对、矩阵脚本仍读清单）。
- `ui/src/state/provider.test.ts`：切换调用参数、响应覆盖与通知覆盖（FR-006）。
- `ui/e2e/m2.spec.ts`：模型列表切换（SC-002）。
- `ui/src/i18n.test.ts`：新增文案有英文翻译（VI）。

## 回滚

- 移除模型设置页与默认模型区域即回到默认 DeepSeek；移除 `siduo_default_model.json` 清除持久化默认值。
- 已写入的凭据保留在系统凭据管理器，可由用户手动删除。
- 前端缓存缺失时以服务端配置项为准，不会崩溃。

## 复杂度跟踪

无。
