# 日志控制台输出失败不得阻断连接

- ID：`logging-resilience`
- 状态：已实现
- 关联计划：无

## 意图

司舵的 Rust 日志在写入文件前先把同一行镜像到继承的 stderr。若进程从一个很快退出的父进程启动，继承的 stderr 管道可能已关闭，`eprintln!` 会在第一条日志时 panic——而第一条日志往往发生在 ACP `initialize` 转发时，结果前端一直停在「正在连接…」，文件日志也没有任何新行。

## 目标

- 控制台（stderr）不可写时，记录日志必须静默降级，不得 panic，也不得阻止 ACP 协议处理与文件日志。
- 正常 stderr 可用时仍输出一行日志，行为不变。

## 非目标

- 不改变日志级别、脱敏规则、文件轮转与保留天数。
- 不新增日志框架、依赖或上报服务。

## 功能需求

- **FR-001**：`log()` 通过受控的 `write_console` 写 stderr，忽略写入错误；不得使用会在写入失败时 panic 的 `eprintln!`。
- **FR-002**：stderr 写入失败后仍继续写文件日志。

## 验收标准

- **AC-001**（FR-001）：`write_console` 对返回 `BrokenPipe` 的 Writer 不 panic；对正常 Writer 输出 `entry\n`。
- **AC-002**（FR-002）：`log()` 先调用 `write_console(stderr)`，再执行文件写入，文件写入不依赖控制台写入结果。

## 成功标准

- **SC-001**：`cargo test logging` 通过，含 1 个闭合管道回归用例。
- **SC-002**：[非构建型] 构建后从短命父进程启动司舵，ACP `initialize` 仍在日志中出现，界面不停留在「正在连接…」。

## 不变量

- 日志行格式、脱敏与文件位置不变；stderr 只是尽力镜像。
