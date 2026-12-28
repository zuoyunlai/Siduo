# Host 定时计划 — Tech

- 关联 `PRODUCT.md`：`docs/specs/host-schedules/PRODUCT.md`

## 现状代码

- goose 计划走 `_goose/unstable/schedules/*`（`ui/src/state/storeCatalog.ts` 的 schedules 组动作），设置页 `ScheduleSettings.tsx` 的 `disabled = useCapability("schedules") === "off"`。
- `persist.rs` 提供 `with_locked_file`（每文件进程内锁 + 原子写 + 损坏备份 + 大小上限），`threads.json` 等已走此层；`main.rs:87` 的 `data_root()` 返回应用数据目录；`bootstrap.rs` 已有 `app.emit(BACKEND_CHANGED_EVENT, …)` 的事件先例。

## 方案要点

### 2026-12-28 批次 6（FR-007 版本校验）

- `apps/desktop/src-tauri/src/native_schedules.rs::store_file_at`：在读取后显式校验 `HostScheduleFile.version`：0/缺失迁移为当前版本，当前版本正常，未知/更高版本返回可读错误且不写回。

### 2026-12-28 批次 5（FR-006 认领租约与执行确认）

- `apps/desktop/src-tauri/src/native_schedules.rs`：`HostSchedule` 增加 `claimId`/`claimedAt`（serde 缺省、可选序列化）；`collect_due` 与 `run_now` 在同一事务内完成到期判定 + 认领（含 120s 租约过期重领）；新增 `host_schedule_confirm_run`/`host_schedule_release_run` 命令并注册到 `main.rs`/`build.rs`/`capabilities`；`run_now` 以事件派发认领结果。
- `ui/src/app/useHostScheduleListener.ts`/`ui/src/hostSchedules.ts`：执行成功调 `confirm_run`，失败调 `release_run` 并显示错误；`run_now` 返回的计划经 `host-schedule-due` 事件进入同一执行路径。

- 新增 `apps/desktop/src-tauri/src/native_schedules.rs`：
  - 存储 `data_root()/host-schedules.json`，`HostScheduleFile { version: 1, schedules: Vec<HostSchedule> }`，经 `persist::with_locked_file`（上限 1 MiB，损坏前缀 `host-schedules`）。
  - 校验：名称/提示词非空且无控制字符；interval 分钟数 5–10080；daily `HH:MM` 正则与数值双校验。
  - 到期：`interval` 以 `lastRunAt ?? createdAt` 为基准；`daily` 以本地日期字符串 `lastRunDay` 判重；claim 在 `with_locked_file` 内原子完成（collect-due 一次锁内收集+写回，`run_now` 复用同一 claim 函数）。
  - 触发线程：`pub fn spawn_scheduler(app: AppHandle)` 在 `main.rs` setup 调用；30 秒循环，collect-due 后 `app.emit("host-schedule-due", &plans)`，循环内错误 `log_warn!` 后继续。
- 前端：`ui/src/hostSchedules.ts`（命令封装 + `schedulesPageDisabled` + `HostSchedule` 类型）；`storeCatalog.ts` schedules 组动作改为合并/分流（Host 条目走 Host 命令，goose 条目保持 RPC）；`ScheduleSettings.tsx` 门禁改 `schedulesPageDisabled(useCapability("schedules"), hostSchedulesAvailable())`，Host 条目渲染管理操作、能力 `off` 时隐藏 goose 专属入口；`App.tsx` 侧监听 `host-schedule-due` 调 `newSession` + 发送 prompt。
- 未选方案：Rust 侧直接驱动 ACP（复制会话机制、绕过 UI 状态，风险高）；完整 CRON（需新依赖，违反依赖纪律）；仅 goose 语义降级提示（用户明确要求跨后端可用）。
- 复杂度：一个 Rust 模块 + 一个前端工具文件；复用 persist 层与既有事件模式，无新依赖/补丁/独立后台服务（触发线程随应用生命周期）。

## 宪法检查

- [x] I. 规格先行：先写 PRODUCT/TECH 再实现。
- [x] II. 验证门禁：单测覆盖 AC-001..005；全量门禁与 presubmit（司舵已关闭）。
- [x] III. 安全边界：共享持久化层；执行走既有会话机制与信任门禁。
- [x] IV. 补丁与依赖：无新增补丁；interval/daily 子集规避 cron 依赖。
- [x] V. 许可证与来源：本仓原创。
- [x] VI. 界面与文案：新增文案走 `t()` 中英文成对。
- [x] VII. 简单优先与可回滚：独立 JSON 存储；回滚移除模块、命令与前端分支，goose 计划不受影响。

## 风险

- 触发依赖应用运行：关闭期间错过即跳过（与 goose 相同约束），界面显示上次执行时间以防误解。
- 前端执行与用户手动操作并发时可能同时开多个会话；claim 在 Rust 侧保证单次触发，UI 侧不重复消费同一事件负载。
- daily 的「今天」按本机时区判定；跨时区旅行可能重复/跳过一次，属可接受误差。

## 测试

- Rust `native_schedules::tests`：往返与校验（AC-001）、slug/更新/删除/暂停（AC-002）、到期与 claim（AC-003）。
- UI `hostSchedules.test.ts` / `nativeSchedulesStore.test.ts` / `ScheduleSettings.test.tsx`：合并展示、能力 off 时 Host 管理、事件执行与失败显示（AC-005）。

## 回滚

- 移除 `native_schedules` 模块、setup 线程、命令注册与前端分支；`host-schedules.json` 保留不迁移。goose 计划路径从未改动。

## 复杂度跟踪

无。
