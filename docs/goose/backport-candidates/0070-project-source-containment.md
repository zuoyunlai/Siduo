# 0070 项目技能源路径逃逸校验（project-source-containment）上游对接

- 补丁：`patches/goose/0070-project-source-containment.patch`（+80 / −0，1 个文件 `crates/goose/src/sources.rs`）
- 上游 issue：[aaif-goose/goose#14557](https://github.com/aaif-goose/goose/issues/14557)（2026-12-26 提交，bug report，OPEN）
- 结论：**可上游化**（安全加固）。ACP `sources/create` 对 `global: false` 的技能用 `<projectDir>/.agents/skills/<name>` 落盘；当 `.agents/skills` 是 symlink / junction 指向项目外时，写入会跟随到项目根之外。补丁增加 `ensure_project_skill_path`：先规范化最近存在的祖先再要求落在规范化的 project root 之内，并在 `create_dir_all` 前后各校验一次，附 symlink/junction 回归测试。
- 与既有 project agent source 的 containment 检查同型；技能 CRUD 路径此前缺失该检查。
- 备注：等上游 issue 到 Ready 后再提 PR。