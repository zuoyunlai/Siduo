# 技能显式结果反馈 — Tech

- 关联 `PRODUCT.md`：`docs/specs/skill-feedback/PRODUCT.md`

## 现状代码

- `ui/src/skillUsage.ts`：从 transcript 中识别 `load_skill`/`skill` 工具命中（`skillUsage`）。
- `ui/src/skillUsageStore.ts`：`siduo.skillUsage.v1`（localStorage）保存 `{ counts, seen }`，只表示司舵本地会话中显式技能工具调用的加载次数；`SkillSettings.tsx` 在列表行显示「本会话调用」与「本地累计」。
- `ui/src/settings/schema.ts`：`createVersionedStorage` 提供带版本号的本地存储信封与解析回退。
- `ui/src/components/settings/SkillSettings.tsx`：技能列表渲染与交互入口。

## 方案要点

- 新增 `ui/src/skillFeedback.ts`：
  - 使用 `createVersionedStorage`，键 `siduo.skillFeedback.v1`，版本 1；值类型 `Record<string, { useful; partial; failed; lastAt }>`。
  - `parse` 严格清洗：只接受普通对象；技能名去空白、长度上限 200；计数只接受有限非负数并向下取整、设上限；`lastAt` 只接受非空字符串；无任何有效计数的条目丢弃。
  - `recordSkillOutcome(name, outcome, now?)` 读-改-写，三类结果之一计数 +1 并写入 ISO 时间；空名称忽略，不抛错。
  - `skillOutcomeStats(map, name)`：返回 `{ total, useful, partial, failed, successRate, lastAt }`；`total === 0` 时 `successRate` 为 `null`。
- `SkillSettings.tsx`：挂载时加载反馈；每个技能行显示统计与三个反馈按钮（`type="button"`，可键盘访问，`aria-label` 带技能名）；点击调用 `recordSkillOutcome` 并 `setFeedback` 刷新。
- 与加载次数完全分离：不读取也不改写 `siduo.skillUsage.v1`（FR-002）。
- 调用计数文案按 FR-006 如实表述：摘要改为「共 {total} 个技能，{unused} 个未记录调用」，筛选按钮为「只看未记录」，空态为「所有技能都有调用记录」，列表行徽标为「本会话调用 {count} 次」与「本地累计 {count} 次」，并显示口径说明；不改动 `skillUsageStore` 的计数与存储逻辑。
- 不新增 Tauri 命令、Rust 代码、依赖或后台服务（NFR-001）。
- 未选方案：把反馈写进 `SKILL.md` frontmatter——会改动用户技能正文并触碰技能锁，且不适合跨设备/只读技能，本轮拒绝。

## 宪法检查

- [x] I. 规格先行：用户可见反馈入口与统计口径已写入 PRODUCT。
- [x] II. 验证门禁：新模块单测、设置页交互测试、i18n 测试与 spec 检查覆盖。
- [x] III. 安全边界：只存技能名与计数/时间，不存正文、提示词或密钥；无网络与路径访问。
- [x] IV. 补丁与依赖：无 goose 补丁，无新依赖、无新命令。
- [x] V. 许可证与来源：借鉴 skillhub「读取与结果分表、不推定结果」的设计（MIT），代码为本仓原创。
- [x] VI. 界面与文案：文案走 `t()` 中英文成对；无结果与有结果状态明确。
- [x] VII. 简单优先与可回滚：复用现有版本化存储；回滚移除反馈模块与界面块即可，无迁移。

## 风险

- 同名不同来源层的技能共享计数；本轮按名称聚合，不引入路径键。
- 反馈是用户主观判断，可能被重复点击；按「每次显式记录一次」计数，不采样、不推断。

## 测试

- `ui/src/skillFeedback.test.ts`：三结果计数与有效率、持久化重载、损坏/非法字段清洗、空名忽略、与旧 `siduo.skillUsage.v1` 并存不覆盖、存储只含预期字段（AC-001、AC-002、AC-004、AC-005）。
- `ui/src/components/settings/SkillSettings.test.tsx`：无结果文案、点击有用/没帮上后的统计与百分比、刷新后仍显示；调用计数摘要/筛选/空态/口径说明文案（AC-001、AC-003、AC-007）。
- 门禁：`npm --prefix ui test -- --run`、`npm --prefix ui run build`、`npm run check:specs`。

## 回滚

- 移除 `ui/src/skillFeedback.ts`、测试与 `SkillSettings.tsx` 的反馈块及文案；残留的 `siduo.skillFeedback.v1` 键不影响任何既有功能，可忽略或由用户清除 localStorage。

## 复杂度跟踪

无。
