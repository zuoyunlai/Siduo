# 司舵营销站（中文 + English）

独立、可直接打开的双语单页营销站，主打「一个舵盘，指挥整支 AI 编码船队」/「One helm. Every coding agent.」
不依赖构建工具、外部 CDN 或后台服务：直接双击 `index.html` 即可离线浏览；放到任意静态站点或宝塔站点根目录即可上线。

- 中文线上地址：<https://sd.peger.cn/>
- English URL: <https://sd.peger.cn/en/>

> **当前工作区状态（v0.6.2 原型，待发布）**：本目录已更新为 v0.6.2 营销页原型（治理网关、保护自检、双宿主等），**尚未部署**。线上站点仍是 v0.6.1 页面，GitHub 最新正式 Release 也仍是 v0.6.1。改版前的线上页面完整备份在 `.tmp/marketing-v061-final-backup/`。等 v0.6.2 正式发布并确认原型后再部署。

## 预览

中文首屏（1440×900）：

![司舵营销页中文桌面预览](preview-desktop.jpg)

English hero (1440×900):

![Siduo marketing page English preview](preview-en.jpg)

手机首屏（390×844）：

![司舵营销页手机预览](preview-mobile.jpg)

## 打开方式

- 直接双击 `index.html`（中文）或 `en/index.html`（English）；图标、字体、交互脚本均可离线工作
- 或启动本地静态服务：

```powershell
python -m http.server 8791 --bind 127.0.0.1 --directory marketing
# 中文：http://127.0.0.1:8791/index.html
# English: http://127.0.0.1:8791/en/index.html
```

## 页面结构

两种语言共用同一套页面结构、视觉系统与交互：

| 区块 | 中文 | English | 可交互点 |
| --- | --- | --- | --- |
| 首屏 | 品牌舵轮 + 产品承诺 + 下载入口 | One helm. Every coding agent. | 点击舵轮节点切换后端说明；移动端用下方名称切换 |
| 为什么 | 敢用、选你、离不开、适合我 | Trust / Choice / Leverage / Fit | 四张支点卡片锚点跳转 |
| 01 安全 | 工作区信任、宿主治理网关决策、规则底线、输出脱敏、只读配对 | Trust · Security and control | 审批台演示 allow / prompt / forbidden；可「允许本次 / Allow once」「拒绝 / Deny」 |
| 治理网关 | 语义 / 进程 / 事后三层、四类后端 × 三层矩阵、保护自检、边界 | Host gateway · Three layers | 静态矩阵与自检面板（界面演示，不运行真实自检） |
| 02 多后端 | 自动发现、线程级调度、共享资产、可接入编队、默认开关 | Choice · One deck, many backends | 三阶段协作模板选择后端，实时更新编队摘要 |
| 双宿主 | Windows x64 桌面端与 Ubuntu 服务器模式对照，写明服务器模式的保护边界 | Same interface. Two hosts. | 桌面版下载 / 服务器模式部署手册链接（新增 `#hosts`） |
| 03 协作 | 委派、并行扇出、三阶段协作（改动捕获、交接保留、单阶段取消）、审查包与验收单 | Leverage · Multi-agent collaboration | 并行扇出 / 三阶段 / 审查包三个演示标签页；方向键可切换 |
| 04 本地化 | 六家国产模型、Windows 细节、数据本地优先、远程/配对/本地 API | Fit · Built for China's developers | — |
| 能力清单 | 会话、上下文、工具 diff、资产、成本护栏、自动化、界面、信任 | Full capability list | — |
| 对比 | 常见拼装方式 vs 司舵 | Steering vs. rowing | 移动端自动改为堆叠对比 |
| 开始使用 | 下载、接模型、第一条指令三步 | Take the helm | CTA 跳转 GitHub Releases |
| FAQ | 10 个常见问题（含保护自检说明） | 10 common questions | 一次只展开一项 |
| 收尾 CTA / 页脚 | 下载与文档入口 | Closing CTA / footer | — |

## 文件

- `index.html` — 中文页（`lang="zh-CN"`）
- `en/index.html` — English page（`lang="en"`）
- `tokens.css` — 设计变量与子集字体 `@font-face`
- `styles.css` — 布局、主题、响应式、动效与 English 适配
- `app.js` — 原生 JS，中英共用；按 `<html lang>` 切换交互文案
- `robots.txt` / `sitemap.xml` — 抓取与站点地图
- `assets/logo.svg` — 品牌舵轮，来自 `ui/public/siduo.svg`
- `assets/favicon.ico` / `assets/apple-touch-icon.png` — 站点图标
- `assets/og-zh.jpg` / `assets/og-en.jpg` — 1200×630 社交分享图（中 / 英）
- `assets/fonts/` — Noto Serif SC / Noto Sans SC 的字符子集（WOFF2），许可见 `OFL.txt`
- `annotations.json` — 中文页界面规则与数据口径标注（含治理网关、保护自检、双宿主）
- `preview-desktop.jpg` / `preview-en.jpg` / `preview-mobile.jpg` — 首屏预览
- `page-settings.json` — 设计工作台画布设置（1440×900、390×844）

## SEO 实现

- **独立语言 URL 与 hreflang**：中文 `/`、English `/en/`；两页均输出 `zh-CN`、`en`、`x-default`（指向中文根页）的自引用与互指。
- **Canonical**：每页指向自己的正式 URL（`https://sd.peger.cn/` 与 `https://sd.peger.cn/en/`）。
- **标题与描述**：中文标题 46 字符、描述 96 字符；English title 55 字符、description 160 字符。覆盖「Windows / Ubuntu / AI 编码总控台 / 多后端 / 治理网关 / 保护自检」等检索词，没有堆砌。
- **正文可抓取**：所有正文、标题、FAQ、对比表都在初始 HTML 中；JS 只负责增强交互（舵轮、演示、标签页、FAQ、菜单），不依赖客户端渲染。
- **语义结构**：单页只有一个 H1，H2/H3 按区块递进；列表、表格、按钮与表单控件语义完整；桌面与移动端内容一致。
- **结构化数据（JSON-LD）**：`WebSite` + `WebPage` + `SoftwareApplication`（`DeveloperApplication`、`Windows x64 (desktop); Ubuntu x86_64 (server mode)`、`v0.6.2`、MIT、免费、下载地址、代码仓库、功能列表含治理网关 / 保护自检 / 服务器模式）。English WebPage URL 已修正为 `https://sd.peger.cn/en/`。没有虚构评分、评论或客户背书。未使用 `FAQPage`：Google 自 2026-05-07 起已对所有站点取消 FAQ 富结果；FAQ 仍以完整的静态 HTML 呈现。
- **社交分享**：完整的 Open Graph 与 Twitter Card，含每语言独立的 1200×630 图片、尺寸与图片 alt。
- **站点地图与 robots**：`sitemap.xml` 列出两个正式 URL 及 `xhtml:link` 语言替代；无 `priority`/`changefreq`；`robots.txt` 指向 sitemap，允许抓取。
- **图标与图片**：SVG favicon、ICO favicon、180×180 apple-touch-icon；图片带宽高；装饰图 `alt=""` 并处于 `aria-hidden` 容器；不在系统关键区块放懒加载图片。
- **性能与缓存**：无外部字体 / 脚本 / 图片请求；字体为按页字符子集（`*-20270102.woff2`，约 212KB + 275KB）且带版本文件名；CSS/JS 用 `?v=20270102` 破缓存。
- **移动可用性**：390×844 下无横向滚动；对比表/保护矩阵转为堆叠；触控目标满足可点击尺寸；语言切换始终在顶栏可见。
- **离线可用**：不使用外部 SVG sprite、不预加载跨源字体，`file://` 打开无错误（CSP 类安全响应头依赖服务器，不在静态文件范围内）。

## 安全响应头（nginx）

配置文件：`/www/server/panel/vhost/nginx/extension/sd.peger.cn/security-headers.conf`（站点 vhost 已 `include` 该目录；另对 vhost 中原有的 HSTS 行追加了 `includeSubDomains` 与 `always`）。

- `Content-Security-Policy`：`default-src 'self'; base-uri 'self'; object-src 'none'; frame-ancestors 'self'; form-action 'none'; img-src 'self' data:; font-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; upgrade-insecure-requests`
- `X-Content-Type-Options: nosniff`
- `X-Frame-Options: SAMEORIGIN`
- `Referrer-Policy: strict-origin-when-cross-origin`
- `Permissions-Policy: camera=(), microphone=(), geolocation=(), payment=(), usb=()`
- `Strict-Transport-Security: max-age=31536000; includeSubDomains`（vhost 中原有 `max-age=31536000`）

页面已移除全部内联可执行脚本与 `.js` class 依赖，所以 `script-src` 不需要 `'unsafe-inline'`；无脚本时由 `<noscript>` 显示全部入场内容。JSON-LD 数据块在 `script-src 'self'` 下工作正常。若以后新增内联脚本或第三方资源，需要同步调整 CSP 并重测控制台。

## 文案与事实来源

页面文案按仓库中的真实能力整理，没有虚构客户、评价、价格或性能数字：

- `README.md` / `README.en.md`：当前能力、默认开关、保护范围、已知限制、双宿主
- `docs/product-strategy.md`：定位（双宿主总控台）与四大支柱
- `docs/adr/0011-tool-invocation-governance-gateway.md`（已采纳）与 `docs/specs/tool-governance-gateway/`：治理网关、三层拦截、保护矩阵、保护自检
- `ui/src/protectionMatrix.ts`：四类后端 × 三层、逐格探测的矩阵推导
- `apps/desktop/src-tauri/src/features.rs`：默认开关（LspDiagnostics、Terminal、RemoteWorkspace、SiduoMcp、TerminalBackend 默认关闭）
- `docs/server-mode.md`、`docs/specs/server-web-mode/`：Ubuntu 服务器模式及其「保护能力不对等」边界；`docs/adr/0012` 仍为提议
- `docs/signing.md`、`.github/workflows/release.yml`：发布链路 Authenticode 签名门禁（安装包实际签名状态以 Releases 为准）
- `docs/specs/collaboration-templates/`：执行阶段真实改动捕获、交接块前置、保留与单阶段取消
- `package.json`、`apps/desktop/src-tauri/tauri.conf.json`：版本 `0.6.2`
- `ui/public/siduo.svg`：品牌标志

所有「界面示意」「交互预览」「演示数据」/ “UI mock” 均已在页面中就地标注；演示不会发起真实任务，也不会调用真实后端。

## 维护要点

- 改配色或字体：改 `tokens.css`；English 的排版差异集中在 `styles.css` 末尾的 `html[lang="en"]` 规则。
- 改两个页面的正文时保持语义同步；交互文案在 `app.js` 顶部的中英文对象中维护。
- 改按钮链接：两页下载 CTA 统一指向 `https://github.com/zuoyunlai/Siduo/releases`。
- 产品能力或版本号变化时，同步更新首屏 `v0.6.2`、页脚、FAQ、`sitemap.xml` 的 `lastmod`（本次原型已改为 2027-01-02），以及两页的 JSON-LD / OG / meta 文案。
- 若文字新增了未收录字符，按 `index.html`、`en/index.html`、`app.js` 重新生成字体子集，并改用新的带日期文件名；不要给 `@font-face` URL 加查询串（在 `file://` 下会触发 CORS，破坏离线浏览）。
- HTTPS 已启用：两页的 `canonical`、`hreflang`、`og:url`、`og:image`、`twitter:image`、JSON-LD URL 以及 `robots.txt` / `sitemap.xml` 均已使用 `https://`。以后若更换域名或协议，需要同步这些位置并重跑 SEO 检查。

```powershell
# 示例：重新生成字体子集（需要 fonttools 与 brotli；.chars.txt 由三处文本合并去重得到）
pyftsubset "C:\Windows\Fonts\NotoSerifSC-VF.ttf" --text-file=.chars.txt --flavor=woff2 `
  --output-file=assets/fonts/serif-sc-sub-YYYYMMDD.woff2 --layout-features='kern,liga,locl,ccmp,mark,mkmk'
pyftsubset "C:\Windows\Fonts\NotoSansSC-VF.ttf" --text-file=.chars.txt --flavor=woff2 `
  --output-file=assets/fonts/sans-sc-sub-YYYYMMDD.woff2 --layout-features='kern,liga,locl,ccmp,mark,mkmk,tnum'
```

## 验证记录

- **v0.6.2 原型（本地，2027-01-02）**：中英文在 1440、1280、1180、1080、1024、820、768、390 宽度下均无横向滚动、无控制台错误；字体 2 个成功加载；舵轮、审批台三态与允许 / 拒绝、编队预览、标签页、FAQ（含 q10）、移动菜单（9 项）、语言切换全部通过；`data-reveal` 38 项全部触发。**尚未部署，线上仍为 v0.6.1。**
- 本地与线上 Chrome：中文 / English 在 1440、1280、1180、1024、768、390 宽度下均无横向滚动、无控制台错误；断点处导航（中文 ≤1080 / English ≤1180 折叠为菜单）工作正常。
- 交互验证通过：舵轮节点切换、审批台三态与允许/拒绝、编队预览（含「同一后端 / 三种不同后端」提示）、标签页切换、FAQ 单项展开、移动菜单开合、语言切换双向跳转与标题/语言正确。
- `file://` 直接打开两个页面：字体加载成功、内联图标渲染、无控制台错误或失败请求。
- 中文页 `check_design`：仅剩一项非阻断提示「全页字号种类较多（26 种）」，无溢出、叠字、截断或对比度问题。
- `bt-seo` 线上检查（`page_checks.py`）：中文 44 项、English 47 项，**Critical / High / Medium / Low 均为 0**。
- `bt-seo` 元数据模板检测：两页均 `templated: false`，站点风险 `low`（启发式）。
- `bt-seo` sitemap 发现与展开：`robots.txt` 声明有效，`sitemap.xml` 有效，2 个 URL、2 个唯一 URL、`lastmod` 全部合法、跨站/重复/无效 URL 均为 0。
- `bt-seo` English 内容质量（启发式）：`overall_quality 73`、`filler_score 0`、无 flags；仅作参考，不代表 Google 实际信号。
- HTTPS 验证：`https://sd.peger.cn/` 与 `https://sd.peger.cn/en/` 均返回 200；`http://` 根路径与 `/en/` 均 301 跳转到对应的 HTTPS 地址；证书由 TrustAsia 签发，宝塔显示到期日 2027-03-30。
- 安全响应头验证：HTTPS 200 与 HTTP 301 均返回 CSP、`nosniff`、`X-Frame-Options`、Referrer-Policy、Permissions-Policy 与带 `includeSubDomains` 的 HSTS。
- 线上 Chrome（启用上述 CSP 后）：两个语言页 200，字体与内联图标正常，舵轮、审批台、标签页、FAQ 与语言切换均正常；控制台 **0 error / 0 warning**，无 CSP 拦截；滚动入场 `[data-reveal].is-visible` 正常触发。
- `bt-seo` `transport_check.py`（HTTPS）：**Critical / High / Medium / Low 全部为 0**；仅剩 1 条 Info：`www.sd.peger.cn` 子域未解析（当前站点只使用裸域）。

## 线上部署
- **当前线上仍是 v0.6.1（2026-12-30 部署）**；以下为既有部署记录。v0.6.2 原型须在正式 Release 发布、用户确认后，再按同样流程（先全站备份，再上传两页 HTML、CSS、JS、字体、OG、robots、sitemap）部署；`lastmod` 已为 2027-01-02 预置。

- 中文地址：<https://sd.peger.cn/>；English：<https://sd.peger.cn/en/>
- 服务器：`118.145.213.19`；站点根目录：`/www/wwwroot/sd.peger.cn`（宝塔站点 `sd.peger.cn`，nginx）
- 双语站首次部署：2026-12-30 20:11 CST；HTTPS 元数据更新：20:16 CST；CSP 兼容改造与安全响应头上线：20:27 CST
- 本次站点更新前完整备份：`/www/backup/sd.peger.cn-20261230-202741.tar.gz`
- 本次 nginx 配置备份：`/www/backup/nginx-sd.peger.cn-20261230-202746/`（原 `sd.peger.cn.conf` 与 extension 目录）
- HTTPS 元数据更新前完整备份：`/www/backup/sd.peger.cn-20261230-201655.tar.gz`
- 双语站部署前完整备份：`/www/backup/sd.peger.cn-20261230-201101.tar.gz`
- 首次部署前默认页备份：`/www/backup/sd.peger.cn-20261230-134432.tar.gz`
- 上线内容：两页 HTML、CSS、JS、字体、图标、OG 图、`robots.txt`、`sitemap.xml`；未上传 `README.md`、`annotations.json`、预览图、设计工作台配置
- HTTPS：已启用（TrustAsia 证书，宝塔显示 2027-03-30 到期）；HTTP 强制 301 到 HTTPS；两页 SEO URL 均已切换为 `https://`，网页内已无 `http://sd.peger.cn` 引用。
- 安全响应头：已通过 nginx 扩展配置上线；若以后在宝塔面板重新保存 SSL / 站点配置，建议复查 vhost 中的 HSTS 行是否仍带 `includeSubDomains`，以及扩展配置是否保留。
