# 发行可信：安装包签名脚手架与更新清单

- ID：`release-trust`
- 状态：已实现
- 关联文档：[`docs/signing.md`](../../signing.md)、[`docs/runbook.md`](../../runbook.md) 第 5 节

## 意图

让「这台机器构建出来的安装包到底签没签名、更新清单指向的产物是否存在」成为构建时就能判定的结果，而不是发版之后才由 SmartScreen 或更新失败来告诉我们。

## 目标

- 未签名的安装包只能由显式开关产出，且构建日志与 CI 输出里能看到「未签名」这个状态。
- 缺证书、缺 signtool、缺更新私钥时，失败信息直接说明缺什么、去哪里补。
- `latest.json` 由脚本从产物生成，并由脚本断言清单与产物一致；清单字段沿用 Tauri updater 既有 schema。
- 边界：本规格只管构建与发布脚本、文档和 CI；证书申请、证书托管、SmartScreen 声誉积累不在仓库内解决。

## 非目标

- 不伪造签名，不生成自签名证书冒充正式签名，不做「假装已签名」的状态显示。
- 不引入 minisign 验签实现：仓库没有 Ed25519 依赖，校验止于结构一致性（字段、文件名、URL、签名文本与 `.sig` 文件一致）。
- 不改 updater 端点、公钥或通道语义（仍由 `tauri.conf.json` 与 `updater.rs` 决定）。
- 不做 Windows 之外的签名与「公证」；Windows 没有 macOS 式公证，对应物是时间戳与 SmartScreen 声誉。

## 功能需求

- **FR-001**：`scripts/build-installer.ps1` 在缺少签名凭据时必须失败，失败信息列出缺失的环境变量与显式豁免开关，不得静默产出未签名安装包。
- **FR-002**：`-Unsigned` 是产出未签名安装包的唯一入口；该模式下构建日志必须打印 `signing: unsigned`。
- **FR-003**：构建结束时脚本必须校验安装包 Authenticode 状态：签名模式要求 `Valid` 且有时间戳，未签名模式要求 `NotSigned`，其他结果一律失败。
- **FR-004**：`scripts/sign-artifact.ps1` 提供 signtool 脚手架：`sign /fd sha256 /td sha256 /tr <时间戳地址>` 与 `verify /pa /all`；找不到 signtool 或既无证书指纹又无 PFX 时明确失败。
- **FR-005**：`scripts/build-updater-manifest.ps1` 从 bundle 目录的安装包与 `.sig` 生成 `latest.json`，字段为 `version`、`notes`、`pub_date`、`platforms."windows-x86_64".{signature,url}`。
- **FR-006**：`scripts/check-updater-manifest.mjs` 断言清单与产物一致：版本号等于 `tauri.conf.json`、URL 文件名等于安装包文件名、`signature` 等于 `.sig` 内容且形如 minisign 签名、`.sig` 与安装包都存在且非空。
- **FR-007**：缺更新私钥时 `build-updater-manifest.ps1` 仍写出清单（`signature` 为空）并警告，随后校验脚本必须失败，且失败信息点名缺的是 `TAURI_SIGNING_PRIVATE_KEY` 造成的 `.sig` 缺失。
- **FR-008**：release 工作流缺签名凭据时默认失败；只有显式 `allow_unsigned` 输入且通道不是 stable 时才允许未签名，并输出 `SIGNING: UNSIGNED` 警告标注。
- **NFR-001**：凭据只从环境变量读取，不打印、不落盘、不写进日志或清单。

## 验收标准

- **AC-001**（FR-001）：清空 `SIDUO_WINDOWS_CERT_THUMBPRINT` 与 `SIDUO_WINDOWS_SIGN_COMMAND` 后运行 `scripts/build-installer.ps1`，进程以非零退出并打印两个变量名与 `-Unsigned`。
- **AC-002**（FR-002）：加 `-Unsigned` 运行，日志出现 `signing: unsigned`，且不写入任何签名配置。
- **AC-003**（FR-003）：签名模式下若打包产物未被签名（`Get-AuthenticodeSignature` 为 `NotSigned`），脚本失败并打印实际状态。
- **AC-004**（FR-004）：`scripts/sign-artifact.ps1` 在无签名凭据时失败；找不到 `signtool.exe` 时失败并给出安装 Windows SDK 或 `-SigntoolPath` 的指引。
- **AC-005**（FR-005）：对含 `Siduo_<version>_x64-setup.exe` 与同名 `.sig` 的目录运行生成脚本，得到四个必需字段齐全、URL 指向该文件名的 `latest.json`。
- **AC-006**（FR-006）：把清单里的 `version`、URL 或 `signature` 改成与产物不一致，校验脚本逐项报错并以非零退出；原样产物校验通过。
- **AC-007**（FR-007）：删除 `.sig` 后重新生成清单，生成脚本成功并警告；校验脚本失败，输出包含 `TAURI_SIGNING_PRIVATE_KEY`。
- **AC-008**（FR-008）：release 工作流中签名凭据为空且未给 `allow_unsigned` 时在「Resolve signing mode」一步失败；`allow_unsigned=true` 且通道为 stable 时同样失败。
- **AC-009**（NFR-001）：脚本源码与输出中不含凭据值；`docs/signing.md` 只写变量名与获取方式。

## 成功标准

- **SC-001**：`node --test scripts/updater-manifest.test.mjs`（14 条）与 `node --test scripts/release-workflow.test.mjs`（6 条）全绿，覆盖上列 AC 对应的通过/失败分支。
- **SC-002**：`scripts/presubmit.ps1` 包含新测试步骤，且整体在关闭司舵后通过（2027-01-01 实测）。
- **SC-003**：[非构建型] 真实签名、SmartScreen 首次安装表现与真实证书升级链路需要 Authenticode 证书，本规格不声称已验证，验证清单写在 `docs/runbook.md` 第 5 节。

## 不变量

- 密钥、证书私钥、PFX 密码、更新私钥永不入库、不入日志、不进 `latest.json`。
- 签名配置只经 `bundle.windows`（`certificateThumbprint` / `signCommand` / `timestampUrl`）传给 Tauri CLI，不另建第二套签名通道。
- `latest.json` 字段名与结构不得偏离 Tauri updater 的静态清单 schema（`version`、`notes`、`pub_date`、`platforms.<target>.{signature,url}`）。
- stable 通道不得发布未签名安装包；preview/本地构建的未签名产物必须可被识别为未签名。

## 假设

- 证书由发布者以 OV/EV Authenticode 证书形式提供并装入本机证书存储，或经 `SIDUO_WINDOWS_SIGN_COMMAND` 交给外部签名服务；仓库只消费它。
- Tauri 2 的 updater 签名产物（`.sig`）与 `plugins.updater.pubkey` 已经就位，本规格只补清单生成与一致性断言。
- 发布机有 Windows SDK（含 `signtool.exe`）时才走 `scripts/sign-artifact.ps1`；Tauri 内置签名路径不依赖该脚本。
