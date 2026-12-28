# Host 定时计划（host-schedules）

- ID：`host-schedules`
- 状态：已实现
- 关联计划：无
- 关联任务：无

## 意图

goose 定时计划绑定 goose 私有 RPC 且只能由内置 goose 调度执行，外部后端没有等价物。让司舵 Host 拥有一份跨后端定时计划：由 Host 做存储与到期检测，在应用运行期间由前端代表当前后端执行（新建会话并发送提示词）；goose 计划继续由 goose 调度，两份计划在设置页合并展示。

## 目标

- Host 在应用数据目录以 `host-schedules.json`（经共享持久化层：进程内锁 + 原子写 + 损坏备份 + 1 MiB 上限）保存计划，提供 `host_schedule_list` / `host_schedule_save` / `host_schedule_delete` / `host_schedule_set_paused` / `host_schedule_run_now` / `host_schedule_collect_due` 六个命令。
- 调度语义取 CRON 的两个常用子集，避免引入 cron 依赖：`interval`（每 N 分钟，5–10080）与 `daily`（每天 HH:MM 本地时间）。
- Rust 后台线程每 30 秒收集到期计划并向前端发出 `host-schedule-due` 事件；前端收到后为目标后端新建会话并发送计划提示词，完成一次「到期即执行」；收集即记账（claim），同一到期只触发一次。
- 设置页在桌面版所有后端可用：goose 计划与 Host 计划合并展示（goose 走原 RPC 管理），Host 计划新建/编辑/暂停/删除/立即执行走 Host 命令；`schedules` 能力为 `off` 时仍可管理 Host 计划。

## 非目标

- 不实现完整 CRON 表达式；不支持工作日/月度等组合（后续按需扩展）。
- 不在 Rust 侧直接驱动 ACP 会话；执行仍由前端会话机制完成，应用关闭期间不补跑（错过即跳过，界面如实显示上次执行时间）。
- 不迁移、不改写 goose 自己的计划存储；goose 计划的运行、会话历史仍走原 RPC。
- 不新增 cron/调度依赖、不新增 goose 补丁。

## 功能需求

- **FR-001**：计划模型 `{ id, name, prompt, workspace, backendId?, kind, paused, createdAt, lastRunAt?, lastRunDay? }`；`kind` 为 `{ type: "interval", minutes }`（整数 5–10080）或 `{ type: "daily", time: "HH:MM" }`（本地时间，合法 00:00–23:59）；名称与提示词非空、无控制字符；存储经 `persist::with_locked_file`，版本 1，上限 1 MiB。
- **FR-002**：`host_schedule_save` 无 `id` 时按名称 slug 生成唯一 id（重名追加 `-2`），有 `id` 时只更新已存在计划；`host_schedule_delete` 不存在返回 `false`；`host_schedule_set_paused` 只切换 paused；全部先过与 FR-001 相同的校验。
- **FR-003**：到期判定——`interval`：`lastRunAt` 缺失时以 `createdAt` 起算，`now − 基准 ≥ minutes×60` 即到期；`daily`：`lastRunDay` 不是今天且本地时间已过 HH:MM 即到期；paused 计划永不到期。`host_schedule_collect_due` 原子地收集到期计划并写回 `lastRunAt`/`lastRunDay`（claim），`host_schedule_run_now` 等价于对单个计划执行同一 claim。
- **FR-004**：Rust 在应用启动时拉起 30 秒间隔的后台线程，调用 collect-due 并把到期计划经 `host-schedule-due` 事件发给前端；线程错误只记日志不打断循环；命令注册进 `main.rs`/`build.rs`/`capabilities/default.json`。
- **FR-005**：前端监听 `host-schedule-due`，对每条计划按 `backendId`（缺省为当前活动后端）新建会话并把 `prompt` 作为用户消息发送；执行失败记录到页面可见的错误状态，不静默吞掉；ScheduleSettings 在桌面版合并展示 goose 与 Host 计划，Host 条目带「Host」标记，能力 `off` 时「开始执行」等 goose 专属入口隐藏而 Host 管理入口可用。

## 验收标准

- **AC-001**（FR-001）：Rust 测试保存/读取往返字段一致；名称/提示词为空、含控制字符、interval 越界（4 或 10081）、daily 时间非法（24:00）被拒绝；损坏 JSON 走 persist 备份路径。
- **AC-002**（FR-002）：Rust 测试重名 slug 追加 `-2`；更新不存在的 id 报错；delete 存在返回 `true`、不存在返回 `false`；set_paused 幂等。
- **AC-003**（FR-003）：Rust 测试——interval 计划在 `now ≥ createdAt + minutes` 到期、claim 后不再到期；daily 计划跨天到期、同天二次收集不到；paused 不到期；run_now 立即 claim。
- **AC-004**（FR-004）：代码审查确认 setup 拉起线程且循环内错误被日志吞掉；命令已注册（capabilities 同步检查作为门禁）。
- **AC-005**（FR-005）：UI 单测——监听到事件后按 backendId 调 newSession 并发送 prompt；执行失败在页面显示错误；能力 `off` 时 Host 计划管理可用、goose 条目隐藏专属操作；合并列表 Host 条目带标记。

## 成功标准

- **SC-001**：Rust 与 UI 单测覆盖 AC-001 至 AC-005；全量 UI 测试、UI 构建、Rust 测试、clippy、fmt、`check:specs`、capabilities/cross-layer/workspace-guards/backend-contract 通过；司舵关闭时完整 presubmit 通过。
- **SC-002**：[非构建型] 桌面版切换到非 goose 后端后，设置 → 定时计划可新建 Host 计划，到期后应用内自动新建会话并发出提示词；goose 后端既有计划行为不变。

## 不变量

- 不降低安全边界：计划存储经共享持久化层；提示词是用户自己的内容，不注入系统提示；执行走既有会话与信任门禁。
- goose 计划的存储、调度、会话历史不回归；Host 不写 goose 计划存储。
- 应用未运行时不补跑；错过即跳过并如实显示，不伪造「已执行」。
