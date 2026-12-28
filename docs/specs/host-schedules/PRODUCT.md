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

- **FR-006**（2026-12-28 修订，取代 FR-003/FR-004/FR-005 的 claim 语义）：到期判定与认领必须在同一持久化锁事务内完成：`host_schedule_collect_due` 在一次读取中筛出到期且未被认领（或认领租约 `CLAIM_LEASE_SECS = 120` 秒已过期）的计划，写入 `claimId`/`claimedAt` 并返回；同一到期周期内并发调用的 `collect_due`/`run_now` 不得重复认领；认领只占位、不推进 `lastRunAt`/`lastRunDay`。执行成功后 UI 调 `host_schedule_confirm_run(id, claimId)` 在同一事务中提交 `lastRunAt`（及 daily 的 `lastRunDay`）并清除认领；执行失败调 `host_schedule_release_run(id, claimId)` 清除认领且不推进标记，使下一个 tick 可重试；claimId 不匹配/已被取代的确认或释放返回 `false` 且不改状态。`host_schedule_run_now` 同样以 claim 占位并立即经 `host-schedule-due` 事件派发（claim 不匹配/不存在报错）；暂停计划不改已有认领的结算。

- **FR-007**（2026-12-28 修订）：`HostScheduleFile` 版本必须显式校验：缺少版本或 0 视为旧格式并按当前版本迁移写回；等于当前版本正常读写；未知或更高（未来）版本必须拒绝加载与写回并返回可读错误，文件内容保持原样（不得按默认结构写回丢弃未知字段）；所有读写继续经 `persist` 文件锁 + 大小上限 + 原子写。

## 验收标准

- **AC-001**（FR-001）：Rust 测试保存/读取往返字段一致；名称/提示词为空、含控制字符、interval 越界（4 或 10081）、daily 时间非法（24:00）被拒绝；损坏 JSON 走 persist 备份路径。
- **AC-002**（FR-002）：Rust 测试重名 slug 追加 `-2`；更新不存在的 id 报错；delete 存在返回 `true`、不存在返回 `false`；set_paused 幂等。
- **AC-003**（FR-003）：Rust 测试——interval 计划在 `now ≥ createdAt + minutes` 到期、claim 后不再到期；daily 计划跨天到期、同天二次收集不到；paused 不到期；run_now 立即 claim。
- **AC-004**（FR-004）：代码审查确认 setup 拉起线程且循环内错误被日志吞掉；命令已注册（capabilities 同步检查作为门禁）。
- **AC-005**（FR-005）：UI 单测——监听到事件后按 backendId 调 newSession 并发送 prompt；执行失败在页面显示错误；能力 `off` 时 Host 计划管理可用、goose 条目隐藏专属操作；合并列表 Host 条目带标记。

- **AC-006**（FR-006）：并发两次 `collect_due` 只有一次拿到同一计划；`run_now` 与 `collect_due` 并发不重复认领；claim 后未确认前 `lastRunAt`/`lastRunDay` 不变，确认后推进且同周期不再 due；`release_run` 后不推进标记且下一 tick 可重认领；claim 租约过期后可重领且旧 claimId 的 confirm/release 返回 `false`；UI 单测：监听器执行成功后调用 `confirm_run`，失败（含跨工作区错误）调用 `release_run` 并把错误写入可见状态；`run_now` 返回的计划经事件由同一监听器执行。

- **AC-007**（FR-007）：写入未来版本号的 `host-schedules.json` 后调用任意命令（list/save/collect_due/confirm/release）返回可读版本错误且文件字节不变；版本 0 的旧文件被接受并按当前版本写回；当前版本正常读写；超限文件被拒。

## 成功标准

- **SC-001**：Rust 与 UI 单测覆盖 AC-001 至 AC-005；全量 UI 测试、UI 构建、Rust 测试、clippy、fmt、`check:specs`、capabilities/cross-layer/workspace-guards/backend-contract 通过；司舵关闭时完整 presubmit 通过。
- **SC-002**：[非构建型] 桌面版切换到非 goose 后端后，设置 → 定时计划可新建 Host 计划，到期后应用内自动新建会话并发出提示词；goose 后端既有计划行为不变。

## 不变量

- 不降低安全边界：计划存储经共享持久化层；提示词是用户自己的内容，不注入系统提示；执行走既有会话与信任门禁。
- goose 计划的存储、调度、会话历史不回归；Host 不写 goose 计划存储。
- 应用未运行时不补跑；错过即跳过并如实显示，不伪造「已执行」。
