# 原生控件主题一致性 — Tech

- 关联 `PRODUCT.md`：`docs/specs/native-control-theming/PRODUCT.md`

## 现状代码

- `ui/src/styles.css` 基础层只设置了 `color-scheme: light/dark`、`::selection`，没有全局 `accent-color`。全仓 36 个 `<input type="checkbox">` 中只有 11 个显式带 `accent-primary`，其余 25 个（如 `GeneralSettings.tsx:144`、`Composer.tsx:1259`、`McpRegistrySettings.tsx:617`）使用 Chromium 默认蓝色。
- 4 个设置面板直接渲染 `<input type="file">`：`AppSettings.tsx:195`（导入应用 HTML）、`RecipeSettings.tsx:756`（导入配方）、`SkillSettings.tsx:627`（导入技能）、`ThemeSettings.tsx:299`（选择主题文件）。对照组 `TeamAssetsSettings.tsx:180` 与 `Composer.tsx:1183` 已经把输入设为 `sr-only` / `hidden` 并配主题化触发元素。
- `ui/src/theme/mode.ts::applyThemeMode()` 只操作 DOM（`applyPalette` / `applyTheme` / 切换 `html.dark`），从不通知原生窗口；`apps/desktop/src-tauri/tauri.conf.json` 窗口为默认原生标题栏（无 decorations/theme 字段），capability `default.json` 只有 `allow-set-window-title`，没有 `core:window:allow-set-theme`。

## 方案要点

- **复选框/单选（FR-001）**：在 `styles.css` 的 `@layer base` 增加
  `input[type="checkbox"], input[type="radio"] { accent-color: var(--primary); }`。一处规则覆盖全部 36 个复选框（显式 `accent-primary` 的 11 个等价，保留类名不动）。
- **文件选择入口（FR-002）**：4 处改为
  `<label className="inline-flex w-fit cursor-pointer items-center gap-1.5 rounded-md border border-border px-3 py-1.5 text-sm hover:bg-accent"> <Upload className="h-3.5 w-3.5" /> {t("选择…文件")} <input type="file" accept=… aria-label={原 t() 文案} className="sr-only" onChange={…; event.target.value = ""} /> </label>`。
  保留原 `aria-label` 与 `onChange` 读取逻辑；追加 `event.target.value = ""` 让重复选择同一文件也能触发 change（与 TeamAssetsSettings 一致）。AppSettings/RecipeSettings/SkillSettings 已有 `Upload` 图标导入，ThemeSettings 补 `Upload` 导入。
- **标题栏同步（FR-003）**：在 `ui/src/theme/mode.ts` 增加内部函数 `syncNativeWindowTheme(resolved)`：仅当 `typeof window !== "undefined"` 且 `(window as { isTauri?: boolean }).isTauri` 为真时，动态 `import("@tauri-apps/api/window")` 并调用 `getCurrentWindow().setTheme(resolved)`，用 `.catch(() => {})` 吞掉原生调用失败。`applyThemeMode` 在解析出 `resolved` 后立即调用它；桌面启动由 `useAppEffects.ts:138` 的 `applyThemeMode(loadThemeMode())` 与 system 监听自动覆盖，所有 mode 切换（含 system）都经过 `applyThemeMode`。
  用 `window.isTauri` 判断而不是静态导入 `isTauri`，避免既有大量部分 mock `@tauri-apps/api/core` 的测试文件因为缺少 `isTauri` 导出而报错；动态 import 也避免把原生窗口模块带进浏览器路径。
- **权限（FR-004）**：`apps/desktop/src-tauri/capabilities/default.json` 的 `permissions` 追加 `core:window:allow-set-theme`（已在 `gen/schemas/desktop-schema.json` 中确认该 permission id 存在）。
- **规格**：本目录 + `docs/specs/README.md` 登记。
- 未选方案：逐个给 25 个复选框补 `accent-primary`（重复 25 处，漏改风险高）；用 CSS 重绘 checkbox（工作量大、易损可用性）；为标题栏启用 `decorations:false` 自绘（超范围、失去系统窗口能力）。

## 宪法检查

- [x] I. 规格先行：本目录先于实现写入用户可见行为。
- [x] II. 验证门禁：`mode.test.ts` 新增标题栏同步断言；`ui test` / `ui build` / `check:specs`。
- [x] III. 安全边界：仅追加一项窗口主题权限，未放宽其他权限；文件读取逻辑不变。
- [x] IV. 补丁与依赖：无新增依赖；仅一条 CSS 规则与一个 capability 条目。
- [x] V. 许可证与来源：未复制外部代码。
- [x] VI. 界面与文案：文件选择标签复用现有 `t()` key；复选框跟随主题 token。
- [x] VII. 简单优先与可回滚：三条局部改动，撤回即恢复原状。

## 风险

- `setTheme` 在非 Windows 或旧 WebView2 上可能失败：`.catch` 静默，DOM 主题不受影响。
- 若真实运行时 `window.isTauri` 不可用，标题栏同步不会发生；需真机复核一次（可在 DevTools 检查标题栏随主题切换）。
- 改为 `sr-only` 输入后，键盘 Tab 焦点是否仍可见：`sr-only` 的 input 可获得焦点但视觉焦点在包裹 label 上未必显示（浏览器对 `:focus-within` 支持）；保留原生 `aria-label`，不改变屏幕阅读器可访问名。后续可加 `focus-within:ring`（本次未改）。
- CSS 基础规则对所有 checkbox（含 markdown 任务列表）生效，视觉上只是 accent 从默认蓝变成主题 primary。

## 测试

- `ui/src/theme/mode.test.ts`：新增「桌面运行时调用 setTheme」「浏览器模式不调用」用例（mock `@tauri-apps/api/window`）。
- `AppSettings.test.tsx` / `RecipeSettings.test.tsx` / `SkillSettings.test.tsx` / `ThemeSettings.test.tsx`：各新增一条「通过主题化文件入口读取文件到对应输入框」用例，断言输入为 `sr-only` 且位于带边框的 `<label>` 内。
- 源码扫描（人工/脚本）：可见裸 `<input type="file">` 为 0；未显式 accent 的 checkbox 由基础规则覆盖。
- 运行 `npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`；`scripts/presubmit.ps1` 在 Zoder 运行中会被脚本拒绝，需关闭后补跑。

## 回滚

- 删除 `styles.css` 中新增的 `accent-color` 规则、把 4 处 label 还原为裸 `<input type="file">`、删除 `mode.ts` 的 `syncNativeWindowTheme` 调用与 capability 中的 `core:window:allow-set-theme` 即可，无数据迁移。

## 复杂度跟踪

无。
