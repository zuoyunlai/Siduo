# 原生控件主题一致性

- ID：`native-control-theming`
- 状态：已实现

## 意图

界面里仍有一些由 WebView2 / 系统原生绘制的控件不跟随 Zoder 主题：大量复选框用浏览器默认的蓝色强调色，4 个设置面板直接显示原生「选择文件」控件，窗口标题栏只跟随 Windows 系统明暗而不跟随应用主题。本规格让这三处与既有主题令牌保持一致。

## 目标

- 全应用所有 `<input type="checkbox">` / `<input type="radio">` 的选中强调色统一使用主题 `--primary`，无需逐处补类名。
- 设置面板中所有「选择文件」入口改为主题化的按钮/标签，隐藏原生文件输入；点击后仍由系统文件选择窗口完成选择。
- 应用主题（light / dark / system 解析后的结果）变化时，同步 Windows 原生窗口标题栏的明暗，使标题栏与窗口内容同主题。
- 不改变既有选择文件后的数据流（仍把文件文本读入对应 textarea / JSON 编辑器）。

## 非目标

- 不替换 WebView2 展开后的 `<select>` 弹层、原生 date/datetime-local 选择器、`title` 原生 tooltip（留待后续独立处理）。
- 不主题化系统级窗口：`rfd::AsyncFileDialog` 选择器、启动失败消息框、资源管理器。
- 不改变系统级「选择文件」窗口的外观（OS 控制），只替换触发它的页面内控件。
- 不新增依赖、不改设置 schema。

## 功能需求

- **FR-001**：`styles.css` 的基础层必须为 `input[type="checkbox"]` 与 `input[type="radio"]` 设置 `accent-color: var(--primary)`，覆盖所有未显式写 accent 类的复选框。
- **FR-002**：应用设置、配方导入、技能导入、主题导入 4 个面板不得直接渲染可见的 `<input type="file">`；必须用带主题边框/悬停样式的 `<label>`（内含 `sr-only` 文件输入与图标+文案）作为触发器，保留原 `aria-label` 与选择后的读取逻辑；同一文件重选需能再次触发 `change`。
- **FR-003**：`applyThemeMode(mode)` 解析出 `light` / `dark` 后，在桌面运行时调用 `getCurrentWindow().setTheme(resolved)` 同步原生窗口标题栏；浏览器模式不调用且不抛错；调用失败静默忽略，不影响 DOM 主题应用。
- **FR-004**：Tauri capability 只追加 `core:window:allow-set-theme` 一项窗口主题权限。

## 验收标准

- **AC-001**（FR-001）：`styles.css` 的基础层存在 `input[type="checkbox"], input[type="radio"] { accent-color: var(--primary); }`；组件单测/源码扫描确认不再依赖浏览器默认强调色。
- **AC-002**（FR-002）：应用设置、配方导入、技能导入、主题导入 4 个面板中的 `<input type="file">` 都带 `sr-only` 并位于主题化 `<label>` 内；这 4 个面板的导入测试仍能把文件文本读入对应输入框。
- **AC-003**（FR-003）：`mode.test.ts` 断言桌面运行时 `setTheme("dark")` / `setTheme("light")` 被调用；非 Tauri 环境不调用也不报错。
- **AC-004**（FR-004）：`capabilities/default.json` 含 `core:window:allow-set-theme`。

## 成功标准

- **SC-001**：未显式设置 accent 的无障碍复选框数量从 25 降到 0（统一由基础层规则覆盖）。
- **SC-002**：源码扫描可见原生 `<input type="file">`（无 `sr-only` / `hidden`）数量从 4 降到 0。
- **SC-003**：`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs` 退出码均为 0。

## 不变量

- 文件选择后的文本读取与状态更新逻辑不变（`accept` 过滤不变）。
- 复选框既有 `accent-primary` 显式类名保留、仍等价；禁用态表现不变。
- 主题解析规则（light / dark / system）与 DOM class / CSS 变量应用顺序不变。
- 浏览器模式（无 Tauri 运行时）行为不变，不因缺少原生窗口 API 抛错。

## 假设

- Tauri v2 在 Windows 上的 `Window::set_theme` 会切换原生标题栏明暗（由 `core:window:allow-set-theme` 权限门控）。
- 桌面运行时 `window.isTauri` 为真（与 `@tauri-apps/api/core` 的 `isTauri()` 判据一致）。
- 复选框/单选的强调色仅由 CSS `accent-color` 决定，无需替换成自绘控件。
