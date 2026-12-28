# 日志控制台输出失败不得阻断连接 — Tech

- 关联 `PRODUCT.md`：`docs/specs/logging-resilience/PRODUCT.md`

## 现状代码

- `apps/desktop/src-tauri/src/logging.rs` 的 `log()` 原先在写文件前执行 `eprintln!("{entry}")`。`eprintln!` 在 stderr 写入失败时 panic；如果此时正在处理 ACP 握手帧，该线程中止，协议响应不再返回。
- 2026-12-28 实测：从短命父进程无重定向启动时，日志停在上一轮，新 ACP 子进程已拉起但无 `initialize` 审计；同一二进制改为重定向 stdout/stderr 启动后 `initialize`/`session/load` 立即成功。

## 方案要点

- 新增泛型私有函数 `write_console<W: Write>(mut out: W, entry: &str)`：`let _ = writeln!(out, "{entry}");`；`log()` 调用 `write_console(std::io::stderr().lock(), &entry)`，随后照常写文件。
- 单测 `console_mirror_writes_a_line_and_ignores_a_closed_pipe`：正常 `Vec<u8>` 输出 `entry\n`；自定义 `ClosedPipe` Writer 返回 `BrokenPipe` 时不 panic。
- 未选方案：删掉控制台输出（会丢失开发/终端诊断信息，且不能证明文件日志在 stderr 异常后仍执行）；panic hook 拦截（过重）。

## 宪法检查

- [x] I. 规格先行：本规格描述日志降级行为。
- [x] II. 验证门禁：Rust 单测、clippy、fmt 与完整 presubmit。
- [x] III. 安全边界：不改变脱敏与日志内容；仅忽略 stderr 写入错误。
- [x] IV. 补丁与依赖：无新增。
- [x] V. 许可证与来源：无外部代码。
- [x] VI. 界面与文案：无界面文案变化。
- [x] VII. 简单优先与可回滚：单函数替换，可回滚到 `eprintln!`（但不建议）。

## 风险

- stderr 不可用时终端不再看到日志，但文件日志仍写入。
- 本次修复只解决日志 panic 导致的连接卡死；其他启动异常仍走既有错误展示。

## 测试

- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml logging`
- 完整 `scripts/presubmit.ps1`；构建后用新 `Siduo.exe` 验证连接就绪。

## 回滚

- 将 `write_console(std::io::stderr().lock(), &entry)` 换回 `eprintln!("{entry}")` 并删除辅助函数与单测。

## 复杂度跟踪

无。
