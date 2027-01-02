# 0052 判定来源去重（2027-01-01）：模型可见面判定

## 结论

**不需要新的模型评测。** 本轮对模型可见面的两个补丁（`0057-skill-agent-semantics-bundle.patch`、`0071-source-layers.patch`）只改了**上下文行**，没有改任何新增内容。

## 改了什么

- `0057`：1 行上下文。`all_skill_dirs_with_config` 的包装体内，上下文从 `&unrestricted_snapshot()` 改为 `&TrustSnapshot::unrestricted()`——因为 `0052` 把模块内的 `unrestricted_snapshot()` 删掉，统一到 `TrustSnapshot::unrestricted()`（同一语义：`trusted: true, root: None`）。
- `0071`：1 行上下文 + 1 行它自己新增的测试调用，同样是 `unrestricted_snapshot()` → `TrustSnapshot::unrestricted()`。
- 两个补丁的 `+/−` 行数不变（上下文行不计入新增/删除），技能发现顺序、技能注入文本、工具描述、系统提示均未改动。

## 为什么不评测

改的是「无条件信任快照」的构造方式（同一语义、同一值的另一种写法），模型可见的任何字节都没有变化：

- 没有改 prompt、hint 文件、工具 schema、技能 frontmatter 解析或上下文装配顺；
- `0052` 侧删除的 `is_trusted` / `matching_root` / 注册表缓存都是**无人调用**的死代码，不参与任何模型输入；
- 过滤点（`*_with_snapshot`）一行未动，`0057` 的技能分层与 `0071` 的技能来源分层行为不变。

## 替代验证（已执行）

| 门禁 | 结果 |
| --- | --- |
| `scripts/check-patch-compat.ps1 -Pinned`（tag v1.64.0） | 40/40 应用通过 |
| `scripts/test-goose-patches.ps1 -Full` | 目标套件全绿；新增 `workspace trust decision tests` 9 条、`untrusted workspace filtering tests` 30 条全通过；全量 `goose --lib` 2283 passed / 2 failed，2 条为既有 `compaction_lifecycle` 网络用例（已在干净 v1.64.0 复现） |
| `scripts/check-patch-weight.ps1 -FailOnRegression -EnforceBudget -EnforcePolicy` | PASS（`0052` +2,460/−271 → +2,393/−272） |
| `scripts/presubmit.ps1 -SkipE2e -SkipPatchCompat` | 全绿（需先关闭司舵） |

技能触发的行为评测（`scripts/skill-trigger-eval.mjs`）本轮**没有重跑**：它需要真实 provider 与模型，且本轮的技能发现集合、发现顺序与注入文本都未改变（差异只有「无条件信任快照」的构造写法）。若后续要补正式评测证据，可在下一次技能相关功能改动时合并进 `docs/evaluation/goose-evaluation-results.md`。
