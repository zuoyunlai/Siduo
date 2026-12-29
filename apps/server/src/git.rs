use serde_json::{json, Value};
use std::path::{Component, Path};
use std::process::Command;

const MAX_GIT_FILES: usize = 500;
const MAX_GIT_STATUS_BYTES: usize = 8 * 1024 * 1024;
const MAX_GIT_DIFF_BYTES: usize = 1024 * 1024;

fn git(workspace: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("git")
        .arg("-C")
        .arg(workspace)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|error| format!("无法执行 git：{error}"))
}

fn git_text(workspace: &Path, args: &[&str]) -> Result<String, String> {
    let output = git(workspace, args)?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            "git 命令失败".to_string()
        } else {
            message
        });
    }
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    if text.len() > MAX_GIT_STATUS_BYTES {
        let mut end = MAX_GIT_STATUS_BYTES;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    Ok(text)
}

pub fn status(workspace: &Path) -> Result<Value, String> {
    let branch = git(workspace, &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default();
    let output = git_text(workspace, &["status", "--porcelain=v1", "-z"])?;
    let records: Vec<&str> = output.split('\0').filter(|item| !item.is_empty()).collect();
    let mut files = Vec::new();
    let mut index = 0;
    let mut truncated = false;
    while index < records.len() {
        let record = records[index];
        if record.len() < 3 {
            index += 1;
            continue;
        }
        let status = &record[..2];
        let path = record[3..].to_string();
        if (status.starts_with('R') || status.starts_with('C')) && index + 1 < records.len() {
            // -z rename/copy format is "R  new-path\0old-path\0".
            index += 1;
        }
        if files.len() >= MAX_GIT_FILES {
            truncated = true;
            break;
        }
        let index_status = status.chars().next().unwrap_or(' ').to_string();
        let worktree_status = status.chars().nth(1).unwrap_or(' ').to_string();
        files.push(json!({
            "path": path,
            "indexStatus": index_status,
            "worktreeStatus": worktree_status,
            "untracked": status == "??",
            "conflicted": matches!(status, "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU"),
        }));
        index += 1;
    }
    Ok(json!({"branch": branch, "files": files, "truncated": truncated}))
}

pub fn branch(workspace: &Path) -> Result<Value, String> {
    workspace_root_check(workspace)?;
    match git(workspace, &["rev-parse", "--abbrev-ref", "HEAD"]) {
        Ok(output) if output.status.success() => Ok(Value::String(
            String::from_utf8_lossy(&output.stdout).trim().to_string(),
        )),
        _ => Ok(Value::Null),
    }
}

fn workspace_root_check(workspace: &Path) -> Result<(), String> {
    if workspace.is_dir() {
        Ok(())
    } else {
        Err("工作区不是目录".to_string())
    }
}

pub fn branches(workspace: &Path) -> Result<Value, String> {
    workspace_root_check(workspace)?;
    let current = match git(workspace, &["rev-parse", "--abbrev-ref", "HEAD"]) {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        }
        _ => return Err("当前工作区不是 git 仓库".to_string()),
    };
    let list = git_text(
        workspace,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )?;
    let branches: Vec<String> = list
        .lines()
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect();
    Ok(json!({"current": current, "branches": branches}))
}

fn valid_branch_name(branch: &str) -> bool {
    let trimmed = branch.trim();
    if trimmed.is_empty() || trimmed.len() > 255 || trimmed != branch {
        return false;
    }
    if trimmed.starts_with('-')
        || trimmed.starts_with('/')
        || trimmed.ends_with('/')
        || trimmed.ends_with(".lock")
        || trimmed.contains("..")
        || trimmed.contains("@{")
    {
        return false;
    }
    trimmed
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '/'))
}

pub fn checkout(workspace: &Path, branch_name: &str) -> Result<Value, String> {
    workspace_root_check(workspace)?;
    if !valid_branch_name(branch_name) {
        return Err("分支名不合法".to_string());
    }
    let output = git(workspace, &["checkout", branch_name])?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            "切换分支失败".to_string()
        } else {
            message
        });
    }
    Ok(json!({"branch": branch_name}))
}

pub fn log(workspace: &Path, limit: Option<u64>) -> Result<Value, String> {
    let count = limit.unwrap_or(30).clamp(1, 100).to_string();
    let output = git_text(
        workspace,
        &[
            "log",
            "--no-show-signature",
            "--max-count",
            &count,
            "--pretty=format:%H%x1f%h%x1f%s%x1f%an%x1f%ar",
            "--",
        ],
    )?;
    let commits: Vec<Value> = output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\x1f');
            Some(json!({
                "hash": fields.next()?,
                "shortHash": fields.next()?,
                "subject": fields.next()?,
                "author": fields.next()?,
                "date": fields.next().unwrap_or(""),
            }))
        })
        .collect();
    Ok(Value::Array(commits))
}

fn valid_git_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path == "-" {
        return false;
    }
    !Path::new(path).components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

pub fn diff(workspace: &Path, path: &str, staged: bool) -> Result<Value, String> {
    if !valid_git_path(path) {
        return Err("无效的文件路径".to_string());
    }
    let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--unified=3"];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    args.push(path);
    let output = git_text(workspace, &args)?;
    if output.len() > MAX_GIT_DIFF_BYTES {
        let mut end = MAX_GIT_DIFF_BYTES;
        while end > 0 && !output.is_char_boundary(end) {
            end -= 1;
        }
        return Ok(Value::String(format!(
            "{}\n… diff truncated at {MAX_GIT_DIFF_BYTES} bytes",
            &output[..end]
        )));
    }
    Ok(Value::String(output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn repo(tag: &str) -> Option<PathBuf> {
        if Command::new("git").arg("--version").output().is_err() {
            return None;
        }
        let dir = std::env::temp_dir().join(format!("siduo-git-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ok = |args: &[&str]| {
            let status = Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .output()
                .unwrap()
                .status;
            assert!(status.success(), "git {args:?} failed");
        };
        ok(&["init", "-q"]);
        fs::write(dir.join("a.txt"), "hello\n").unwrap();
        ok(&["add", "a.txt"]);
        ok(&[
            "-c",
            "user.email=test@example.com",
            "-c",
            "user.name=Tester",
            "commit",
            "-q",
            "-m",
            "init",
        ]);
        fs::write(dir.join("a.txt"), "hello\nworld\n").unwrap();
        Some(dir)
    }

    #[test]
    fn status_log_and_diff_describe_a_local_repo() {
        let Some(dir) = repo("repo") else {
            return;
        };
        let status = status(&dir).unwrap();
        let files = status["files"].as_array().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0]["path"], "a.txt");
        assert_eq!(files[0]["worktreeStatus"], "M");
        assert_eq!(files[0]["untracked"], false);

        let commits = log(&dir, Some(5)).unwrap();
        assert_eq!(commits[0]["subject"], "init");
        assert_eq!(commits[0]["author"], "Tester");

        let diff = diff(&dir, "a.txt", false).unwrap();
        let text = diff.as_str().unwrap();
        assert!(text.contains("+world"), "diff={text}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_untrusted_diff_paths() {
        let dir = std::env::temp_dir();
        assert!(diff(&dir, "../escape", false).is_err());
        assert!(diff(&dir, "/etc/passwd", false).is_err());
        assert!(diff(&dir, "-", false).is_err());
        assert!(diff(&dir, "", false).is_err());
    }

    #[test]
    fn lists_branches_and_switches_them() {
        let Some(dir) = repo("branches") else {
            return;
        };
        let initial = branch(&dir).unwrap();
        let initial = initial.as_str().unwrap().to_string();
        let status = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["branch", "feature"])
            .status()
            .unwrap();
        assert!(status.success());
        let listed = branches(&dir).unwrap();
        assert_eq!(listed["current"], initial);
        let names: Vec<&str> = listed["branches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap())
            .collect();
        assert!(names.contains(&"feature"));
        checkout(&dir, "feature").unwrap();
        assert_eq!(branch(&dir).unwrap(), "feature");
        assert!(checkout(&dir, "--force").is_err());
        assert!(checkout(&dir, "no such").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
