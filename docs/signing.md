# Windows 代码签名

当前发布链路：**没有证书就构建失败，不产出未签名包**。仓库不伪造签名，也不生成自签名证书——自签名包在 SmartScreen 里仍显示「未知发布者」，只会给用户错觉。规格见 [`docs/specs/release-trust/PRODUCT.md`](specs/release-trust/PRODUCT.md)。

## 需要的材料

- Authenticode 代码签名证书（OV 或 EV，含私钥），已装到本机「当前用户」或「本地计算机」证书存储；
- 或一个外部签名服务（Azure Trusted Signing、HSM 等）封装成的命令；
- 可选：时间戳服务地址（RFC 3161，常用 `http://timestamp.digicert.com`）。

证书、私钥、PFX 密码都不入库；脚本只从环境变量读。

## 环境变量

| 变量 | 作用 |
|---|---|
| `SIDUO_WINDOWS_CERT_THUMBPRINT` | 证书指纹（走证书存储签名） |
| `SIDUO_WINDOWS_TIMESTAMP_URL` | 时间戳服务地址（可选，配合指纹使用） |
| `SIDUO_WINDOWS_SIGN_COMMAND` | 自定义签名命令（与指纹二选一，走外部签名服务） |
| `SIDUO_WINDOWS_PFX_PATH` / `SIDUO_WINDOWS_PFX_PASSWORD` | 仅 `scripts/sign-artifact.ps1` 支持：PFX 文件路径与密码 |
| `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Tauri updater 产物签名（生成 `.sig`），与 Authenticode 是两套密钥，都要有 |

## 构建（默认证书门禁）

```powershell
$env:SIDUO_WINDOWS_CERT_THUMBPRINT='<证书指纹>'
$env:SIDUO_WINDOWS_TIMESTAMP_URL='http://timestamp.digicert.com'
powershell -File scripts/build-installer.ps1
```

- 指纹与 `SIDUO_WINDOWS_SIGN_COMMAND` 都为空且没给 `-Unsigned`：脚本直接失败，打印缺哪一项。
- 给了凭据：脚本把 `bundle.windows.{certificateThumbprint,timestampUrl,signCommand}` 合并进临时 Tauri 配置，构建后用 `Get-AuthenticodeSignature` 校验，要求 `Status=Valid` 且带时间戳，否则失败。
- `-Unsigned`：唯一允许产出未签名包的入口，日志打印 `signing: unsigned`；这种包不能发布，release 工作流也只有显式 `allow_unsigned` 才会走到这里。

## 重签与验证（需要 Windows SDK）

```powershell
# 用证书存储里的指纹重签并验证
powershell -File scripts/sign-artifact.ps1 -Path 'apps\desktop\src-tauri\target\release\bundle\nsis\Siduo_0.6.1_x64-setup.exe'

# 用 PFX 重签（密码只从环境变量读）
$env:SIDUO_WINDOWS_PFX_PATH='D:\certs\siduo.pfx'
$env:SIDUO_WINDOWS_PFX_PASSWORD='<密码>'
powershell -File scripts/sign-artifact.ps1 -Path 'apps\desktop\src-tauri\target\release\bundle\nsis\Siduo_0.6.1_x64-setup.exe'
```

脚本实际执行的等价命令：

```powershell
signtool sign /fd sha256 /td sha256 /tr http://timestamp.digicert.com /sha1 <证书指纹> Siduo_0.6.1_x64-setup.exe
signtool verify /pa /all Siduo_0.6.1_x64-setup.exe
```

找不到 `signtool.exe` 时脚本会失败并提示安装 Windows SDK 或用 `-SigntoolPath` 指定，不会静默跳过。手工核对签名：

```powershell
Get-AuthenticodeSignature 'apps\desktop\src-tauri\target\release\bundle\nsis\Siduo_0.6.1_x64-setup.exe' |
  Format-List Status,StatusMessage,SignerCertificate,TimeStamperCertificate
```

## 需要你提供证书才能完成的验证

以下步骤在本机没有证书时**无法完成**，本轮未做，不能写成已通过：

- 真实签名后 `Get-AuthenticodeSignature` 为 `Valid` 且 `TimeStamperCertificate` 非空；
- `signtool verify /pa /all` 通过；
- 首次安装不再弹 SmartScreen「未知发布者」；
- 从旧签名版本升级到新签名的安装包；
- 证书到期/轮换后的续签链路。

## 自动更新清单

`latest.json` 由 `scripts/build-updater-manifest.ps1` 生成、`scripts/check-updater-manifest.mjs` 校验，步骤见 [`docs/runbook.md`](runbook.md) 第 5.2 节。没有 `TAURI_SIGNING_PRIVATE_KEY` 时清单仍会生成但签名为空，校验会失败并点名缺的私钥——这是刻意的：清单存在不等于可更新。
