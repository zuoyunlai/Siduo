# 司舵运行手册

面向在本机重复构建、验证和发布司舵的人或 Agent。只写 Windows x64 + PowerShell 的步骤；其他平台没有完整实现。

## 0. 前置检查

- Node.js ≥ 20.19，Rust stable，`cargo` 在 PATH。
- 安装包、Rust 测试和 sidecar 构建前先退出司舵：运行中的 `siduo-desktop` / `siduo-engine.exe` 会锁住二进制。
- 不要手改 `.build/`；构建脚本会重置它。
- 不要提交 `.build/`、`binaries/`、`node_modules/`、`target/`、`*borrowing-report.md`、`*研究*.md`。

```powershell
Get-Process siduo-desktop, siduo-engine -ErrorAction SilentlyContinue
node --version
cargo --version
```

## 1. 日常开发

```powershell
npm --prefix ui install
npm --prefix ui run dev
```

另开终端启动桌面端：

```powershell
cargo run --manifest-path apps/desktop/src-tauri/Cargo.toml
```

需要指定工作区时：

```powershell
$env:SIDUO_WORKSPACE='G:\rustcode'
cargo run --manifest-path apps/desktop/src-tauri/Cargo.toml
```

## 2. 验证

按改动位置选最小集合；跨层或发布相关跑完整 presubmit。

```powershell
npm --prefix ui test -- --run
npm --prefix ui run build
```

```powershell
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml
```

```powershell
npm run test:e2e
```

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/presubmit.ps1
```

日常快速验证（跳过 e2e 与 patch 兼容）：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat
```

完整 `scripts/presubmit.ps1` 当前实测为 **42 步**：40 步无条件（含 2027-01-01 新增的 `updater manifest tests`），再加 `ui e2e` 与 `patch compatibility`（`-SkipE2e` / `-SkipPatchCompat` 打开时省略对应步骤）。以后合并主干可能增步，判断是否跑完以脚本实际打印的 `== …` 步骤标题数为准，不要按固定步数判。

验证结论只写实际跑过的命令和输出；没跑就不说“已验证”。

## 3. 重建 sidecar

改动 `patches/goose/**`、`scripts/build-goose.ps1`，或需要最新的内置后端时：

```powershell
powershell -File scripts/build-goose.ps1
powershell -File scripts/test-goose-patches.ps1 -Full
powershell -File scripts/check-patch-compat.ps1 -Pinned
```

`test-goose-patches.ps1` 在 Windows 上若 PATH 中没有可用的 `sh`，会自动查找 Git for Windows 的 `usr\bin`（按当前 git 安装位置及常见目录）并加入当前进程 PATH；找不到时明确报错，避免 hook 测试误报失败。`presubmit.ps1` 已内置 `scripts/check-patch-weight.ps1 -FailOnRegression -EnforceBudget -EnforcePolicy` 步骤，补丁数、私有进程内生产行、触内层补丁增长或新增补丁缺行为测试会在预提交阶段被拦下，先更新台账/基线并评审再继续。

**预算门禁口径（2027-01-01 起）**：行数维度只考核 `privateInProcessProductionAdded`（私有进程内**生产代码**新增行），测试行由脚本从补丁文本自动拆分——`tests/`/`*_test.rs`/`*.test.*` 等测试产物路径，以及 `#[cfg(test)] mod tests` 段边界（含 `@@ … @@ mod tests` hunk header）——并在输出里以 `test_added` / `privateInProcessTestAdded` 照常显示，但不参与 `budgetPassed`。阈值按同一拆分方法从冻结基线重算：基线私有新增行 15,332 = 生产 9,720 + 测试 5,610，v0.6 阈值 `floor(9,720×0.7)=6,804`、v0.8 `floor(9,720×0.5)=4,860`；旧的 10,732（总新增行口径）不再有效。不要为了变绿回写基线、放宽 `check-patch-weight.test.mjs` 或删测试断言；补丁数维度与行数维度仍按「任一达标即通过」，未达标维度留在 `budgetShortfalls` / `budget note` 里如实打印。补丁文本里看不到测试段证据的 hunk（例如 `@@ … @@ extensions:` 这类测试载荷行上下文）计为生产行，方向只会更严。

构建脚本会：

1. 把 `.build/goose` 重置到 tag `v1.64.0`；
2. 按文件名顺序应用 `patches/goose/*.patch`；
3. 用固定 features 构建；
4. 用临时文件 + 原子替换更新 `apps/desktop/src-tauri/binaries/siduo-engine-x86_64-pc-windows-msvc.exe`。

不要直接改 `.build/goose`；补丁冲突时修 `patches/goose/` 下的 patch，再重跑构建。不要覆盖正在运行的二进制。

**产物与补丁一致性（防漂移）**：`presubmit.ps1` 的 `sidecar patch markers` 一步会读 `apps/desktop/src-tauri/binaries/siduo-engine-*.exe`，断言里面能找到 `SIDUO_GOVERNANCE_SEAM`（补丁 `0081` 的缝隙开关）。源码树打了补丁但产物没重编时，这条会直接失败并提示重跑 `build-goose.ps1` —— 2027-01-01 就是这么发现「`.build/goose` 有 0081、二进制是补丁之前编的」的；当时缺口的表现是：`auto` 模式下 `prompt` 决策只写审计、界面不弹审批卡。新增依赖「产物里必须存在」的补丁时，把它的无歧义特征串加进这一步 `$markers` 数组。

**产物体积与构建 profile**：2026-12-17 实测把 sidecar 切到上游 goose `Cargo.toml` 的 `[profile.lean]`（`opt-level = "z"`、`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`、`strip = "symbols"`）：`target\lean\goose.exe` 为 `54,242,816` 字节（约 51.7 MiB），比 `--release` 的 `147,096,576` 字节（约 140.3 MiB）减少 `92,853,760` 字节，降幅 63.1%；7 次 `--version` 热启动中位数 `44.6 ms`，`--release` 为 `54.1 ms`。首次 lean 构建（含剩余依赖下载）耗时 25m46s，补丁兼容 73/73 与完整 presubmit 通过。`scripts/build-goose.ps1` 已改为 `--profile lean` 并安装 `target\lean\goose.exe`。前端 Shiki 已按语言懒加载，33 种语言块仍随安装包分发；裁剪语言集合需先评估离线预览范围，暂不调整。

**镜像与离线边界**：`check-patch-compat.ps1 -Pinned` 默认从 `https://github.com/aaif-goose/goose` 拉取（可用 `-RepoUrl` 覆盖），`build-goose.ps1` 则把 origin 硬编码为同一地址（`scripts/build-goose.ps1:56`，无 `-RepoUrl` 参数）。本机不改 remote、用 git 的 `insteadOf` 把上游地址重写到本地镜像（仅对继承该环境变量的 git 子进程生效，不落盘）：

```powershell
$env:GIT_CONFIG_COUNT = '1'
$env:GIT_CONFIG_KEY_0 = 'url.file:///G:/Siduo/.build/goose.insteadOf'
$env:GIT_CONFIG_VALUE_0 = 'https://github.com/aaif-goose/goose'
```

不要改 `.build/goose` 的 remote 来达到同样目的：缺少 `.git` 时 `build-goose.ps1` 会重新 `init` 并把 origin 设回硬编码地址。没有不设镜像也能离线的退路——既不放开 GitHub 也不设 `insteadOf` 时，两处取上游都会失败；该变量只影响本机取上游（补丁兼容与 sidecar 重建），不影响产品运行。

**上游信任模型**：构建信任完全押在 fork `https://github.com/aaif-goose/goose` 的内容上——`build-goose.ps1` 把 origin 硬编码为该地址（`:56`，无 `-RepoUrl` 参数），侧车二进制由该源码树加 `patches/goose/` 产出，因此 fork 拥有者等价于二进制供应链的上游。现有缓解是 `build-goose.ps1:66-71` 的 tag ↔ pinned commit 双向校验：tag `v1.64.0` 被移动或内容与 pin 的 commit `360f14ee` 不符时构建会响亮失败，而不是静默构建出别的代码。因此信任边界是「上游内容被 pin 住、tag 移动会失败」，而不是「上游可信」；升级上游必须同时更新 pin 并重跑 `scripts/test-goose-patches.ps1 -Full`。本机用 `insteadOf` 重写到镜像时，镜像内容同样必须与 pin 的 commit 一致，否则校验会拦住——镜像不改变信任模型，只改变取源路径。

## 4. 可重复的补丁循环

1. 在 `patches/goose/` 修改或新增 patch；
2. 跑 `scripts/build-goose.ps1`；
3. 跑 `scripts/test-goose-patches.ps1 -Full`；
4. 跑 `scripts/check-patch-compat.ps1 -Pinned`；
5. 改的是行为而不是版本兼容时，补对应 Rust/UI 测试。

## 5. 版本与发布

```powershell
powershell -File scripts/check-versions.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/presubmit.ps1
```

生成安装包（默认要求签名）：

```powershell
powershell -File scripts/build-installer.ps1
```

缺 `SIDUO_WINDOWS_CERT_THUMBPRINT` / `SIDUO_WINDOWS_SIGN_COMMAND` 时脚本直接失败并打印缺哪一项与豁免开关，不产出未签名包。只有显式 `-Unsigned` 才产出未签名包，日志里会出现 `signing: unsigned`。

输出：`apps/desktop/src-tauri/target/release/bundle/nsis/Siduo_<version>_x64-setup.exe`。

### 5.1 签名与验证（需要证书）

签名材料需要你提供：Authenticode 代码签名证书（OV 或 EV，含私钥）装到本机证书存储，指纹填 `SIDUO_WINDOWS_CERT_THUMBPRINT`；或把外部签名服务封装成命令交给 `SIDUO_WINDOWS_SIGN_COMMAND`。仓库不含证书，也不生成自签名证书。

```powershell
$env:SIDUO_WINDOWS_CERT_THUMBPRINT='<证书指纹>'
$env:SIDUO_WINDOWS_TIMESTAMP_URL='http://timestamp.digicert.com'
powershell -File scripts/build-installer.ps1
```

脚本会用 `Get-AuthenticodeSignature` 回落校验：签名模式要求 `Status=Valid` 且带时间戳，否则失败。手工重签与独立验证（需要 Windows SDK 的 `signtool.exe`）：

```powershell
powershell -File scripts/sign-artifact.ps1 -Path 'apps\desktop\src-tauri\target\release\bundle\nsis\Siduo_0.6.1_x64-setup.exe'
signtool verify /pa /all 'apps\desktop\src-tauri\target\release\bundle\nsis\Siduo_0.6.1_x64-setup.exe'
Get-AuthenticodeSignature 'apps\desktop\src-tauri\target\release\bundle\nsis\Siduo_0.6.1_x64-setup.exe' | Format-List Status,StatusMessage,SignerCertificate,TimeStamperCertificate
```

`scripts/sign-artifact.ps1` 只做 `sign /fd sha256 /td sha256 /tr …` 与 `verify /pa /all`；它不生成证书、不改清单。找不到 `signtool.exe` 时脚本失败并提示安装 Windows SDK 或用 `-SigntoolPath` 指定。

**需要你提供证书才能完成的验证**（本轮未做，不得写成已通过）：真实签名、`signtool verify` 通过、SmartScreen 首次安装不再提示「未知发布者」、从旧签名版本升级到新签名版本、证书轮换。

### 5.2 更新清单 `latest.json`

```powershell
powershell -File scripts/build-updater-manifest.ps1 -Tag v0.6.1 -Repository zuoyunlai/Siduo
node scripts/check-updater-manifest.mjs
```

- 生成：从 `bundle\nsis` 里唯一的 `*.exe` 与同名 `*.sig` 写 `latest.json`（`version`、`notes`、`pub_date`、`platforms."windows-x86_64".{signature,url}`），并断言安装包文件名是 ASCII 的 `Siduo_<version>_x64-setup.exe` 且版本号与 `tauri.conf.json` 一致。
- 校验：断言清单与产物一致——版本号、URL 的 basename、`signature` 与 `.sig` 内容、`.sig` 与安装包存在且非空、签名形如 minisign、`plugins.updater.pubkey` 可解码。
- 没有 `TAURI_SIGNING_PRIVATE_KEY` 时生成仍会成功，但 `signature` 为空并打印警告；随后 `check-updater-manifest.mjs` 必然失败，并点名「缺更新私钥导致 `.sig` 缺失」。这就是更新清单指向不存在 `/ 不可验签` 产物的拦截点。

发布前确认：

- `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` 可用；
- `latest.json`、安装包与签名一起上传；stable 不得发布未签名包；
- release 工作流缺签名凭据时默认失败；只有 `allow_unsigned=true`（且通道不是 stable）才允许未签名构建，此时日志与 GitHub 注解会打印 `SIGNING: UNSIGNED`；
- preview 通道固定使用 `preview` tag：发布前工作流会删除并重建旧的 preview release，确保同名 `latest.json` 与安装包资产被本次构建替换；stable 仍保持 `overwrite_files: false`，不得复用同名版本资产；
- 版本号、`ui/src/settings/engine.json` 的 `introduced` 与 `check-versions` 一致；
- 已退出司舵，避免 `target\release` 文件锁。

## 6. 评测与矩阵

```powershell
powershell -File scripts/run-provider-matrix.ps1
```

真实模型评测需要可用的 provider Key/余额；结果放 `docs/evaluation/`，不要提交密钥或原始凭据。

## 7. 规格与文档

```powershell
npm run check:specs
npm run test:specs
npm run analyze:specs
npm run test:analyze-specs
npm run check:engine-settings
npm run test:engine-settings
```

- 功能行为先写 `docs/specs/<id>/{PRODUCT,TECH}.md`。
- 不可逆的架构取舍写 `docs/adr/`，从 [`docs/adr/TEMPLATE.md`](adr/TEMPLATE.md) 复制。
- 引擎设置只改 `ui/src/settings/engine.json`；`docs/engine-settings.md` 用 `node scripts/check-engine-settings.mjs --write` 生成。

## 8. 常见故障

| 现象 | 处理 |
|---|---|
| `cargo test` 或安装包构建报文件被占用 | 退出司舵，确认 `siduo-engine.exe` 已结束 |
| 补丁应用失败 | 修 `patches/goose/`，不要改 `.build/goose`；再跑 `build-goose.ps1` |
| e2e 端口被占用或报 `EACCES` | 先等上一次运行退出、结束残留的 `fake-agent` / `vite preview`；`EACCES` 多半是 Windows 把整段动态端口划给了 Hyper-V/WSL（`netsh int ipv4 show excludedportrange protocol=tcp`），保留段是动态的、换次重启可能变，别把某个端口当固定被保留。端口由 `ui/e2e/ports.mjs` 统一移动：不设 `SIDUO_E2E_PORT` 时三个口分别是 `vite preview` 4173 / `fake-agent` 4399 / 桥 4400；设成单个端口 `<n>` 会**同时**移开三个口（依次 `<n>` / `<n>+1` / `<n>+2`）；要精确指定三口用逗号形态 `<preview>,<fake>,<bridge>`（如 `SIDUO_E2E_PORT=4520,4521,4522`）。其他形态（非整数、越界、非一或三个值）会直接抛错 |
| UI 构建报缺失翻译 | 在 `ui/src/i18n.ts` 同时补中英文；不要放宽 `i18n.test.ts` |
| 填了非回环明文 `ws://` 的 WebSocket 后端地址被拒绝 | 刻意设计（FR-004）：只允许回环 `ws://127.0.0.1` 与 `wss://`，非回环明文 `ws://` 直接被拒且没有确认或覆盖开关；token 也不能放进 URL 查询串，只保存在凭据管理器中并由请求 header 携带 |
| 从更高版本回退后后端列表只剩内置 goose | `backends.json` 的 `version` 不等于当前 `BACKENDS_VERSION` 时不做迁移：整个文件被备份为 `%LOCALAPPDATA%\Siduo\backends.corrupt-<ts>.json`，活动文件回到只有内置后端的默认状态；回退版本前先留存该文件，profile 的 token 与环境变量值在 Windows 凭据管理器里不受影响 |
| 脱敏不一致 | 同步 `ui/src/redaction.ts`、`apps/desktop/src-tauri/src/redaction.rs`、`patches/goose/*-redact-token-patterns.patch` |
| 本地控制连不上 | 确认服务已启动，读取 `%LOCALAPPDATA%\Siduo\local-control.json` 与 token 文件；不要打印 token |
| 会话数据库损坏（`database disk image is malformed`） | 退出司舵；先运行 `node scripts/recover-sessions-db-pages.mjs` 试跑，确认恢复数量后加 `--apply`。原库与 WAL 会备份到同目录的 `recovery-pages-*` |
| 配对运行时配置不生效 | 检查 `%LOCALAPPDATA%\Siduo\config.json` 不超过 16 KB、JSON 合法且 feature 值为布尔；刷新配对页，非法配置会回退默认 |
| 设置里看不到「远程工作区」，或应用没有起过 `ssh.exe` | 特性开关 `RemoteWorkspace` 默认关闭（`ui/src/features.ts`），在 设置 → 功能开关 打开。关闭期间设置项本身不出现，前端也不发起任何 `remote_*` 调用（FR-009） |
| 连接失败标为 `missing_ssh` | 本机找不到 OpenSSH。「命令行能连」和「司舵能连」可能命中两份不同的 `ssh.exe`，所以两边各确认一次：`where.exe ssh` 看 shell 解析到的，连接期间用 `(Get-Process ssh).Path` 看真正起来的那份。两份 PATH 是否同源代码，取决于这个实例怎么起来的：从开始菜单 / 资源管理器 / 安装包拉起的 GUI 进程，拿的是**登录时**的注册表 PATH 快照（改完 PATH 通常要注销、或重启那个 shell 才看得到；`setx` 与「系统属性 → 环境变量」这类入口按公开文档会广播变更通知（本片未测），`reg.exe` 直写注册表或 `[Environment]::SetEnvironmentVariable` 之类是否广播、GUI 进程是否因此立刻看到新值，也都没测）；从改过 PATH 的开发终端里 `cargo run` / `npm run tauri dev` 起来的那个实例，读的就是这个 shell 的 PATH，此时两边同源，「命令行能连司舵也能连」才成立。计划任务 / 服务里跑的实例是第三种：拿的是它自己那个账户的环境快照（跑在哪个账户由任务／服务的配置决定，本片未实测）。Rust 的 `Command` 在 Windows 上自己解析裸 `argv[0]`，且**子进程显式设的 `PATH` 排在 exe 目录与父 `PATH` 之前**（本机实测：子 PATH 落空后退到进程自己所在的 exe 目录，再往后才轮到父 `PATH`；system 目录与 windows 目录的相对次序没测，本机 `C:\WINDOWS\System32\OpenSSH` 又是 system 目录的**子目录**、不在这几处里；这个次序与微软公开文档给的裸名解析次序方向不同，换机器或换 Windows 版本别照抄）——所以按上面那条本机次序，命中 System32 那份只取决于 PATH 里有没有它，本机不存在「System32 抢在 PATH 前面」。预检用的 `find_ssh_executable` 与真正执行走的是同一份 PATH（每个 SSH spawn 现场都传空 env，白名单把进程 PATH 原样交给孩子），且两者挑的是同一个**名字**——Windows 上实际会被执行的只有字面名 `ssh.exe`，同目录里的无扩展名 `ssh` 或 `ssh.com` 都不会顶替它（实测见 `docs/evaluation/remote-workspace-manual-verification-2026-12-13.md` 第六节），所以「找文件的名字口径」不会造成偏差；但「挑中了」不等于「跑得起来」，那是下面那半句的事。于是「预检通过却起不来」的解释空间收窄到三类（前两类以「子 PATH 排在 exe 目录与父 `PATH` 之前」那条本机实测为前提，而那条只排除了 exe 目录与父 `PATH`，没排除同一条 PATH 内部的相对段）：PATH 段落或那个文件在预检与 spawn 之间变了（卸载、改名，或被杀软直接删掉——这类留着一个不存在的名字），或命中的那份存在但跑不起来——预检只做 `is_file()`，不验证可执行，0 字节的半截下载、被杀软就地替换这类非 PE 映像的占位照样过预检（0 字节那一例实测 spawn 报 OS 错误 193，标准文案 `%1 is not a valid Win32 application`；半截下载与就地替换只是同类可能实例，本片没逐个复现；界面实际措辞与商店执行别名那种重解析点都没单独测过，别当结论用），目录缺遍历权限或文件被占用则是另一串错误码；或预检定位的根本不是起来的那一份——预检按绝对段命中 A，执行侧若吃了更靠前的相对段而起了 B（执行侧怎么处理相对段：未测，别把这一类当已确认的成因）。注意一旦定位到那份文件，后面的搜索不会再兜底——第六节 E3 里连 exe 目录都放了一份能跑的 `ssh.exe`，照样 193，所以这条是真故障而不是「换一份就好」。分不开就别猜：跑一次裸 `ssh -V`，看它是报「找不到」还是报起不来。反方向的偏差也要认得：`ssh_in_path` 刻意**跳过 PATH 里的相对条目**、从不拿工作目录去补、也**从不看司舵自己所在的 exe 目录**（而 E1 实测到那份会顶在父 `PATH` 之前），所以在「能不能找到同名文件」这一层，预检只会比实际执行更保守（执行侧到底怎么处理 PATH 里的相对条目：未测）——遇到「命令行能起、预检却报 `missing_ssh`」时，先看 PATH 里那份是不是写在某个相对段下，再看 exe 目录里有没有一份。 |
| `host_key_unknown`，ssh 原文 `Host key verification failed.` | 司舵从不读写 `~/.ssh`，known_hosts 的登记完全是 `ssh.exe` 自己的事，所以首次连接必须先在系统终端手工 `ssh -p <port> <user>@<host>` 认一次指纹；主机密钥轮换后同样会报这条。加固清单里的 `-F none` 只屏蔽用户 config，不改 known_hosts 位置——用只解析不连接的 `ssh -G -F none <user>@<host>` 看输出里的 `userknownhostsfile` 行确认（本机是 `%USERPROFILE%\.ssh\known_hosts`） |
| `auth_failed` | 只允许密钥 / agent。`ssh_common_args` 带 `BatchMode=yes`，任何密码或口令提示都直接失败而不是弹框——习惯密码登录的人这条必然失败，这不是 bug |
| `auth_failed` 但一点 ssh 原文都没有 | `sanitize_stderr` 丢掉含 `password` / `identity` / `passphrase` / `agent` 的**整行**，而远端的 `Permission denied (publickey,password).` 正好含 `password`，于是分类还在、正文没了。此时去远端 `/var/log/auth.log` 查，别在客户端凭标签猜 |
| `auth_failed`，原文含 `WARNING: UNPROTECTED PRIVATE KEY FILE` 或 `Bad permissions. Try removing permissions for user: NT AUTHORITY\Authenticated Users (S-1-5-11) on file ...`，`ssh.exe` 退出码 255 且零协议字节 | System32 那份 OpenSSH 校验私钥文件 ACL，Git for Windows 那份不校验。命中的是哪份取决于 PATH 里排在前面的有 ssh.exe 的目录（见上面 `missing_ssh` 行，同一份口径不重复列）；只要命中的是 System32 那份，「命令行能连」就不代表「司舵能连」。修 ACL：`icacls C:\keys\id_ed25519 /inheritance:r /grant:r "$env:USERNAME:R"`（示例路径，别用真密钥截图进工单）。这条发生在认证之前，所以别去查主机可达性 |
| `unreachable` | 先别查路由器。一批**本机侧**失败也落在这里：SSH 孩子只继承 `SSH_ENV_WHITELIST` 里的变量（成员以符号现值为准，本文不列；现为六个，含 `SystemRoot` 与 `PROGRAMDATA`）。缺 `SystemRoot` 时 ssh 实际报的是 Winsock provider 初始化失败（GBK 文案「无法加载或初始化请求的服务提供程序。」，以八进制转义的 ASCII 出现在 stderr，`contains()` 分类器匹配不到这段中文机制描述）；但 ssh 同时吐出的 ASCII 前缀 `Could not resolve hostname` 会命中 `remote_ssh.rs` 的分类器，所以标签仍是 `unreachable`——这正是它伪装成网络故障的机制，不是 DNS。该白名单缺口已于 A8（`995062d`）修好，当前产品路径不应再出现这类本机侧失败；若仍看到 `unreachable`，先核对真实退出原因：`where.exe ssh` 加一次裸 `ssh -v <user>@<host>` |
| `timeout` / `remote_command_missing` | `timeout` 是握手没完成，先核对 `ConnectTimeout`（由配置的 `connect_timeout_ms` 换算成秒、下限 1s）。`remote_command_missing` 是隧道通了、远端命令不存在，实测原文如 `bash: 行 1: goose: 未找到命令`：`build_ssh_argv` 把「远程命令」交给 sshd，sshd 起的是非交互、非登录 shell（本地 stdin 是 null），所以 `.bashrc` / `.profile` 里的 PATH 导出通常不生效——把「远程命令」写成绝对路径最省事。SFTP 通道走的是 `-T ... -s` 子系统请求（`build_sftp_argv`），不受这条影响 |
| 连上了但远程文件树打不开，报错带 `— ssh: subsystem request failed on channel 0` 且结尾**没有** `[标签]` | 远端 sshd 没有可用的 `Subsystem sftp`（`sftp-server` 未安装或路径不对）。这条**不会**被 `classify_ssh_error` 归到任何具名类别——`remote_fs.rs` 的 `describe_failure` 只在识别出具名类别时才往消息尾部追加 `[tag]`，所以「带 `— ssh: 正文` 却没有尾部标签」本身就是 `unknown` 的可见形态（连 `— ssh:` 都没有的是空 stderr 分支，那不能反推类别）；`remote_ssh.rs` 的 `the_pre_existing_rules_keep_their_precedence` 里有一条断言把它钉成 `unknown`。作为字面标签出现的 `unknown` 属于连接横幅（`errorType`），别把两者混成一处，也别把 `unknown` 直接读成「主机有问题」——先按原文查。到远端机器上（要 root）跑 `sshd -T` 找 `subsystem sftp` 行，缺就按发行版装上 / 启用 sftp-server（Debian 系是 `openssh-sftp-server`） |
| 「后端配置已变更，请重新确认信任」 | 刻意设计（FR-012）：`profile_fingerprint` 覆盖传输种类、user、host、port、私钥路径、远程命令、远程工作目录，任一项改过都要在设置里重新点「确认信任」。未确认时「测试连接」只做静态校验，不起进程、不连接（见 `backend_test`），所以它拿不到远端版本信息是正常的 |
| 「SSH 后端的主机名不能以 - 开头」一类的中文校验报错 | `validate_profile` 对 host / user / remote_command / remote_workspace / identity_file 只拒绝两件事：前导 `-` 与控制字符（NFR-002 里已落地的两个子句，字符集白名单未实现）。写这条规则的理由是前导 `-` 会被 `ssh.exe` 读成选项，从而改写主机密钥登记文件、登录名等参数；真正能顶到 argv 元素开头的是 `user` 与 `remote_command`，其余字段一并拒是纵深防御。`build_ssh_argv` 不做任何消毒，这层校验就是唯一防线——加固清单内的选项被我们自己的 `-o` 压住只是 OpenSSH first-wins 顺序的巧合，任何时候都不算缓解措施 |
| `` `<path>` resolves outside the remote workspace `<root>` `` | 防护生效，不是 bug。常见成因是工作区根目录里指向外部的软链（`node_modules`、`logs`、`data` 最容易）。动作是去确认软链目标是否真在根内；不在就得换根目录或修链接，司舵不会「放行试试」。机制见 `confine_via_server`：先词法判、再让远端 `REALPATH`、然后用服务端回包再判一次——多出来的一次往返是安全成本，不要为了省往返去掉 REALPATH |
| 上一条的安全边界 | 路径收敛 100% 在客户端做，且规范化问的就是远端：它挡的是**诚实但杂乱的远端主机**上的意外越界（软链、`..`），挡不住恶意主机——一台主机可以在 REALPATH 里回一个工作树内的路径、在随后的 OPEN 里给完全不同的内容。所以不要把它描述成「对不可信主机的沙箱」 |
| 远程目录只显示 500 条 / 「远程文件超过 200 KB」 / 远程图片看不到内容 | 都是配额而非故障：`MAX_LIST_ENTRIES = 500`（超出会明确报告截断）、`MAX_TEXT_BYTES = 200 KiB`（超限直接拒绝，不给半截正文）。远程工作区没有二进制传输，图片只给元信息（`ui/src/filePreview/registry.ts` 在 remote 时不取内容），20 MB 那条是本地 `workspace.rs` 的图片上限，两者不同源、不要混谈。另有协议内部分页上限 `MAX_DIR_ENTRIES = 10_000`，那不是用户可见配额 |
| 远程读取要等好几秒，或断开没有立刻返回 | 每个 SFTP 请求由 `REQUEST_TIMEOUT = 5 s` 兜住，所以最坏情况就是「一个请求超时」，`remote_disconnect` 同样是这个量级，别把它当死锁。通道会被复用（`SftpState::with_channel`），换 profile 或通道被判为不可信后重建，重建要重新拨一次 `ssh.exe`，因此首次列目录比后续慢是结构性的 |
| 断开或取消后不确定有没有残留 `ssh.exe` | `(Get-Process ssh -ErrorAction SilentlyContinue).Path` 数一下。后端通道由 `SshSupervisor::stop`（kill + wait）收尾并挂在 job object 上，SFTP 通道在 `remote_disconnect` 里走 `SftpState::close_all`。若日志出现 `SSH child is not attached to a job object`，说明 job 没建上，进程树可能活过司舵（见 `remote_ssh.rs` 的 `tree_managed`） |
| 想看 ssh 到底说了什么 / 连接横幅标签是 `unknown` | `unknown` 保留的就是脱敏后的 stderr 原文（文件树那条路径上它不长成标签，见上面 `subsystem request failed` 那一行）；消息尾部的 `[标签]` 只在识别出具名类别时才追加。日志在 `%LOCALAPPDATA%\Siduo\logs`（设置 → 日志 读的是同一处）；错误摘要可复制但不含密钥与 token（NFR-005）。需要更细的过程就只在系统终端手工跑一次 `ssh -v`，不要把私钥路径或 known_hosts 内容贴进工单；端口类问题（`EACCES`、保留段）交叉引用上面 e2e 端口那一行，同一份 `netsh` 口径不重复列 |
| `build-installer.ps1` 报「拒绝产出未签名安装包」 | 不是故障，是签名门禁（`release-trust` FR-001）：本机没有 `SIDUO_WINDOWS_CERT_THUMBPRINT` / `SIDUO_WINDOWS_SIGN_COMMAND` 就不签字，也不默认产出未签名包。要正式包就按第 5.1 节配证书；只是本地验证安装流程则加 `-Unsigned`，日志会打印 `signing: unsigned`，这种包不能用于发布 |
| `build-installer.ps1` 报「签名校验失败」/ `Status=UnknownError` | 说明证书配了但产物没签上，或证书链在本机不被信任：先 `Get-AuthenticodeSignature` 看 `Status` 与 `StatusMessage`，再用 `signtool verify /pa /all` 看具体是哪一环；不要改脚本把校验放宽成「跳过」 |
| `check-updater-manifest.mjs` 报 `signature` 为空或 `.sig` 缺失 | 构建时没有 `TAURI_SIGNING_PRIVATE_KEY`（或密码错），Tauri 因此没产出 `.sig`，清单只能落空签名。补上私钥重跑 `build-installer.ps1`，再重新生成清单；不要把空签名清单上传 |
| `check-updater-manifest.mjs` 报 URL / 版本不一致 | 清单与产物不是同一次构建：确认 `latest.json` 用本次 `build-updater-manifest.ps1` 生成，且 `Siduo_<version>_x64-setup.exe` 的版本号与 `tauri.conf.json` 一致；`-Tag` 要与实际上传的 release tag 相同 |

### 如何复现评估报告里的数字

评估报告的原始 harness 与日志在 git-ignored 的 `.build/` 里，仓库内读者无法直接取用；要复现 `docs/evaluation/` 里的数字，按对应报告「测量方法」一节的步骤自建同名脚本，并在同一台机器、同一份 `ssh.exe` 下重测（先用 `where.exe ssh` 钉住是哪一份）。换机器或换 `ssh.exe` 不要把结论直接迁移过去。

## 9. Agent 提交边界

- 只提交本次改动涉及的路径；工作区可能有其他并行任务的文件。
- 提交前看 `git status` 与 `git diff --cached`，不要把别人的暂存内容带进来。
- 用户没有明确要求时，不提交、不推送、不创建 PR。
- 研究/借鉴/反哺报告只保留本地，不提交、不推送。
