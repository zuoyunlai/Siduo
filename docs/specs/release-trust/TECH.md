# 发行可信：安装包签名脚手架与更新清单 — Tech

- 关联 `PRODUCT.md`：`docs/specs/release-trust/PRODUCT.md`

## 现状代码

- `scripts/build-installer.ps1`：构建前端 → 以锁定版本 `@tauri-apps/cli@2.13.0` 打包 NSIS → 把安装包改名为 ASCII 的 `Siduo_<version>_x64-setup.exe`。签名配置只由三个环境变量（`SIDUO_WINDOWS_CERT_THUMBPRINT`、`SIDUO_WINDOWS_TIMESTAMP_URL`、`SIDUO_WINDOWS_SIGN_COMMAND`）拼进临时 `--config` 文件；**变量缺失时静默跳过签名**，产出的包与「签名成功」在日志上无法区分。
- `.github/workflows/release.yml`：`Build installer` 一步要求 `TAURI_SIGNING_PRIVATE_KEY` 并断言 `*.sig` 存在；`Compose updater manifest` 一步用内联 PowerShell 从 `*.exe` + `*.sig` 拼 `latest.json`。清单生成逻辑只存在于 YAML 里，本地无法复用，也没有任何脚本断言清单与产物一致。
- `docs/signing.md`：只有 13 行，写「当前未签名」与三个配置项，没有 signtool 调用、时间戳、验证或失败行为。
- `ui/src/update.ts` + `apps/desktop/src-tauri/src/updater.rs`：读取 `releases/latest/download/latest.json` 与 preview 通道清单；清单缺失或结构不对时前端回退 GitHub API，失败原因被吞掉。
- `docs/runbook.md` 第 5 节：只写「`latest.json`、安装包与签名一起上传」，没有生成/校验命令。

## 方案要点

- 签名门禁（FR-001、FR-002）：`build-installer.ps1` 新增 `-Unsigned`，并把默认语义改为「有凭据就签名，没凭据就失败」；`-Unsigned` 是唯一的未签名入口。失败信息列出两个证书变量、时间戳变量与 `-Unsigned`。
- 构建后校验（FR-003）：沿用系统自带的 `Get-AuthenticodeSignature`（不新增依赖，也不需要 Windows SDK），签名模式要求 `Status -eq 'Valid'` 且 `TimeStamperCertificate` 非空；未签名模式要求 `Status -eq 'NotSigned'`。任一不符即失败，避免「给了指纹但实际没签上」。
- signtool 脚手架（FR-004）：新增 `scripts/sign-artifact.ps1`，覆盖 Tauri 之外的重签与验证场景（证书存储指纹或 PFX 两条分支；`sign /fd sha256 /td sha256 /tr …`，再 `verify /pa /all`）。`signtool.exe` 按 `-SigntoolPath` → PATH → `Windows Kits\10\bin\*\x64` 顺序定位，找不到就失败并给出安装 Windows SDK 的指引；PFX 密码只从 `SIDUO_WINDOWS_PFX_PASSWORD` 读取（NFR-001）。
- 清单生成（FR-005、FR-007）：新增 `scripts/build-updater-manifest.ps1`，参数 `-Dir`/`-Tag`/`-Repository`/`-OutFile`，默认读 `apps/desktop/src-tauri/target/release/bundle/nsis`。沿用原 YAML 内联逻辑的字段与 URL 形状，把 ASCII 文件名守卫、版本号与文件名一致性校验搬进脚本；`.sig` 缺失时写空 `signature` 并 `Write-Warning`，说明缺的是 `TAURI_SIGNING_PRIVATE_KEY`。
- 清单校验（FR-006）：新增 `scripts/check-updater-manifest.mjs`（Node，纯函数 + CLI，与仓库其他 `check-*.mjs` 同构），逐项断言：必需字段类型、`platforms."windows-x86_64"` 存在、`version` 等于 `tauri.conf.json`、URL 为 https 且 basename 等于安装包名、安装包与 `.sig` 存在且非空、`signature` 与 `.sig` 内容一致、签名形如 minisign（首行 `untrusted comment:`、第二行 base64 可解码且 ≥64 字节）、`plugins.updater.pubkey` 可解码。空签名单独报错并点名更新私钥，满足 FR-007 的「说清原因」。
- CI 显式状态（FR-008）：release 工作流新增 `allow_unsigned`（boolean，默认 false）与 `Resolve signing mode` 一步：凭据为空且未显式允许→失败；`allow_unsigned=true` 且 `channel=stable`→失败；允许时写 `SIDUO_BUILD_SIGNING=unsigned` 并输出 `::warning title=SIGNING: UNSIGNED`。`Build installer` 在允许未签名时传 `-Unsigned`、否则用默认（必须签名）语义，`Compose updater manifest` 改调脚本 + 校验脚本。
- 未选方案：①在仓库里生成自签名证书——会被 SmartScreen 仍判未知发布者，且给用户「已签名」错觉；②引入 minisign/Ed25519 依赖做真验签——为一个只用一次的校验新增密码学依赖，不符合「不新增依赖」，改用结构一致性 + 发布前人工 `signtool verify`；③把清单生成留在 YAML——本地与 CI 两套实现必然漂移，且无法被测试。
- 任务引用：签名门禁与校验见 FR-001～FR-003，脚手架见 FR-004，清单见 FR-005～FR-007，CI 见 FR-008，凭据边界见 NFR-001。

## 宪法检查

- [x] I. 规格先行：未签名状态、清单生成/校验与失败语义已写入 PRODUCT。
- [x] II. 验证门禁：新增 `scripts/updater-manifest.test.mjs` 与扩展后的 `scripts/release-workflow.test.mjs`，并接入 `presubmit.ps1`。
- [x] III. 安全边界：凭据只读环境变量、不回显；不新增网络与后台进程；清单不含密钥。
- [x] IV. 补丁与依赖：未改 `patches/goose/**`，未改 `package.json`/`Cargo.toml`；signtool 是 Windows SDK 既有工具，非新依赖。
- [x] V. 许可证与来源：未复制外部代码；schema 依据 Tauri 官方静态清单格式，未粘贴源码。
- [x] VI. 界面与文案：本规格不改界面，无新增用户可见文案，无需 `t()` 条目。
- [x] VII. 简单优先与可回滚：复用既有 `build-installer.ps1` 开关结构与系统 `Get-AuthenticodeSignature`；回滚即删脚本与开关。

**结论**：无违反。

## 风险

- 真实签名无法在无证书环境验证：`Get-AuthenticodeSignature` 的 `Valid` 分支、时间戳分支与 SmartScreen 表现都依赖真实证书，本轮只能证明「缺证书时明确失败」这一半。
- `Get-AuthenticodeSignature` 只校验本机可构建的信任链；证书未装到「受信任的根」时可能返回 `UnknownError`，脚本会判失败，需要在发布机上先手工确认证书状态。
- minisign 结构检查不等于验签：签名内容被替换但格式合法的清单仍能通过脚本，真正的信任来自 updater 插件按 `plugins.updater.pubkey` 验签，脚本只能保证「清单指向的产物与 `.sig` 同源」。
- release 工作流新增 `allow_unsigned` 后，若有人长期以该输入发 preview，会持续产出不可自动更新的包；工作流用 `::warning` 与稳定通道禁止来限制，但这是流程约束，不是技术强制。
- Tauri 升级可能改动 `.sig` 文件格式或清单字段；校验脚本对格式的断言需要随 Tauri 版本一起复核。

## 测试

- `scripts/updater-manifest.test.mjs`（Node `--test`）：构造临时 bundle 目录，覆盖 AC-005/AC-006/AC-007——正常清单通过、版本不符、URL 不符、签名不符、`.sig` 缺失（错误信息含 `TAURI_SIGNING_PRIVATE_KEY`）、非 ASCII 文件名、`platforms` 缺键。
- `scripts/release-workflow.test.mjs`（扩展）：断言 workflow 按签名状态调 `build-installer.ps1`（未签名模式显式传 `-Unsigned`）、调清单脚本与校验脚本、`allow_unsigned` 与 stable 互斥、`SIGNING: UNSIGNED` 标注存在；断言 ASCII 守卫与版本一致性在 `build-updater-manifest.ps1` 内（对应 AC-008）。
- PowerShell 侧无自动化测试（仓库没有 Pester）：`build-installer.ps1` 的门禁分支由 `release-workflow.test.mjs` 做文本断言 + 人工按 `docs/runbook.md` 第 5 节跑一次无凭据构建确认失败文案（AC-001/AC-002）。
- 需要人工与外部条件：真实证书签名、`signtool verify`、SmartScreen 首次安装、真实升级链路（SC-003）。

## 回滚

- 脚本回滚：删除 `scripts/sign-artifact.ps1`、`scripts/build-updater-manifest.ps1`、`scripts/check-updater-manifest.mjs` 及其测试与 presubmit 步骤；把 `build-installer.ps1` 的签名门禁恢复为「有凭据则签，无凭据跳过」（即回到 `aa400340` 之前的语义）。
- CI 回滚：移除 `allow_unsigned` 输入与 `Resolve signing mode` 一步，`Compose updater manifest` 恢复内联 PowerShell。
- 失败时用户可见行为：构建直接失败并打印缺什么；已发布产物不受影响，updater 仍按原清单校验。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增 3 个脚本（`sign-artifact.ps1`、`build-updater-manifest.ps1`、`check-updater-manifest.mjs`） | 签名、清单生成、清单校验各自有独立的失败面与独立调用方（本地构建 / CI / 手工重签） | 全部塞进 `build-installer.ps1` 会让它同时依赖 Windows SDK、产物目录和 Node；塞进 YAML 则无法被测试复用，且本地构建与 CI 会各自漂移（本规格要修的正是这种漂移） |
| 校验脚本放在 Node 而非 PowerShell | 需要与仓库既有 `check-*.mjs` 一样可被 `node --test` 单测，避免为了断言清单而写 Pester 或启动 pwsh | 用 PowerShell 写则只能在 CI 里跑，无法在 presubmit 中低成本覆盖通过/失败分支，等于回到「发版才知道清单坏了」 |
| release 工作流新增 `allow_unsigned` 输入 | 没有证书时仍要能构建 preview/本地验证包，同时不让「未签名」成为默认 | 直接允许无证书发布（现状）就是本规格要修的问题；直接禁止则 preview 通道完全不可用 |
