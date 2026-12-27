# 品牌更名司舵（Siduo）与换标

- ID：`brand-rename`
- 状态：已实现

## 意图

软件对外中文名为「司舵」、英文名为「Siduo」，主程序为 `Siduo.exe`，图标换成蓝色舵轮（源文件 `E:\Pictures\司舵.svg`）。软件尚未正式发布，本次一次完成对外品牌与内部标识的彻底更名，不保留旧名兼容层。

## 目标

- 中文界面与中文文档称「司舵」，英文界面与英文文案称「Siduo」。
- 安装包展示名为「司舵」，主程序 `Siduo.exe`，sidecar 为 `siduo-engine-x86_64-pc-windows-msvc.exe`。
- 应用图标、窗口图标、侧栏图标与 favicon 全部换成舵轮标志，并保持透明背景与原配色、阴影。
- 内部标识一并更名：`com.siduo.desktop`、`%LOCALAPPDATA%\Siduo`、凭据服务 `siduo`、单实例 `Local\Siduo.SingleInstance`、工作区 `.siduo/`、`SIDUO_*` 环境变量、MCP 服务标识与 `_meta.siduo`、`siduo://` 协议、Cargo / npm 包名与带旧名的文件路径。
- GitHub 仓库 `zuoyunlai/Siduo`，更新地址、仓库链接同步指向新名。

## 非目标

- 不更改版本号（0.5.0）、功能行为、后端补丁语义与存储 schema（只改名字前缀）。
- 不保留旧名数据目录、凭据或工作区目录的兼容读取与迁移逻辑（未发布，无老用户）。
- 不重新设计图标，只做自包含化与多尺寸栅格化。

## 功能需求

- **FR-001**：界面与文档的品牌名按语言区分——中文句子称「司舵」，英文句子称「Siduo」；界面字标与窗口标题随界面语言切换；`ui/src/i18n.ts` 中英文必须成对更新。
- **FR-002**：安装与可执行标识——`tauri.conf.json` 的 `productName` 为「司舵」、`mainBinaryName` 为 `Siduo`、窗口 `title` 为「司舵」；`externalBin`、构建脚本、E2E、CI 中的 sidecar 路径改为 `siduo-engine`；`publisher` 改为 `Siduo`。
- **FR-003**：内部标识全部改为 `siduo` / `SIDUO`——Rust crate 名、npm 包名、`identifier`、数据目录、凭据服务、单实例互斥名、环境变量、工作区 `.siduo/`、MCP 服务名、`_meta.siduo`、`siduo://` 协议、localStorage 键前缀、日志前缀、脚本名与文件名。
- **FR-004**：图标资产——以 `E:\Pictures\司舵.svg` 为源，内嵌其引用的阴影位图生成自包含 `ui/public/siduo.svg`（侧栏与 favicon 共用）；由同一渲染生成 `icons/icon.png`（512×512 RGBA）与 `icons/icon.ico`（16/24/32/48/64/128/256 多尺寸）。
- **FR-005**：仓库与更新——GitHub 仓库改名为 `zuoyunlai/Siduo`；`tauri.conf.json` 的 updater endpoint、`ui/src/update.ts` 的 GitHub API 与 release 回退地址、设置页仓库链接都指向新名。

## 验收标准

- **AC-001**（FR-001）：中英文 i18n 测试与全量 UI 测试通过；中文界面侧栏与窗口标题显示「司舵」，英文界面显示「Siduo」。
- **AC-002**（FR-002）：`tauri.conf.json` 中 `productName == "司舵"`、`mainBinaryName == "Siduo"`、`title == "司舵"`、`externalBin` 指向 `binaries/siduo-engine`；`scripts/build-goose.ps1` 产物路径与之一致。
- **AC-003**（FR-003）：受控文本文件中 `git grep -i` 旧品牌名零命中；`.siduo/` 路径、`SIDUO_*` 环境变量、`com.siduo.desktop`、`"siduo"` 凭据服务在源码中生效。
- **AC-004**（FR-004）：`ui/public/siduo.svg` 不含任何外部文件引用；`icon.png` 为 512×512 RGBA；`icon.ico` 含 16/24/32/48/64/128/256 七种尺寸。
- **AC-005**（FR-005）：`gh repo view zuoyunlai/Siduo` 成功；源码中更新 endpoint 与链接均指向 `zuoyunlai/Siduo`。

## 成功标准

- **SC-001**：改完后旧品牌名在受控文本文件中残留 0 处（历史提交除外）。
- **SC-002**：`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`、`cargo test` 退出码均为 0。
- **SC-003**：`icon.ico` 尺寸集合为 7 种、`icon.png` 为 512×512，`ui/public/siduo.svg` 外部引用数为 0。

## 不变量

- 版本号保持 0.5.0，不改功能逻辑与用户数据语义。
- `patches/goose/` 只做名字替换，补丁应用顺序与内容语义不变。
- 环境变量白名单、凭据脱敏与沙箱边界不因改名而放宽。

## 假设

- 软件未正式发布，不需要兼容旧数据目录、旧凭据与旧工作区目录。
- GitHub 仓库没有已配置的 Windows 代码签名 secrets（仅 `TAURI_SIGNING_PRIVATE_KEY` 系列存在），workflow 中签名变量改名无额外配置成本。
