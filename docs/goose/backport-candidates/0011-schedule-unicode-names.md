# 0011 定时任务名支持非 ASCII 字符（schedule-unicode-names）上游对接

- 补丁：`patches/goose/0011-schedule-unicode-names.patch`（+13 / −2，1 个文件 `crates/goose/src/acp/server/schedule.rs`）
- 上游 issue：[aaif-goose/goose#14556](https://github.com/aaif-goose/goose/issues/14556)（2026-12-26 提交，feature request，OPEN）
- 结论：**可上游化**。`validate_schedule_id` 目前只允许 ASCII 字母数字、`-`、`_` 与空格；定时任务名直接用作 recipe 文件名，中文等文件名安全字符被拒。补丁改为仅拒绝真正不能作为文件名的内容：`< > : " / \ | ? *`、控制字符、空名、结尾点/空格与 Windows 保留设备名（CON、PRN、AUX、NUL、COM1–9、LPT1–9）。
- 测试：见补丁内对名称校验的单测；在 v1.64.0 上随 52 补丁链顺序应用成功。
- 备注：等上游 issue 到 Ready 后再按模板提 PR（问题导向，不带实现细节）。