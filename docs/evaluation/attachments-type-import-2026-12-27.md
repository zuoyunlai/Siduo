# attachments.ts 类型导入路径机械改动（2026-12-27）

- 涉及提交：`57f5d32 fix(ui): 迁移到 @agentclientprotocol/sdk 2.16.1 的 app API`
- 文件：`ui/src/attachments.ts`
- diff 全文（`git show 57f5d32 -- ui/src/attachments.ts`）：仅第 1 行由 `import type { ContentBlock } from "@agentclientprotocol/sdk";` 改为 `import type { ContentBlock } from "@agentclientprotocol/sdk/unstable";`
- 变更统计：1 insertion / 1 deletion

## 判定：纯机械改动，无需模型评测

- `import type` 在 TypeScript 编译时完全擦除，不产生任何 JavaScript 输出或运行时依赖变化；
- 没有改动附件的类型定义、序列化字段、提示拼装或模型上下文注入格式；
- 该提交改动的目的仅是完成 `@agentclientprotocol/sdk` 2.16.1 的导入路径迁移（类型从 `/unstable` 入口导出），wire 格式与提示文本均未改变；
- 该提交验收记录：`npm --prefix ui run build`、`npm --prefix ui run test -- --run`（258 文件 / 2185 例）、`npm --prefix ui run test:e2e`（54 passed）通过；
- 依据 `docs/model-visible-surface.md`「如果评测不可行（缺 provider、纯机械改动），在 PR / 提交说明里写清原因」：此处属于纯机械改动，不运行真实模型评测，也不会改变模型可见行为。

## 结论

保留该改动；无需新增模型评测数据。
