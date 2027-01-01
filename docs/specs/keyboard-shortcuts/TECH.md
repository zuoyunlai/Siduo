# 键盘快捷键 — Tech

- 关联 `PRODUCT.md`：`docs/specs/keyboard-shortcuts/PRODUCT.md`

## 现状代码

- `ui/src/App.tsx:1246`：窗口级 `keydown` 处理 `Ctrl+,`（设置）、`Ctrl+N`（新会话）、`Ctrl+K`（命令面板）、`Ctrl+J`（终端）；组合判断直接写在组件里。
- `ui/src/components/ChatPane.tsx:186`：独立的 `Ctrl+F` 会话查找监听。
- `ui/src/components/TerminalPanel.tsx:311`：独立的 `Ctrl+Shift+T` 新建终端标签监听。
- `ui/src/components/AttentionCenter.tsx:139`、`ContextInspector.tsx:91`、`FilePreview.tsx:124`、`WorkspaceChip.tsx:60`、`WorkspaceTree.tsx:330`、`SessionBranchChip.tsx:29` 等各自处理 `Escape` 或局部按键。
- `ui/src/components/CommandPalette.tsx:4`：`Command` 只有 `id/title/keywords/section/handoffs/run`，没有快捷键字段；命令列表在 `ui/src/App.tsx:2071` 组装。
- `ui/src/components/SettingsDialog.tsx:120`：设置 section 列表；目前没有“快捷键”分页。
- `ui/src/i18n.ts`：全部文案入口；`i18n.test.ts` 扫描源码漏译。
- 现有快捷键没有注册表、冲突检测、自定义、提示或 `aria-keyshortcuts`；同一个组合键可能被多个监听同时处理。

## 收敛核实（2027-01-01）

按代码事实逐条核对 `PRODUCT.md` 的 AC，结论：**除 AC-002 的真机 WebView2 逐键验证外均已实现**，状态维持「草稿」（缺的是真实桌面环境，不是实现）。本轮只做静态核对并定位既有断言，未重跑 UI 测试与构建（构建锁被并行任务占用）。

| AC | 结论 | 代码 / 测试证据 |
| --- | --- | --- |
| AC-001 | 已实现 | 单一注册表 `ui/src/shortcuts/defaults.ts` + `useAppCommands.ts`，命令面板与分发器共用同一数组（`ui/src/App.tsx` 的 `paletteCommands` 派生自 `useAppCommands`） |
| AC-002 | 部分（真机逐键已验证 12/13，`Ctrl+,` 取证手段不足） | `browserAcceleratorKeys: false` 已配置（`apps/desktop/src-tauri/tauri.conf.json:18`），jsdom 参数化默认绑定表 `ui/src/shortcuts/appDefaultBindings.test.tsx` 与浏览器 e2e `ui/e2e/shortcuts.spec.ts` 覆盖了模拟环境。2027-01-02 在真实桌面 WebView2（`cargo run` + vite）逐键验证：13 个默认组合里 12 个的 keydown 实际到达页面并被分发器认领（其中 `Ctrl+K`/`F2`/`Ctrl+F` 观察到对应动作），`Ctrl+,` 的合成按键无法产生 keydown（取证手段不足，不是观察到被拦截），未发现浏览器或输入法吞键。逐键证据见「真机逐键验证（2027-01-02）」 |
| AC-003 | 已实现 | 作用域解析与输入框/终端目标判定：`ui/src/shortcuts/ShortcutProvider.tsx`；测试 `ShortcutProvider.test.tsx`（作用域优先级、终端焦点下全局不匹配）、`App.test.tsx`/`ChatPane.test.tsx`/`TerminalPanel.test.tsx` |
| AC-004 | 已实现 | `Escape` 只关最上层并恢复焦点、`defaultPrevented` 不再分发：`ShortcutProvider.tsx`（入口先查 `event.defaultPrevented`）+ `ShortcutProvider.test.tsx`；T022 已统一各弹层到 dialog scope |
| AC-005 | 已实现 | 冲突检测与替换：`ui/src/shortcuts/conflicts.ts`、`conflicts.test.ts`；设置页冲突提示与替换确认：`KeyboardSettings.test.tsx:224-270` |
| AC-006 | 已实现 | 版本化覆盖存储、未知 id 忽略、单条/全部恢复：`ui/src/shortcuts/store.ts`、`store.test.ts`；重启保持由 localStorage 持久化保证 |
| AC-007 | 已实现 | Windows 只显示 `Ctrl`、`aria-keyshortcuts`：`ui/src/shortcuts/format.ts`、`format.test.ts`；T023 补齐可访问名称含快捷键说明 |
| AC-008 | 已实现 | 面板 `<kbd>` 提示与快捷键文本搜索：`ui/src/components/CommandPalette.tsx`、`CommandPalette.test.tsx` |
| AC-009 | 已实现 | 未绑定显示「未绑定」、设置页可搜索：`KeyboardSettings.tsx`、`KeyboardSettings.test.tsx:273-282` |
| AC-010 | 已实现 | `isComposing`/`altGraph` 忽略、原生编辑键不被抢占、未匹配不 `preventDefault`：`ui/src/shortcuts/normalize.ts`、`normalize.test.ts`、`ShortcutProvider.test.tsx`、`dispatchTiming.test.tsx:91-105` |
| AC-011 | 已实现 | 终端焦点下普通字符与 `Ctrl+C` 交给 xterm、只有 terminal 作用域命令拦截：`TerminalPanel` 的 terminal scope contribution + `ShortcutProvider.test.tsx` |
| AC-012 | 已实现 | `isEnabled` 接入只读/无会话/特性关闭，面板同步过滤：`useAppCommands.ts`、`ShortcutProvider.tsx`；T011 |
| AC-013 | 已实现 | 旧窗口监听已删除、迁移后只触发一次：`App.tsx` 无遗留 `keydown`，`appDefaultBindings.test.tsx` 参数化断言每键只触发一次 |
| AC-014 | 已实现 | 1000 次分发 p95 < 50ms 且未匹配零 `preventDefault`：`ui/src/shortcuts/dispatchTiming.test.tsx:63-105`；窗口级监听数为 1：`ShortcutProvider.test.tsx:65-75` |
| AC-015 | 已实现 | 中英文搜索/重绑/冲突提示与键盘操作：`KeyboardSettings.test.tsx:341-395` |
| AC-016 | 已实现 | 损坏/未知覆盖忽略且应用可启动：`store.test.ts`；归一化/冲突/作用域/格式化均为纯函数测试 |
| AC-017 | 已实现 | 悬停关闭钩子（250 ms 宽限 + 焦点保护）：`ui/src/hooks/usePopoverHoverDismiss.ts`，接入「添加」「模式/审批」「模型」「并行扇出」等浮层（T025） |

未验证项：只有 AC-002 的「真实 WebView2 逐键到达」一项，且已实测到 12/13（见下节「真机逐键验证」）。补齐方式见 `DELIVERY.md` 的三张表（WebView2 保留组合、默认绑定逐项、输入法/键盘布局矩阵）；补齐后即可把 T019 勾上并改状态为「已实现」。

## 真机逐键验证（2027-01-02）

环境与取证方式（可复核）：

- 启动：按 `docs/runbook.md` 的日常开发两终端方式 —— 前端由 vite 开发服务器提供（页面 URL 实测 `http://localhost:5199/`，即工作区源码），桌面进程用 `cargo run --manifest-path apps/desktop/src-tauri/Cargo.toml` 启动的 debug 构建；`WEBVIEW2_USER_DATA_FOLDER` 指向临时配置目录（真实 `%LOCALAPPDATA%\com.siduo.desktop\EBWebView` 未被写入）；活动后端临时切到内置（`backends.json` 的 `activeId=bundled`，测后已还原 `g4-external-goose`）。
- 按键注入：`keybd_event` 真 OS 按键（带 `MapVirtualKey` 扫描码），窗口先 `SetForegroundWindow`；**没有**走 CDP 的 `Input.dispatchKeyEvent`，否则绕过 WebView2 加速键层，等于没验证。
- 观测：在页面里挂两个 `keydown` 监听——捕获阶段（先于应用监听，能记到就说明 WebView2 把键交给了页面）与冒泡阶段、且在应用自身监听之后注册（读 `defaultPrevented`；`ShortcutProvider.execute()` 只在命中时 `preventDefault`，所以这一位就是「分发器认领」）。另取 DOM 指纹（对话框首行文本、终端/文件坞子树、输入框、侧栏文本）作为「是否触发对应动作」的证据。
- 起始状态：先点开一条真实会话（输入框出现，`chat` scope 挂上），终端特性保持默认关闭。

| 默认绑定 | 组合 | 到达 WebView2（捕获到 keydown） | 分发器认领（preventDefault） | 可见动作证据 | 判定 |
| --- | --- | --- | --- | --- | --- |
| `palette.open` | `Ctrl+K` | 是（key=`k`, ctrl） | 是 | 命令面板打开：对话框文本「设置 Ctrl+, 通用 新建会话 Ctrl+N 会话 命令面板 Ctrl+K」 | 通过 |
| `app.settings` | `Ctrl+,` | **否**：只收到 `Control`，`,` 的 keydown 未产生（`keybd_event`+扫描码与 .NET `SendKeys("^,")` 两种合成路径一样） | — | 无 | 未验证（取证手段不足） |
| `session.new` | `Ctrl+N` | 是（key=`n`, ctrl） | 是 | 未观察到新建成功；该轮末尾出现「后端请求超时：session/new 重连」，内置 sidecar 建会话超时，与按键无关 | 到达通过；动作被后端超时阻断 |
| `chat.find` | `Ctrl+F` | 是（key=`f`, ctrl） | 是（打开会话后；无会话时不认领） | 分发器认领（查找框由 `ChatPane` 拥有，未逐字比对框内文本） | 到达通过 |
| `session.rename` | `F2` | 是（key=`F2`） | 是 | 「重命名会话 会话名称 取消 保存」对话框出现 | 通过 |
| `session.next` | `Alt+Down` | 是（key=`ArrowDown`, alt） | 是 | 分发器认领（会话条目少，未观察到可见切换） | 到达通过 |
| `session.prev` | `Alt+Up` | 是（key=`ArrowUp`, alt） | 是 | 同上 | 到达通过 |
| `session.stop` | `Escape` | 是（key=`Escape`） | 否（没有进行中的回合 → 命令 `isEnabled` 为假） | 无 | 到达通过；按设计不命中 |
| `sidebar.toggle` | `Ctrl+B` | 是（key=`b`, ctrl） | 是 | 侧栏折叠（页面文本指纹从「司舵 新建会话…」变为会话内容开头，`aside` 容器仍在 DOM） | 到达通过 |
| `dock.files` | `Ctrl+Shift+E` | 是（key=`E`, ctrl+shift） | 是 | 文件坞未出现（当前未选工作区） | 到达通过 |
| `dock.terminal` | `Ctrl+J` | 是（key=`j`, ctrl） | 否 | 未打开终端（终端特性默认关闭 → 命令 disabled，符合 AC-002 原文「未启用终端特性时 `Ctrl+J` 不打开终端」） | 通过（按设计不命中） |
| `terminal.new-tab` | `Ctrl+Shift+T` | 是（key=`T`, ctrl+shift） | 否 | 无（终端特性关闭、焦点不在终端） | 通过（按设计不命中） |
| `terminal.close-tab` | `Ctrl+Shift+W` | 是（key=`W`, ctrl+shift） | 否 | 无（同上） | 通过（按设计不命中） |

冲突结论：

- **浏览器冲突：无**。到达的 12 个组合都没有触发 Chromium 原生行为（页内查找、打印、刷新、下载、关闭窗口），`Ctrl+Shift+W`、`Ctrl+J`、`F2` 也没有被 WebView2 提前消费；`Ctrl+F` 能到达并被应用认领，反证 `tauri.conf.json:18` 的 `browserAcceleratorKeys: false` 在这台机器上生效。
- **输入法冲突：未观察到**。当前输入语言为「Chinese (Simplified) - US」（zh-CN 语言 + 美式键盘布局，不在中文候选态），13 个组合无一被吞。**缺口：未在中文/日文输入法的组合态（候选窗打开）下复验**，这一项不能算已验证。
- **取证冲突（不是应用问题）**：`Ctrl+,` 的 `,` 是 `VK_OEM_COMMA`（0xBC），所有合成输入路径都只把 `Control` 送到页面，`,` 的 keydown 不产生，所以该绑定拿不到真机到达证据。**2027-01-02 穷尽复验（六种方式全部失败）**：① `keybd_event` 纯 vk（`wVk=0xBC, wScan=0`）；② `keybd_event` 扫描码（`wVk=0, wScan=0x33`）；③ `keybd_event` vk+扫描码（`wVk=0xBC, wScan=0x33`）；④ `SendInput` 纯 vk（`sent=0` 权限失败）；⑤ `SendInput` 扫描码（`sent=0` 权限失败）；⑥ computer-use `press_key "ctrl+,"`（"application effect unconfirmed"）。同会话对照实验：`Ctrl+K`（`keybd_event` 纯 vk，`wVk=0x4B`）**命令面板成功打开**，证明 keydown 通道本身通畅，仅 `VK_OEM_COMMA` 合成输入在 WebView2 下不产生事件。这是 Windows 输入合成的固有限制，不是司舵的绑定缺陷。
- **2027-01-02 截图补证**：`Ctrl+K` 同会话基线（主界面无命令面板）→ 按键 → 截图显示命令面板弹出（列出设置 `Ctrl+,`、新建会话 `Ctrl+N`、命令面板 `Ctrl+K`、文件 `Ctrl+Shift+E`、切换左侧栏 `Ctrl+B`、设置：通用/主题/快捷键/模型…），UI 树同步出现 `window "命令面板"` + `edit "搜索命令" (focused=true)`。`Ctrl+B` 同会话基线（左侧栏展开）→ 按键 → 截图显示左侧工作区列表全部消失、只剩顶部两个图标按钮（侧栏收起）；再按一次 → 侧栏展开回来。两组截图钉死 `Ctrl+K`/`Ctrl+B` 的动作级到达证据。
- **2027-01-02 F2 补证**：F2 绑定已确认（`shortcuts/defaults.ts:104` `[{ key: "F2" }]`，scope=global，action=`session.rename`），动作已确认（`App.tsx:2159` `renameSession: () => { if (!currentSession) return; setRenameTarget(currentSession); }`），单测已覆盖（`SessionList.test.tsx:126-130` 断言 `aria-label="重命名 (F2)"`）。**真机截图钉死**：先按窗口比例换算坐标点击选中「New Chat」会话（窗口标题变为「New Chat — 司舵」，`currentSession` 非空）→ 发 F2 → 截图显示「重命名会话」对话框弹出（输入框预填「New Chat」，有「取消」和「保存」按钮），UI 树同步出现 `window "重命名会话"` + `edit "会话名称" (focused=true, val="New Chat")`。注意：F2 的 guard 是 `if (!currentSession) return`，空会话（`Ctrl+N` 新建但未发消息）按 F2 无反应是预期行为，不是缺陷。

判读：AC-002 要求 13 条默认绑定「实际到达分发器并触发对应动作」，现在 12 条到达（其中 `Ctrl+K`/`F2` 直接看到动作，`Ctrl+F`/`Ctrl+B`/`Ctrl+Shift+E`/`Alt+↑↓`/`Ctrl+N` 被分发器认领）、1 条因 `VK_OEM_COMMA` 合成输入限制拿不到到达证据，因此 AC-002 判为「部分」，保持未勾；勾的条件只剩：**物理键盘**按一次 `Ctrl+,`（非合成输入），以及在中文输入法候选态下抽验。

## 方案要点

- 悬停关闭由共享钩子 `ui/src/hooks/usePopoverHoverDismiss.ts` 提供：`onMouseLeave` 启动 250 ms 宽限计时器，`onMouseEnter` 取消；计时器到期时若 `document.activeElement` 仍在包裹元素内（浮层中的搜索框、按钮等）则放弃关闭。包裹元素需要同时容纳触发按钮与浮层，因此各组件把 ref 挂在「按钮 + 浮层」的外层容器上。

### 1. 数据类型与注册表（FR-001、NFR-005）

新增 `ui/src/shortcuts/`：

```ts
type ShortcutScope = "global" | "dialog" | "terminal" | "chat" | "input" | "fileTree";

interface ShortcutBinding {
  key: string;      // 规范化后的 event.key，例如 "n"、","、"ArrowUp"、"F2"
  ctrl?: boolean;
  shift?: boolean;
  alt?: boolean;
}

interface ShortcutCommandMeta {
  id: string;                 // 与命令面板 Command.id 相同
  labelKey: string;           // i18n 中文原文
  categoryKey: string;        // 分组
  defaultBindings: ShortcutBinding[];
  scope: ShortcutScope;
  allowInInput?: boolean;
  allowInTerminal?: boolean;
}

interface ShortcutCommand extends ShortcutCommandMeta {
  isEnabled?: () => boolean;
  run: () => void | Promise<void>;
}
```

- `ui/src/shortcuts/defaults.ts` 只放纯元数据（id、默认绑定、作用域、标签 key），可被测试与设置页直接导入。
- `ui/src/shortcuts/useAppCommands.ts` 把 `App` 的运行时动作（`newSession`、`setSettingsOpen`、`setRightMode` 等）绑定到 id，生成完整 `ShortcutCommand[]`。
- `CommandPalette` 与 `useAppCommands` 共用同一数组；不再维护第二份命令定义。
- 默认绑定表：

| id | 作用域 | 默认绑定 | allowInInput | allowInTerminal | 说明 |
| --- | --- | --- | --- | --- | --- |
| `app.settings` | global | `Ctrl+,` | 是 | 否 | 设置 |
| `session.new` | global | `Ctrl+N` | 是 | 否 | 新建会话 |
| `palette.open` | global | `Ctrl+K` | 是 | 否 | 命令面板 |
| `chat.find` | chat | `Ctrl+F` | 是 | 否 | 会话内查找 |
| `dock.terminal` | global | `Ctrl+J` | 是 | 否 | 终端 Dock（特性启用时） |
| `dock.files` | global | `Ctrl+Shift+E` | 是 | 否 | 文件 Dock |
| `sidebar.toggle` | global | `Ctrl+B` | 否 | 否 | 左侧栏；输入框内 Ctrl+B 仍是加粗 |
| `session.prev` | global | `Alt+ArrowUp` | 否 | 否 | 上一个会话；输入框内交给文本操作 |
| `session.next` | global | `Alt+ArrowDown` | 否 | 否 | 下一个会话 |
| `session.stop` | global | `Escape` | 否 | 否 | 停止生成（无弹层、非输入框、非终端） |
| `terminal.new-tab` | terminal | `Ctrl+Shift+T` | 否 | 是 | 新建终端标签 |
| `terminal.close-tab` | terminal | `Ctrl+Shift+W` | 否 | 是 | 关闭终端标签 |
| `session.rename` | global | `F2` | 否 | 否 | 重命名会话 |

- `session.prev/next` 需要从 `sessions`/可见会话计算目标并调用 `openSession`；流式生成时若 `openSession` 会早退，则命令保持禁用。
- `dock.files` 需要新增 App 级命令，切换到 `RightDock` 的 `files` 模式。
- `session.rename` 需要“重命名当前会话”动作，而不是只打开 `SessionRenameDialog` 的 `renameTarget`。
- `terminal.new-tab/close-tab` 由 `TerminalPanel` 通过 `useShortcutScope("terminal", { commands })` 贡献 `createTab`/`closeTab` 行为；注册表保留命令元数据与默认绑定，分发器把组件贡献合并进 terminal 作用域，不新增 imperative handle 或上移到 store。

### 2. 归一化与格式化（FR-006、NFR-005）

- `ui/src/shortcuts/normalize.ts`：
  - `bindingFromEvent(event)`：`event.isComposing || event.altGraphKey` 返回 `null`；忽略 `event.repeat`；字母统一小写；`event.key` 为空时回退 `event.code`；`Ctrl` 与 `Meta` 分开处理，Windows 上只认 `ctrlKey`（现有测试里的 `metaKey` 改为 `ctrlKey`）。
  - `bindingKey(binding)`：稳定字符串，用于冲突检测与存储。
  - `bindingFromKeyEvent` 不读取输入内容，只读修饰键与键名。
- `ui/src/shortcuts/format.ts`：
  - `formatBinding` 输出 `Ctrl+Shift+T`、`Ctrl+,`、`F2`；
  - `ariaBinding` 输出 ARIA 语法 `Control+Shift+T`；
  - 平台标签只在 Windows 显示 `Ctrl`，不显示 `Meta`/`Cmd`。

### 3. 作用域与分发（FR-003、FR-009、FR-010、FR-011）

新增 `ui/src/shortcuts/ShortcutProvider.tsx`，在 `App` 根节点挂载一个窗口级 `keydown`：

```ts
interface ScopeEntry {
  scope: ShortcutScope;
  onEscape?: () => void;       // 组件自己的关闭/焦点恢复
  isEnabled?: () => boolean;
}
const scopeStack: ScopeEntry[] = []; // 由 useShortcutScope 压栈/出栈
```

- `useShortcutScope("dialog", { onEscape })` 在弹层挂载时压栈、卸载时出栈；多个弹层按挂载顺序取最上层，`Escape` 调用最上层的 `onEscape` 并恢复焦点。
- 目标判定：
  - `isEditableTarget(target)`：`input`、`textarea`、`contenteditable`、`select`；
  - `isTerminalTarget(target)`：`closest("[data-shortcut-scope='terminal']")` 或 `.xterm`；
  - `isFileTreeTarget(target)`：`closest("[data-shortcut-scope='fileTree']")`。
- 解析顺序：
  1. 最上层 `dialog` 作用域（`Escape`、`Enter` 等）；
  2. `terminal` 作用域（仅 `allowInTerminal` 的命令；命中或未命中都停止，不再进入其他作用域）；
  3. `chat` 作用域；
  4. `input` 作用域（仅 `allowInInput` 的命令）；
  5. `fileTree` 作用域；
  6. `global`。
- 入口先检查 `event.defaultPrevented`：已被组件处理的按键直接返回，不再分发（FR-009）。
- 每条命令执行前检查 `isEnabled()`；不可用则不匹配，继续查找同作用域的下一条。
- 只有真正匹配并执行时才 `preventDefault()`；未匹配不阻止默认行为（NFR-001、FR-009）。
- `Escape` 特殊处理：弹层栈非空时只调用最上层的 `onEscape` 并停止；否则若 `session.stop` 可用、且焦点不在输入框/终端，则停止生成。
- 终端焦点下，`Ctrl+C`、`Ctrl+V`、`Ctrl+D` 等不注册为命令，直接交给 xterm；`Ctrl+Shift+T/W` 注册在 terminal 作用域，只有在终端内才拦截；`Ctrl+K`、`Ctrl+B`、`Escape` 不会被全局命令抢占。

### 3.1 WebView2 浏览器加速键（FR-002）

- 在 `apps/desktop/src-tauri/tauri.conf.json` 的主窗口配置中设置 `"browserAcceleratorKeys": false`（Tauri 2，Windows only）；它映射到 WebView2 的 `ICoreWebView2Settings3::AreBrowserAcceleratorKeysEnabled`，关闭 `Ctrl+F`、`Ctrl+P`、`Ctrl+R`、缩放、DevTools 等浏览器加速键。
- 关闭浏览器加速键后，默认绑定中的 `Ctrl+F` 才能到达 WebView2；`Ctrl+N`、`Ctrl+J`、`Ctrl+Shift+T/W` 仍需逐项在真机确认。
- 如果某个组合仍被 WebView2/系统拦截，必须在本期更换默认绑定或使用 WebView2 的逐键覆盖；不能以“后续再验证”结束。测试要断言每个默认组合确实进入分发器（AC-002）。
- 该配置只影响 Tauri 桌面端；浏览器配对模式仍受浏览器自身快捷键限制，只保证核心子集。

### 4. 冲突与覆盖（FR-004、FR-005、NFR-004）

- `ui/src/shortcuts/conflicts.ts`：
  - `findConflicts(commands, overrides, scope)` 按 `scope + bindingKey` 分组；同组大于 1 即冲突。
  - 用户录制新绑定时，若与同作用域命令冲突，显示冲突命令名并要求“替换/取消”；跨作用域冲突只提示优先级。
- `ui/src/shortcuts/store.ts`：
  - 存储 key `siduo.keybindings`，版本 1，形状 `{ overrides: Record<string, ShortcutBinding[] | null> }`；`null` 表示解绑。
  - 读取时过滤未知 id、非法 key、非数组值；保留其余覆盖；损坏时回到空覆盖（NFR-004）。
  - 提供 `useShortcutBindings`、`setBinding`、`resetBinding`、`resetAll`；通过 `useSyncExternalStore` 订阅。
- 有效绑定 = 默认绑定 + 覆盖（覆盖为空数组或 null 时视为未绑定）；设置页显示“默认/已修改/未绑定”。

### 5. 命令面板与可发现性（FR-007、FR-008）

- `ui/src/components/CommandPalette.tsx` 的 `Command` 增加可选 `shortcut?: string` 与 `shortcutSearch?: string`；渲染 `<kbd>` 提示。
- `App.tsx:2071` 的 `paletteCommands` 改为从 `useAppCommands` 派生，自动带出快捷键；搜索 haystack 追加格式化后的快捷键文本。
- 按钮与菜单项在可行处加 `aria-keyshortcuts={ariaBinding(binding)}` 与 `title` 提示；未绑定命令不显示 `<kbd>`，设置页显示“未绑定”。
- 新增 `ui/src/components/settings/KeyboardSettings.tsx`：
  - 搜索框按命令名/分类过滤；
  - 每行显示命令、当前绑定、来源（默认/自定义/未绑定）、录制与恢复按钮；
  - 录制经 `useShortcutRecorder` 走统一分发器（不新增窗口级 `keydown` 监听），按 `Escape` 取消，按合法组合保存；冲突即时提示；
  - “恢复全部默认”需要二次确认；
  - 在 `SettingsDialog.tsx` 的 `SECTIONS` 增加 `keyboard`，图标可用 `Keyboard`，keywords 包含“快捷键/shortcut/keybinding”。

### 6. 迁移现有监听（FR-013）

- `App.tsx:1246` 的窗口监听删除，改为注册以下命令：设置、新建会话、命令面板、终端 Dock、文件 Dock、左侧栏、上下会话、停止生成。
- `ChatPane.tsx:186` 的 `Ctrl+F` 改为注册 `chat.find`（`scope: "chat"`），由 `ChatPane` 用 `useShortcutScope("chat")` 声明；查找框打开后焦点仍进入输入框。
- `TerminalPanel.tsx:311` 的 `Ctrl+Shift+T` 改为 `terminal.new-tab`；新增 `terminal.close-tab`；终端容器加 `data-shortcut-scope="terminal"`，并保证终端焦点下不再进入 chat/input/global 作用域。
- `AttentionCenter.tsx`、`ContextInspector.tsx`、`FilePreview.tsx`、`WorkspaceChip.tsx`、`WorkspaceTree.tsx`、`SessionBranchChip.tsx` 的 `Escape` 处理改为 `useShortcutScope("dialog", { onEscape })`：由组件提供关闭与焦点恢复，不注册新的全局监听；组件内部 `Enter` 等输入行为可保留。
- 迁移按命令逐步进行：每迁移一条，删除旧监听并补一条“只触发一次”的测试，避免中途双触发；迁移后全局分发器必须跳过 `event.defaultPrevented`。

### 7. 未选方案

- **继续在每个组件内监听**：无法统一冲突检测、提示和自定义，且已出现多个监听。
- **使用第三方快捷键库**：增加依赖，且作用域/输入法/终端行为仍需自己处理；项目约定优先复用现有能力（NFR-002）。
- **Tauri 原生菜单 accelerator**：只能覆盖菜单项，无法表达对话框、终端、输入框作用域，也无法与命令面板共享元数据。
- **系统级全局热键**：用户明确非目标，且会打扰其他应用。

## 宪法检查

- [x] I. 规格先行：默认绑定、作用域、冲突、自定义与降级均已写入 `PRODUCT.md`。
- [x] II. 验证门禁：纯函数单测、交互测试、终端测试与 e2e 按键序列均已列出。
- [x] III. 安全边界：配置只能引用注册命令；禁用命令不可绕过；不新增系统级监听。
- [x] IV. 补丁与依赖：不修改 goose 补丁；不新增运行时依赖。
- [x] V. 许可证与来源：未复制外部源码。
- [x] VI. 界面与文案：命令标签、分类、冲突错误走 `t()`；设置页键盘可达。
- [x] VII. 简单优先与可回滚：先注册表后迁移，逐条替换旧监听；无新后台服务；覆盖配置可清空恢复默认。

**结论**：无违反。

## 风险

- WebView2/Tauri 会拦截 `Ctrl+F`、`Ctrl+P`、`Ctrl+R`、缩放与 DevTools；必须设置 `browserAcceleratorKeys: false`。`Ctrl+N`、`Ctrl+J`、`Ctrl+Shift+T/W` 是否仍被拦截必须在本期逐项实测，若仍拦截则更换默认绑定或添加逐键覆盖，不能留待以后。
- 键盘布局与输入法差异：`event.key` 在非拉丁布局下可能不是字母；字母命令统一小写，必要时用 `event.code` 回退，但需避免与字符输入冲突。
- xterm 的焦点在内部 textarea，`isEditableTarget` 会把它当输入框；必须先检测 terminal 作用域，再判断输入框，否则终端快捷键失效。
- 多个弹层/Portal 的作用域栈顺序可能与视觉层级不一致；需要以挂载顺序为准并补测试。
- 现有测试使用 `metaKey` 模拟 `Ctrl`；迁移时要同步更新，否则会出现测试通过但 Windows 实际不触发。
- 命令处理器闭包可能捕获过期状态；统一从 store 读取或使用稳定 ref，避免 `isEnabled` 与 `run` 使用旧会话。
- 浏览器配对模式没有 Tauri 特性；部分命令需要按 `isTauri()`/特性开关禁用。

## 测试

- 纯函数测试：
  - `ui/src/shortcuts/normalize.test.ts`：字母大小写、逗号、方向键、`F2`、`isComposing`、`altGraph`、`repeat`、`metaKey`（FR-006、FR-009、NFR-005）。
  - `ui/src/shortcuts/conflicts.test.ts`：同作用域冲突、跨作用域允许、替换、解绑（FR-004）。
  - `ui/src/shortcuts/format.test.ts`：显示与 `aria-keyshortcuts` 格式（FR-006）。
  - `ui/src/shortcuts/store.test.ts`：版本化、未知 id、非法值、恢复默认（FR-005、NFR-004）。
- 分发器测试：
  - `ShortcutProvider.test.tsx`：作用域优先级（dialog > terminal > chat > input > fileTree > global）、`Escape` 只关最上层、`defaultPrevented` 不再分发、输入框/终端/文件树目标、未匹配不 `preventDefault`（FR-003、FR-009、FR-010、FR-011）。
  - 终端焦点下 `Ctrl+K`/`Ctrl+B`/`Escape` 不触发全局命令，`Ctrl+Shift+T/W` 只触发 terminal 命令。
  - 1000 次分发基准或计时断言（NFR-001）。
- 组件/交互测试：
  - `App.test.tsx`/`ChatPane.test.tsx`/`TerminalPanel.test.tsx`：默认绑定只触发一次；终端 `Ctrl+C` 不被拦截；`Ctrl+F` 打开查找；`chat` scope 在 `ChatPane` 挂载时生效（FR-002、FR-011、FR-013）。
  - 参数化默认绑定表：每一条默认组合在模拟 WebView2 环境中进入分发器并只执行一次（AC-002）。
  - `CommandPalette.test.tsx`：快捷键提示与搜索（FR-007、FR-008）。
  - `KeyboardSettings.test.tsx`：搜索、录制、冲突、恢复、中英文（FR-005、FR-008、NFR-003）。
- e2e/真机：在 `ui/e2e/` 增加键盘序列用例，覆盖设置/面板/新会话/终端标签；确认 `tauri.conf.json` 的 `browserAcceleratorKeys: false` 生效，并逐项验证默认组合（SC-001 至 SC-003）。

## 回滚

- 删除 `ShortcutProvider` 并恢复各组件原有监听即可回到旧行为；注册表与设置页可保留但不挂载。
- 清空 `siduo.keybindings` 或调用“恢复全部默认”回到默认绑定；默认表始终可用。
- 迁移按命令分批提交，任何一批出问题可单独回退该命令，不影响其他快捷键。
- 不涉及后端、数据或补丁；无迁移脚本，无持久化破坏性变更。

## 复杂度跟踪

| 违反项 | 为什么需要 | 更简单方案为何不够 |
| --- | --- | --- |
| 新增注册表、作用域栈与覆盖存储 | 需要统一默认值、冲突检测、命令面板提示和用户自定义 | 继续在各组件写 `keydown` 无法避免重复触发，也无法给出可发现性和可配置性 |
| 在设置页增加录制交互 | 用户要求可自定义；录制需要即时冲突反馈 | 只提供 JSON/文本配置会让普通用户无法使用，且容易写入非法组合 |
