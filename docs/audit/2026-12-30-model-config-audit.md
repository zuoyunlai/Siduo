# 模型配置专项审计报告（2026-12-30）

- 审计对象：`G:\Siduo` @ main `c34f237f`（工作区干净）
- 审计范围：
  - 前端：`ui/src/components/settings/ModelSettings.tsx`、`ui/src/components/onboarding/FirstRunSetup.tsx`、`ui/src/providers.ts`、`ui/src/providerReload.ts`、`ui/src/modelMetadata.ts`、`ui/src/backendModels.ts`、`ui/src/state/store.ts`（provider/model 切换与重连）、`ui/src/App.tsx`（输入框供应商选项）
  - Rust：`apps/desktop/src-tauri/src/provider_models.rs`、`secrets.rs`、`secret_broker.rs`、`goose.rs`（预置与启动环境）、`engine_settings.rs`
  - 补丁与规格：`patches/goose/0041-secret-env-scrub.patch`、`0048-secret-hygiene-bundle.patch`、`0077-mcp-env-user-declared.patch`、`docs/specs/provider-reliability/PRODUCT.md`、`docs/specs/provider-ui/PRODUCT.md`、`docs/specs/differentiation-visibility/PRODUCT.md`
- 审计方式：静态只读精读 + 针对性 grep 核对行号；**本轮未改动代码、未运行测试或构建**。所有行号以审计时 HEAD `c34f237f` 为准。

## 总体结论

**无 P0；P1 2 条。** 主链路设计良好：配置原子写入、路径穿越防护、保留账号与保留环境变量名保护、读取大小上限、拉取模型禁重定向并对错误脱敏、密钥只进 Windows 凭据管理器且由回环 broker 按需提供、预设合并保留用户手改字段、保存与删除均有确认与失败提示。

主要缺口集中在四类：

1. **校验缺失导致静默失效**（`api_key_env` 格式未校验、数值字段与清空语义、Rust 落盘上限）。
2. **凭据与请求目标未绑定**（`fetch_provider_models` 可把已存密钥发往任意 URL）。
3. **预置数据多处重复且已漂移**（上下文上限在 Rust 预置与前端元数据之间不一致）。
4. **首次引导与默认模型管理不到位**（无法在向导内新建自定义供应商、忽略重连失败、默认模型只存 localStorage）。

## 问题清单（按严重度）

### P1（2 条）

1. **P1 · `fetch_provider_models` 把已存密钥发给调用方任意传入的 URL** — `apps/desktop/src-tauri/src/provider_models.rs:853-881`
   - 现象：`resolve_fetch_key` 在 `key` 为空时按 `providerId`/`file` 从凭据管理器取存储密钥，但请求地址使用调用方传入的 `base_url`，二者不做一致性校验；`models_endpoint`（`provider_models.rs:678-710`）也允许明文 `http://` 与任意主机（含本机/内网地址）。
   - 影响：渲染进程任意一次 `invoke("fetch_provider_models", { baseUrl: "http://attacker/...", providerId: "siduo-deepseek" })` 即可外发用户已保存的 API Key；同时构成弱 SSRF 面。
   - 修复：密钥来自存储（非本次输入）时，强制使用该供应商配置里的 `base_url`，不匹配直接拒绝；非回环地址强制 `https://`；补 Rust 测试覆盖“借来的 key 不能换地址”。
   - **已修复（2026-12-30）**：`fetch_provider_models` 经 `resolve_fetch_target` 校验存储密钥只能发往供应商保存的 `base_url`（仅忽略末尾 `/`），`models_endpoint` 对非回环 `http://` 拒绝；测试 `borrowed_key_only_goes_to_the_providers_saved_endpoint`、`requires_https_for_non_loopback_model_endpoints`。

2. **P1 · `api_key_env` 未校验格式，保存成功但运行时永远取不到密钥** — `provider_models.rs:290-301`、`provider_models.rs:397-448`、`apps/desktop/src-tauri/src/goose.rs:818-824`、`patches/goose/0048-secret-hygiene-bundle.patch:265-270`、`patches/goose/0041-secret-env-scrub.patch:10,27`
   - 现象：保存只检查非空与保留名单；但 goose 侧 `broker_secret` 只接受 `[A-Za-z0-9_]` 的名称，否则返回 `None`。`SIDUO_SECRET_ENV_NAMES` 用逗号拼接后在补丁里按逗号 split，名称含逗号还会污染子进程清洗名单。UI 的 `validate()` 同样只判空（`ui/src/components/settings/ModelSettings.tsx:345`）。
   - 影响：填 `MY-KEY`、`MY KEY` 或带逗号的名称可保存成功、密钥也写入凭据管理器，但对话时 provider 收不到 Key，只能得到 401/鉴权错误，无任何提示。
   - 修复：前后端统一强制 `^[A-Za-z_][A-Za-z0-9_]*$`；`all_env_names` 去重；补正反测试。
   - **已修复（2026-12-30）**：Rust `valid_api_key_env` 与 UI `validate()` 统一校验 `^[A-Za-z_][A-Za-z0-9_]*$`，错误文案进 i18n；测试 `rejects_api_key_env_names_the_secret_broker_cannot_serve` 与 ModelSettings 的 “rejects API key env names the secret broker cannot serve”。

### P2（9 条）

3. **P2 · 内置预置、前端元数据、环境变量表多处重复且已漂移** — `apps/desktop/src-tauri/src/goose.rs:965-1092`、`ui/src/modelMetadata.ts:64-86`
   - 具体漂移：
     - `qwen-max`：预置 `32768`（`goose.rs:993`）vs 元数据 `131072`（`modelMetadata.ts:77`）。
     - MiniMax 三个模型：预置 `1048576`（`goose.rs:1072-1074`）vs 元数据 `204800`（`modelMetadata.ts:85`）。
     - `moonshot-v1-128k`：预置 `131072`（`goose.rs:1034`）vs 元数据 `128000`（`modelMetadata.ts:83`）。
   - 供应商清单至少复制在 5 处：`goose.rs` `PROVIDER_PRESETS`、`secrets.rs:9-16` `PROVIDERS`、`provider_models.rs:64-80` `PRESETS` + `BUILTIN_API_KEY_ENVS`、`ui/src/providers.ts:35-140`、`ui/src/modelMetadata.ts`。`ui/src/providers.ts` 的 `PROVIDERS`/能力画像已无产品代码消费，仅剩测试引用（`providers.test.ts:16-23`）；`docs/specs/provider-ui/PRODUCT.md` 仍写“五家 provider + 能力徽标”，与当前六家、无徽标的 ModelSettings 不一致。
   - 修复：以一份清单（如 `ui/src/settings/providers.json`）作为唯一来源，驱动/校验 Rust 预置与 TS 元数据；加一致性测试与 `check-specs` 校验；删除或归档死目录与过期规格。

4. **P2 · UI 数值字段缺校验：静默丢弃或暴露 serde 原始错误** — `ui/src/components/settings/ModelSettings.tsx:339-355`、`:399-410`、`:93-117`
   - 现象：`validate()` 只校验上下文上限；超时、重试次数、退避初始值/上限直接 `Number(...)` 发送：
     - 输入 `abc` → `NaN` → JSON 序列化为 `null` → Rust 视为 `None` 并保留旧值，用户以为改了实际没改。
     - 输入 `-1` / `1.5` → serde 反序列化 `u64` 失败，界面显示英文 serde 报错。
     - 表单留空 → 发送 `null`，而 Rust `save_to_dir`（`provider_models.rs:525-539`）对 `None` 不写也不删，**已保存的超时/重试值无法清除**；`draftFrom` 用真值判断（`ModelSettings.tsx:107-114`），`0` 与缺失混淆。
   - 修复：UI 校验整数范围与 `初始退避 ≤ 上限`；Rust 支持显式清空（删除键，参照 `thinking_preservation_format` 的 `Some("")` 模式）；补双端测试。

5. **P2 · Rust 输入校验与落盘上限缺口** — `provider_models.rs:270-326`、`:450-543`
   - 现象：`validate_input` 不检查 `context_limit > 0`、超时/重试/退避范围、初始退避与上限关系；`save_to_dir` 不限制模型数量与输出文件大小（只有读取端 1 MiB 上限 `provider_models.rs:90`），IPC 传入超大模型列表会写出超限文件，之后 `list_providers` 读取失败跳过，供应商从界面“消失”；模型名只 `trim` 判空却写入未 trim 的值（`provider_models.rs:360`）。`overwrite_invalid`（`:476-486`）覆盖损坏文件前不备份。
   - 修复：校验上下文上限、各数值范围与关系、模型数量与序列化大小上限；写入前统一 trim；覆盖损坏文件前备份为 `.corrupt`。

6. **P2 · Rust 命令错误为中文硬编码，英文界面直接显示中文** — `provider_models.rs:98,103,273,279,282,298,312,321,384,388,465,473,483,516,555,565`；UI 直接展示 `error.message`（`ModelSettings.tsx:152-154,259-261,443-445`）
   - 现象：违反 CLAUDE.md「不要在 Rust 里拼用户可见文案」；英文模式下“供应商 ID 已存在”“环境变量名已被 X 使用”等原样中文显示。
   - 修复：Rust 返回结构化错误码 + 参数（如 `provider_id_exists`），UI 经 `t()` 映射；`ui/src/errors.ts` 已有错误归类机制可扩展。

7. **P2 · 输入框供应商下拉没有按“已配置密钥”过滤** — `ui/src/App.tsx:646-663`、`ui/src/App.tsx:1110-1114`、`ui/src/providers.ts:221-230`
   - 现象：变量名为 `configuredProviderIds`，实际取 `list.map(p => p.id)`。`list_model_providers` 返回全部预置（无论 `hasKey`），过滤等于没有；用户可选未配置 Key 的供应商，发送后才报鉴权错误。
   - 修复：用 `hasKey === true`（并始终保留当前正在使用的）构建集合；或明确允许选择未配置项，并在选项中标注“未配置密钥”。

8. **P2 · 损坏/不可解析的供应商文件被静默跳过** — `provider_models.rs:233-252`（`continue` 于 `:240-248`）
   - 现象：读失败、JSON 坏、缺 `name` 都不记日志、不出现在列表，用户看不到也删不掉，凭据可能成孤儿。历史审计 M6（`docs/audit/src-tauri-core-2026-12-06.md:172`）只修了写入原子性，读取侧仍如此。
   - 修复：`list_providers` 返回 `invalid` 条目（文件名 + 原因）供 UI 展示/删除/覆盖确认；至少 `log_error!`；诊断包带上。

9. **P2 · 删除供应商先清 Key 再删文件，删文件失败会留下无密钥的供应商** — `provider_models.rs:582-601`
   - 现象：为修复“先删文件失败导致 Key 残留”改为先清 Key；若 `remove_file` 失败（文件被占用/只读），配置仍在但 Key 已被不可恢复地清除。
   - 修复：先原子改名文件为 `.deleting`，再清 Key，最后删临时文件；清 Key 失败则回滚改名。

10. **P2 · 首次配置引导与 FR-006 / AC-006 有差距** — `ui/src/components/onboarding/FirstRunSetup.tsx:119-180`
    - 现象：
      - 只能从已有供应商里选，向导内无法新建自定义供应商，与 `docs/specs/differentiation-visibility/PRODUCT.md:38`「选择内置或自定义 provider」不符。
      - `saveProviderAndContinue` 调用 `reloadAfterProviderChange()`（`:162`）但忽略返回值；重连失败也直接进入下一步。
      - “测试连接”拉回的模型列表直接作为默认模型选项，但 `confirmModel` 只写 localStorage（`saveLastModel`，`:176-180`），不写回供应商配置；若模型不在供应商 JSON 目录中，下次创建会话时 `modelAvailable` 会过滤掉它，选择静默失效。
    - 修复：向导增加新建自定义供应商入口（复用 ModelSettings 编辑器或抽共享组件）；处理 reload `failed` 结果并允许重试；默认模型只能从供应商已保存目录中选，或把拉取到的模型按“拉取模型→添加”逻辑写回配置。

11. **P2 · 默认供应商/模型不受设置页管理，只在 localStorage，容易落到未配置的 DeepSeek** — `goose.rs:8-9,797-798,962-963`、`ui/src/state/store.ts:3150-3178,4516-4531`、`ui/src/providers.ts:176-218`
    - 现象：goose 启动固定 `GOOSE_PROVIDER=siduo-deepseek`、`GOOSE_MODEL=deepseek-flash`（环境变量覆盖 `config.yaml`）；会话默认值靠前端 `saveLastProvider`/`saveLastModel`（localStorage）。用户若只在模型设置页配了 Qwen 的 Key，首次新建会话仍默认 DeepSeek → 鉴权失败；清缓存/换机器后也丢失。
    - 修复：默认 provider/model 落到 Rust 侧设置（与 `backends.json` 或新 settings 文件），ModelSettings 增加“默认模型”区域，localStorage 降级为缓存；默认 provider 无 Key 时自动落到首个已配置供应商并提示。

### P3（5 条）

12. **P3 · `save_model_provider` 更新路径允许改 ID → 孤儿密钥** — `provider_models.rs:456-489`、`provider_models.rs:198`
    - 现象：带 `original_file` 保存时未校验 `input.id` 与文件/原 `name` 一致；通过 IPC 可把 `a.json` 的 `name` 改成 `b`，`key_account` 随之从 `a` 变 `b`，原密钥成孤儿、新账号无密钥。UI 禁用 ID 只是前端约束。`validate_api_key_env` 的 `editing_short` 优先按 `id` 查预设名（`provider_models.rs:408-414`），复制出来但保留内置 `name` 的文件会走偏。
    - 修复：更新路径拒绝 ID 变更（或显式迁移密钥）；`editing_short` 只按文件判断。

13. **P3 · 保存按钮无并发保护、编辑无未保存确认** — `ModelSettings.tsx:866-872`
    - 现象：`save()` 无 `saving` 状态，连点两次会并发 `save_model_provider`、`set_model_provider_key`、`reloadAfterProviderChange`（第二次可能返回 `deferred` 并覆盖提示）；切换供应商/取消不提示未保存改动。
    - 修复：`saving` 禁用按钮；dirty 检测与取消确认。

14. **P3 · 引擎设置中 TYPESAFE 模型相关项校验偏弱** — `apps/desktop/src-tauri/src/engine_settings.rs:168-211,214-235`
    - 现象：`TYPESAFE_BASE_URL` 只判 `http(s)://` 前缀，允许明文 http 与 `user:pass@`，而请求会带 `TYPESAFE_API_KEY`；`update_setting_content` 把值原样写成 `KEY: value`，模型名含 ` #` / `: ` 等字符可破坏 YAML 语义（控制字符已拦，但 `#`、引号、冒号未处理）。
    - 修复：用 `url` crate 解析、非回环强制 https、拒绝 userinfo；写 YAML 时按需加引号或拒绝特殊字符。

15. **P3 · Windows 保留设备名未拦截** — `provider_models.rs:270-280`（新供应商 `provider_path` 拼接 `:328-334`）
    - 现象：ID 正则允许 `CON`/`NUL`/`COM1` 等，新建 `CON.json` 触发 Windows 设备名行为，只得到 OS 原始报错。建议与 `snapshots.rs` 口径一致，拒绝保留设备名。

16. **P3 · 旧 `providers.ts` 目录与 `provider-ui` 规格漂移** — `ui/src/providers.ts:35-140`、`docs/specs/provider-ui/PRODUCT.md`
    - 现象：`PROVIDERS`、`ProviderCapabilities`、`ProviderReliability` 只剩测试引用；规格 FR-001/AC-001/AC-008（设置页能力徽标、五家 provider）在当前实现中已不存在。
    - 修复：同步修订 `provider-ui` 规格并删除死代码，或在 ModelSettings 中恢复能力展示；纳入 `check:specs` 与测试引用核对。

## 进一步优化改进建议

1. **供应商清单单一事实源**：一份 `providers.json`（可与 `ui/src/settings/engine.json` 同目录）同时驱动 Rust 预置、TS 元数据、能力/可靠性画像与文档；增加生成/校验脚本与双端一致性测试，杜绝上下文上限漂移。
2. **前后端校验对齐表**：合法环境变量名、URL scheme/https、整数范围、模型名唯一、上下文上限做成共享用例（Rust 表格测试 + Vitest `it.each`），避免两边各写一半。
3. **独立的“测试连接”命令**：区分“拉取模型列表”与“用当前 key/baseUrl 发最小请求验证鉴权”，返回延迟与错误分类（401/网络/证书）；ModelSettings 与 FirstRunSetup 复用。
4. **更多供应商形态**：当前仅支持自定义 OpenAI 兼容端点。可加常用模板（OpenRouter、SiliconFlow、本地 Ollama 无 Key、Azure OpenAI deployment / `api-version` 路径），并在 `models_endpoint` 处理 Azure 等非标准 `/models` 路径；本地回环明文连接需显式提示。
5. **配置导出/导入与恢复默认**：自定义供应商 JSON 导出/导入（不含 Key）、单个供应商“恢复预置默认”、删除前自动备份；与损坏文件恢复入口配套。
6. **缓存与性能**：`env_key` 每次 broker 请求都会 `list_providers()`，而 `list_providers` 为算 `has_key` 逐项读凭据管理器，随后 `key_for` 再读一次。可缓存供应商列表（save/delete 失效）并只查目标供应商的 Key，减少每次模型请求的 keyring 往返。
7. **安全细节**：Rust 侧密钥读取后尽快清零（`zeroize`）；`set_model_provider_key` 校验 key 非空白；对“借存储密钥拉取模型”的请求记录审计（只记供应商名与主机，不记值）。
8. **错误可翻译化**：模型配置相关 Rust 错误改为错误码，UI 统一走 `t()`，顺带消除英文界面里的中文与 serde 原文。
9. **模型目录元数据维护**：补 `deepseek-chat` 与 GLM/Kimi 新模型等常见 ID；模型行展示上下文上限来源（接口返回 / 本地建议 / 手动）；支持 `supports_vision`、`request_params` 等手改字段的只读展示（写回已由 `merge_models` 保留，`provider_models.rs:1048-1072`）。
10. **测试补强**：Rust 补 `validate_input` 各边界（环境变量格式、上下文 0、退避关系、超大模型列表）、借钥换 URL 拒绝、删除失败回滚、损坏文件上报；UI 补校验错误展示、超时清空、保存并发、删除失败、默认模型落盘；e2e 加“新增自定义供应商 → 立即在输入框出现并可对话”。
11. **默认模型体验**：ModelSettings 增加默认供应商/模型设置并与会话默认值打通；保存供应商后若当前默认模型被删除，自动回落到该供应商第一个模型并提示。

## 修复进展（2026-12-30）

- P1-1、P1-2：已修复（见上文各条“已修复”说明）。
- P2-3 预置/元数据漂移：已修复。`modelMetadata.ts` 对齐预置（`qwen-max` 32768、`moonshot-v1` 131072、MiniMax 1048576）；新增 `scripts/check-provider-presets.mjs` 及测试并接入 `scripts/presubmit.ps1`，校验 goose 预置、`provider_models.rs`、`secrets.rs` 与 `modelMetadata.ts` 一致；无调用的 `ui/src/providers.ts` 目录已删除（见 P3-16）。
- P2-4 数值校验与清空：已修复。Rust 校验超时/重试/退避范围与初始≤上限，并把 `None` 作为“删除该键”；UI `validate()` 增加整数范围校验，上下文上限只接受正整数；新增 Rust/UI 测试。
- P2-5 落盘上限与输入整理：已修复。Rust 校验上下文上限 > 0、模型数量 ≤ 500、序列化输出 ≤ 1 MiB，模型名写入前 trim，覆盖损坏文件前备份为 `.corrupt`。
- P2-6 Rust 错误文案：已修复。`provider_models.rs` 改为返回 `siduo.provider.<code>\u001f<detail>`，新增 `ui/src/providerErrors.ts` 做中英文映射，ModelSettings 与 FirstRunSetup 统一经 `providerErrorText` 展示；Rust/UI 测试覆盖。
- P2-7 输入框供应商过滤：已修复。新增 `configuredProviderIds` 仅保留 `hasKey === true` 的供应商，App 输入框下拉按此过滤（当前供应商始终保留）。
- P2-8 损坏供应商文件：已修复。新增 `list_invalid_model_providers` / `delete_invalid_model_provider` 命令（仅允许删除非内置的损坏文件）并记录日志；ModelSettings 显示损坏文件、原因与删除入口。
- P2-9 删除顺序回滚：已修复。删除时先把文件改名为 `.deleting`，清 Key 失败则改回原文件并返回错误；新增键环失败注入测试。
- P2-10 首次引导：已修复。向导内可新建自定义供应商；重连失败保留在供应商步骤并提示可重试；测试连接只反馈结果，默认模型只列出供应商已保存的模型目录。
- P2-11 默认供应商/模型：已修复。新增 Rust 存储与 `get_default_model` / `set_default_model` 命令（校验供应商与模型存在）；store 切换时写入，App 启动时回填 localStorage；默认供应商无 Key 时自动落到首个有 Key 的供应商并提示；ModelSettings 增加“默认模型设置”区域。
- P3-12 更新路径防改 ID：已修复。带 `original_file` 保存时要求现有 `name` 与提交 ID 一致（否则返回 `id_change_unsupported`），`validate_api_key_env` 的预设归属只按文件判断；新增测试。
- P3-13 保存并发与未保存确认：已修复。保存期间禁用保存按钮并忽略重复调用；编辑状态保存基线，取消时有改动（含已输入密钥）弹出“放弃未保存的更改？”确认；新增 UI 测试。
- P3-14 引擎设置 URL/YAML 校验：已修复。`TYPESAFE_BASE_URL` 改用 `url` 解析，拒绝非回环 `http://` 与内嵌凭据；所有设置值拒绝会改变 YAML 语义的 `#`、`: ` 与 YAML 指示符开头；复用 `host_is_loopback`；补测试。
- P3-15 Windows 保留设备名：已修复。`CON`/`PRN`/`AUX`/`NUL`/`COM1-9`/`LPT1-9`（不区分大小写）作为供应商 ID 时返回 `id_reserved_name`。
- P3-16 死目录与规格漂移：已修复。删除 `ui/src/providers.ts` 中无调用的六家能力目录及测试，更新一致性脚本；重写 `docs/specs/provider-ui/PRODUCT.md` 与 `TECH.md` 以匹配当前实现（六家 + 自定义、broker 按需取钥、错误码、默认模型、损坏文件与删除回滚）。

验证（单独执行，未跑完整 `presubmit.ps1`，因司舵进程持有 sidecar 导致脚本要求先关闭应用）：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（1164 通过 / 0 失败 / 10 忽略）、`npm --prefix ui test -- --run`（2495 通过 / 3 跳过）、`npm --prefix ui run build`、`node scripts/check-i18n-visible.mjs`、`node scripts/check-provider-presets.mjs`、`node scripts/check-specs.mjs`、`node scripts/check-doc-facts.mjs`、`node scripts/check-model-surface.mjs --strict` 及对应脚本测试均通过。


## 进一步优化改进建议落实（2026-12-30）

1. **供应商清单单一事实源**：已落实。新增 `ui/src/settings/providers.json` 承载六家预置 JSON、环境变量、展示元数据与模型能力；`goose.rs`、`provider_models.rs`、`secrets.rs` 与 `ui/src/modelMetadata.ts` 由该清单驱动，`scripts/check-provider-presets.mjs` 改为校验清单完整性并禁止旧手写目录回流。
2. **前后端校验对齐表**：已落实。新增 `ui/src/settings/providerValidationCases.json`，Rust `validation_rules()` 与 UI `providerValidation.ts` 共用数值边界/上限与环境变量/端点用例，双端测试均读取同一份 JSON。
3. **独立“测试连接”**：已落实。新增 `test_model_provider_connection` 返回 `ok/latencyMs/status/errorKind/modelCount`，分类 `unauthorized/timeout/tls/network/invalid_response/response/http`；ModelSettings 与 FirstRunSetup 均接入，文案经 `providerErrors.ts` 本地化。
4. **更多供应商形态**：已落实。新增 `providerTemplates.ts`（OpenRouter、SiliconFlow、Ollama 本地无需密钥、Azure OpenAI）与 `requires_auth` 支持；`models_endpoint` 支持 Azure deployment 并只保留 `api-version`；回环明文 http 在编辑页显式提示，保存时验证 base URL。
5. **导出/导入、恢复默认、删除前备份**：已落实。新增 `export_model_providers`（不含密钥）、`import_model_providers`（先校验后落盘，已存在 ID 跳过计数）、`reset_model_provider`（恢复清单预置并写 `.bak`）；删除供应商前自动写 `.bak`；ModelSettings 提供对应按钮与粘贴导入面板。
6. **缓存与性能**：已落实。`env_key`/`all_env_names` 使用元数据缓存（不逐项读凭据管理器），保存/删除/导入/恢复默认时失效；broker 只对目标供应商查一次凭据。
7. **安全细节**：已落实。引入已在依赖树中的 `zeroize`，凭据读取与借出的密钥使用 `Zeroizing`；`set_model_provider_key` 拒绝空白密钥（`key_required`）；借存储密钥拉取模型时经 `audit::record_method` 记录供应商与主机（不含值）。
8. **错误可翻译化**：已在 P2-6 落实（结构化错误码 + `providerErrors.ts` 中英文映射）。
9. **模型目录元数据维护**：已落实。内置模型元数据由清单生成，另补 `deepseek-chat`/`deepseek-reasoner`/`glm-4.6`/`kimi-k2.5`；模型行显示上下文上限来源（接口返回 / 本地建议 / 手动），并只读展示 `supports_vision`、`request_params` 等手改字段。
10. **测试补强**：已落实。Rust 补测试连接分类、Azure 端点、导出/导入、恢复默认/备份、共享校验用例、元数据缓存相关路径、零化密钥/空白密钥、手改字段；UI 补测试连接、模板、导入导出、恢复默认、删除失败、默认模型回落与持久化、工具来源展示；新增 e2e `ui/e2e/provider-settings.spec.ts`（新增自定义供应商 → 输入框出现 → 可对话），并扩展 `fake-agent.mjs` 与 `desktop-ipc.ts` 的模型设置命令 mock。
11. **默认模型体验**：已落实。ModelSettings 增加默认供应商/模型设置；默认供应商/模型被删除或模型被移除后自动回落到可用供应商/第一个模型并通过 `set_default_model` 持久化、显示状态提示；修复了首次无本地缓存时误用 `modelId: null` 覆盖 Rust 默认值的问题。

验证（2026-12-30 本轮）：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（1179 通过 / 0 失败 / 10 忽略）、`npm --prefix ui test -- --run`（2521 通过 / 3 跳过）、`npm --prefix ui run build`、`node scripts/check-provider-presets.mjs` 与测试、`node scripts/check-i18n-visible.mjs`、`node scripts/check-specs.mjs`、`node scripts/check-doc-facts.mjs`、`node scripts/check-model-surface.mjs --strict`、新 e2e `ui/e2e/provider-settings.spec.ts` 均通过。全量 `npx playwright test` 63 通过 / 1 失败：`external-backend.spec.ts` 的“desktop-only settings explain browser mode”失败系 base 上 server-web-mode 已放开 Agent 设置、但该用例仍期待旧浏览器提示，与本次改动无关。

## P2-3 余量收敛（2027-01-01）

- 5 处重复中四处（`goose.rs`、`provider_models.rs`、`secrets.rs`、`modelMetadata.ts`）此前已由 `ui/src/settings/providers.json` 驱动；本轮收掉遗漏的两处副本：`scripts/skill-trigger-eval.mjs` 的 `PROVIDER_PRESETS`（原先把所有模型统一写 `131072`，使 DeepSeek 与 MiniMax 建议值偏离一个数量级）与 `scripts/run-provider-matrix.ps1` 的供应商表，均改为从清单读取。
- 上下文上限按官方文档复核并把依据写进 `docs/specs/provider-ui/TECH.md`：MiniMax 三个模型与 `qwen-plus` 依官方值改为 `1000000`；`qwen-max` 32768、`kimi-k2-0711-preview` 与 `moonshot-v1-128k` 131072 维持；`deepseek-flash`/`deepseek-v4-pro` 保留 1048576 但标注精确值未确证；`glm-4-plus` 与豆包 `ep-xxxxxxxx` 标注来源缺失。
- `scripts/check-provider-presets.mjs` 增加评测脚本预置与清单的运行时逐模型比对，并断言两个评测脚本仍读清单；`check-provider-presets.test.mjs` 补 3 条漂移检测。
