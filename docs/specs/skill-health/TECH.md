# 技能体检与上下文预算 — Tech

- 关联 `PRODUCT.md`：`docs/specs/skill-health/PRODUCT.md`

## 现状代码

- `ui/src/skills.ts`：`lintSkill` 检查名称、描述、触发词、长度（>1024 字符、>300 行）与工具名；`skillMeta` 解析 `allowed-tools`。
- `ui/src/toolCoverage.ts`：`missingToolNames` 按当前可用工具集合找出不可用工具。
- `ui/src/components/settings/SkillSettings.tsx`：草稿分支调用 `lintSkill`；列表行逐条显示工具缺失；分层查询中被覆盖的条目单独展示。
- `ui/src/i18n.ts`：全部用户可见文案的 `t()` 字典。

## 方案要点

- 在 `ui/src/skills.ts` 增加纯函数 `estimateSkillTokens(text)`、`skillHealth(entries, toolNames)`、`groupSkillHealth(issues)`，并把更新日志检测并入 `lintSkill`（FR-001、FR-004、FR-005、FR-006、FR-007、NFR-001）。
  - Token 估算口径：汉字与全角标点按 1.5 Token 估，ASCII 非空白字符按 4 字符 1 Token 估，其余字符各按 1 Token 估，向上取整；空文本为 0。
  - 更新日志检测只看 frontmatter 之外的 Markdown 标题行，命中「更新日志 / 版本历史 / 变更记录 / changelog / release notes」任一即提醒。
  - `skillHealth` 复用 `lintSkill` 与 `missingToolNames`，只接收生效条目；工具集合为 `null`（未知）时不产生工具缺失提醒。
  - `groupSkillHealth` 按 `level + message + params` 聚合，技能名去重；错误在前，同级别按技能数降序（FR-006）。
- 在 `SkillSettings.tsx` 列表区渲染只读体检摘要：表头显示问题数、涉及技能数与只读说明；问题按规则分组为可展开行（默认折叠，仅用组件内 state，不新增存储键），展开后列出技能名；错误用破坏色（FR-006、FR-007）；草稿编辑器显示预计 Token 与相对原文差值（新增 `skill-feedback` 之前的无存储改动）。
- 新增文案走 `t()`，中英文成对。
- 未选方案：在 Rust 侧重新扫描技能目录找坏文件——需要新命令、新扫描根与安全边界，本轮不做，写进非目标。

## 宪法检查

- [x] I. 规格先行：用户可见的体检与 Token 提示已写入 PRODUCT。
- [x] II. 验证门禁：纯函数单测、组件测试与 `check:specs` 覆盖本次变更。
- [x] III. 安全边界：只读提示，不新增文件、路径或网络访问；不读取正文之外的数据。
- [x] IV. 补丁与依赖：无 goose 补丁，无新依赖、无新命令。
- [x] V. 许可证与来源：只借鉴 skillhub 的体检/估算思路（MIT），实现为本仓原创代码，不复制源码。
- [x] VI. 界面与文案：文案走 `t()` 中英文成对；问题项即时渲染。
- [x] VII. 简单优先与可回滚：复用既有 `lintSkill` 与 `missingToolNames`；回滚只需撤掉界面块与纯函数。

## 风险

- Token 估算不是真实分词器结果，不同模型会有偏差；界面文案标明「预计」。
- 体检可能对只读/内置/全局技能也给出描述类提醒（噪音）；本轮不静默豁免，改为按规则聚合、默认折叠并注明第三方技能可忽略无关提示。

## 测试

- `ui/src/skills.test.ts`：Token 估算确定性/空文本/中英文差异；更新日志提醒；`skillHealth` 聚合 lint 与工具缺失、工具集合未知时不提示；`groupSkillHealth` 聚合、技能名去重、排序（AC-001 至 AC-003、AC-006、AC-007、AC-009）。
- `ui/src/components/settings/SkillSettings.test.tsx`：体检区在有问题/无问题时文案、按规则合并与展开技能名、涉及技能数、只读说明、被覆盖项不进入体检、编辑器 Token 估算与差值（AC-001、AC-002、AC-004、AC-005、AC-009、AC-010）。
- 门禁：`npm run check:specs`、`npm --prefix ui test -- --run`、`npm --prefix ui run build`（AC-008 以代码审查与 grep 确认）。

## 回滚

- 移除 `SkillSettings.tsx` 的体检摘要块与 Token 估算展示，以及 `skills.ts` 的新增纯函数与对应测试即可；无数据迁移、无开关、无持久化。

## 复杂度跟踪

无。
