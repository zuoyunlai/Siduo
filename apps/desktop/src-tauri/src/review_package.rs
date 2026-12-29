use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

pub const MAX_DIFF_BYTES: usize = 256 * 1024;
pub const MAX_SECTION_BYTES: usize = 64 * 1024;

pub struct ReviewPackage {
    pub relative: String,
    pub content: String,
    pub truncated: bool,
    pub log_truncated: bool,
    pub stat_truncated: bool,
    pub diff_truncated: bool,
}

pub fn safe_task_id(task_id: &str) -> String {
    let mut out = String::with_capacity(task_id.len());
    for ch in task_id.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
        } else {
            out.push('-');
        }
    }
    if out.is_empty() {
        "task".to_string()
    } else {
        out
    }
}

fn is_hex_ref(value: &str) -> bool {
    (4..=40).contains(&value.len()) && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

/// Deadline for the review package's git reads. The package generation runs on
/// the UI thread's request path, so a hung git must fail instead of blocking.
const GIT_DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);

fn run_git_limited(
    workspace: &Path,
    args: &[&str],
    limit: usize,
) -> Result<(String, bool), String> {
    let mut command = crate::platform::git_command();
    command
        .arg("-C")
        .arg(workspace)
        .args(["-c", "core.quotepath=false", "-c", "core.autocrlf=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");
    let output = crate::platform::run_command_capped(
        command,
        limit,
        64 * 1024,
        std::time::Instant::now() + GIT_DEADLINE,
    )
    .map_err(|error| format!("无法运行 git：{error}"))?;
    if !output.truncated && !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok((
        String::from_utf8_lossy(&output.stdout).to_string(),
        output.truncated,
    ))
}

fn truncate_at_boundary(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_string(), false);
    }
    let mut cut = max;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    (text[..cut].to_string(), true)
}

pub fn review_package(
    workspace: &Path,
    task_id: &str,
    base: &str,
    head: &str,
) -> Result<ReviewPackage, String> {
    review_package_with_limits(
        workspace,
        task_id,
        base,
        head,
        MAX_DIFF_BYTES,
        MAX_SECTION_BYTES,
    )
}

#[cfg(test)]
fn review_package_with_limit(
    workspace: &Path,
    task_id: &str,
    base: &str,
    head: &str,
    max_diff_bytes: usize,
) -> Result<ReviewPackage, String> {
    review_package_with_limits(
        workspace,
        task_id,
        base,
        head,
        max_diff_bytes,
        MAX_SECTION_BYTES,
    )
}

fn review_package_with_limits(
    workspace: &Path,
    task_id: &str,
    base: &str,
    head: &str,
    max_diff_bytes: usize,
    max_section_bytes: usize,
) -> Result<ReviewPackage, String> {
    if !workspace.is_dir() {
        return Err("工作区不是目录".to_string());
    }
    if !is_hex_ref(base) || !is_hex_ref(head) {
        return Err("base/head 必须是 commit id".to_string());
    }

    let range = format!("{base}..{head}");
    let (log_raw, log_cut) = run_git_limited(
        workspace,
        &["log", "--no-show-signature", "--format=%h %s", &range],
        max_section_bytes,
    )?;
    let (stat_raw, stat_cut) = run_git_limited(
        workspace,
        &["diff", "--no-ext-diff", "--no-textconv", "--stat", &range],
        max_section_bytes,
    )?;
    let (diff_raw, diff_cut) = run_git_limited(
        workspace,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            &range,
        ],
        max_diff_bytes,
    )?;

    let (log, log_boundary) = truncate_at_boundary(log_raw.trim_end(), max_section_bytes);
    let (stat, stat_boundary) = truncate_at_boundary(stat_raw.trim_end(), max_section_bytes);
    let (diff, diff_boundary) = truncate_at_boundary(&diff_raw, max_diff_bytes);
    let log_truncated = log_cut || log_boundary;
    let stat_truncated = stat_cut || stat_boundary;
    let diff_truncated = diff_cut || diff_boundary;

    let mut content = format!(
        "# 审查包：{task_id}\n\n- base: {base}\n- head: {head}\n\n## 提交\n{log}\n\n## 变更统计\n{stat}\n\n## 差异\n{diff}"
    );
    if log_truncated {
        content.push_str(&format!(
            "\n\n[已截断：提交列表超过 {max_section_bytes} 字节]\n"
        ));
    }
    if stat_truncated {
        content.push_str(&format!(
            "\n\n[已截断：变更统计超过 {max_section_bytes} 字节]\n"
        ));
    }
    if diff_truncated {
        content.push_str(&format!("\n\n[已截断：diff 超过 {max_diff_bytes} 字节]\n"));
    }

    Ok(ReviewPackage {
        relative: format!(".siduo/sdd/reviews/{}.review.md", safe_task_id(task_id)),
        content,
        truncated: log_truncated || stat_truncated || diff_truncated,
        log_truncated,
        stat_truncated,
        diff_truncated,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPackageResult {
    pub path: String,
    pub bytes: usize,
    pub truncated: bool,
    pub artifact: ArtifactRef,
}

/// A versioned description of one generated review/acceptance artifact
/// (FR-013). It is derived only from the file name and content hash; it is a
/// content digest, not a signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactRef {
    pub artifact_id: String,
    pub name: String,
    pub media_type: String,
    pub path: String,
    pub sha256: String,
    pub bytes: usize,
    pub producer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn artifact_id(name: &str, sha256: &str) -> String {
    format!("artifact:{name}:{sha256}")
}

pub(crate) fn artifact_ref(
    name: &str,
    relative: &str,
    content: &[u8],
    producer: &str,
    previous: Option<&[u8]>,
) -> ArtifactRef {
    let sha256 = sha256_hex(content);
    let supersedes = match previous {
        Some(bytes) if bytes != content => Some(artifact_id(name, &sha256_hex(bytes))),
        _ => None,
    };
    ArtifactRef {
        artifact_id: artifact_id(name, &sha256),
        name: name.to_string(),
        media_type: "text/markdown".to_string(),
        path: relative.to_string(),
        sha256,
        bytes: content.len(),
        producer: producer.to_string(),
        supersedes,
    }
}

fn ensure_review_directory(
    workspace: &Path,
) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let root = workspace
        .canonicalize()
        .map_err(|error| format!("无法解析工作区：{error}"))?;
    if !root.is_dir() {
        return Err("工作区不是目录".to_string());
    }
    let mut directory = root.clone();
    for component in [".siduo", "sdd", "reviews"] {
        let candidate = directory.join(component);
        match fs::symlink_metadata(&candidate) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() || !metadata.is_dir() {
                    return Err("审查包目录必须位于工作区内且不能是链接".to_string());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match fs::create_dir(&candidate) {
                    Ok(()) => {}
                    // Another writer created the directory between our check
                    // and create: re-validate it below instead of failing.
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        let metadata = fs::symlink_metadata(&candidate)
                            .map_err(|error| format!("无法检查审查包目录：{error}"))?;
                        if metadata.file_type().is_symlink() || !metadata.is_dir() {
                            return Err("审查包目录必须位于工作区内且不能是链接".to_string());
                        }
                    }
                    Err(error) => {
                        return Err(format!("无法创建审查包目录：{error}"));
                    }
                }
            }
            Err(error) => {
                return Err(format!("无法检查审查包目录：{error}"));
            }
        }
        let canonical = candidate
            .canonicalize()
            .map_err(|error| format!("无法解析审查包目录：{error}"))?;
        if !canonical.starts_with(&root) {
            return Err("审查包目录必须位于工作区内".to_string());
        }
        directory = canonical;
    }
    Ok((root, directory))
}

/// Writes one review artifact under `.siduo/sdd/reviews/` after the shared
/// directory guards. Both the review package and the acceptance sheet go
/// through here, so neither can bypass the symlink/junction checks.
pub(crate) fn write_review_artifact(
    workspace: &Path,
    relative: &str,
    content: &[u8],
    producer: &str,
) -> Result<(usize, ArtifactRef), String> {
    let (root, directory) = ensure_review_directory(workspace)?;
    let _guard = crate::platform::open_dir_guard(&directory, &root)
        .map_err(|_| "审查包目录必须位于工作区内且不能是链接".to_string())?;
    let file_name = relative
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && *name != "." && *name != ".." && !name.contains('\\'))
        .ok_or_else(|| "审查包路径无效".to_string())?;
    let target = directory.join(file_name);
    crate::persist::with_file_locks(&[target.as_path()], || {
        if fs::symlink_metadata(&target)
            .map(|metadata| metadata.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err("审查包目标不能是符号链接".to_string());
        }
        let previous = if target.is_file() {
            Some(fs::read(&target).map_err(|error| format!("无法读取上一版审查包：{error}"))?)
        } else {
            None
        };
        if previous.as_deref() != Some(content) {
            crate::fsutil::atomic_write(&target, content)
                .map_err(|error| format!("无法写入审查包：{error}"))?;
        }
        let artifact = artifact_ref(file_name, relative, content, producer, previous.as_deref());
        Ok((content.len(), artifact))
    })
}

fn write_review_package_at(
    workspace: &Path,
    task_id: &str,
    base: &str,
    head: &str,
) -> Result<ReviewPackageResult, String> {
    let package = review_package(workspace, task_id, base, head)?;
    let (bytes, artifact) = write_review_artifact(
        workspace,
        &package.relative,
        package.content.as_bytes(),
        "review-package",
    )?;
    Ok(ReviewPackageResult {
        path: package.relative,
        bytes,
        truncated: package.truncated,
        artifact,
    })
}

#[tauri::command(async)]
pub fn write_review_package(
    backend: tauri::State<'_, crate::goose::BackendState>,
    workspace: String,
    task_id: String,
    base: String,
    head: String,
) -> Result<ReviewPackageResult, String> {
    // FR-005: this writes a file into `workspace` and runs local git for the diff.
    // Under a declared-remote scope that path is a POSIX remote path being canonicalized,
    // written and diffed on the local disk, so the scope is decided first.
    crate::workspace_scope::require_local_scope(&backend)?;
    // FR-002 / FR-015 (audit 2026-12-28): generating a review package reads the
    // workspace and writes `.siduo`, so an untrusted workspace is refused before
    // git runs or any file is written.
    crate::workspace_trust::require_trusted(&backend.home, &workspace, "生成审查包")?;
    write_review_package_at(Path::new(&workspace), &task_id, &base, &head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_root() -> PathBuf {
        std::env::temp_dir().join(format!(
            "siduo-review-package-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn git(root: &Path, args: &[&str]) {
        let status = crate::platform::quiet_command("git")
            .arg("-C")
            .arg(root)
            .args([
                "-c",
                "user.name=Siduo Test",
                "-c",
                "user.email=test@siduo.local",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {:?} failed", args);
    }

    fn repo_with_two_commits() -> (PathBuf, String, String) {
        let root = unique_root();
        fs::create_dir_all(&root).unwrap();
        git(&root, &["init"]);
        fs::write(root.join("a.txt"), "one\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-m", "first"]);
        let base = String::from_utf8(
            crate::platform::quiet_command("git")
                .arg("-C")
                .arg(&root)
                .args(["rev-parse", "HEAD"])
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_string();
        fs::write(root.join("a.txt"), "two\n").unwrap();
        git(&root, &["commit", "-am", "second"]);
        let head = String::from_utf8(
            crate::platform::quiet_command("git")
                .arg("-C")
                .arg(&root)
                .args(["rev-parse", "HEAD"])
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_string();
        (root, base, head)
    }

    #[test]
    fn builds_log_stat_and_diff() {
        let (root, base, head) = repo_with_two_commits();
        let package = review_package(&root, "task-1", &base, &head).unwrap();

        assert_eq!(package.relative, ".siduo/sdd/reviews/task-1.review.md");
        assert!(package.content.contains("second"));
        assert!(package.content.contains("a.txt"));
        assert!(package.content.contains("-one"));
        assert!(package.content.contains("+two"));
        assert!(!package.truncated);
        fs::remove_dir_all(root).ok();
    }

    /// Audit 2026-12-28 P0-1: a repo's `.gitattributes` + `diff.<driver>.textconv`
    /// must not execute a program while generating a review package.
    #[cfg(windows)]
    #[test]
    fn review_package_cannot_execute_repo_configured_textconv() {
        let (root, base, head) = repo_with_two_commits();
        let marker = root.join("textconv-marker.txt");
        let script = root.join("textconv-probe.cmd");
        fs::write(
            &script,
            format!(
                "@echo off\r\necho ran> \"{}\"\r\ntype \"%~1\"\r\n",
                marker.display()
            ),
        )
        .unwrap();
        fs::write(root.join(".gitattributes"), "*.txt diff=probe\n").unwrap();
        let script_text = script.to_string_lossy().into_owned();
        git(&root, &["config", "diff.probe.textconv", &script_text]);

        let package = review_package(&root, "t", &base, &head).unwrap();
        assert!(package.content.contains("+two"), "{}", package.content);
        assert!(!package.truncated);
        assert!(
            !marker.exists(),
            "repo-configured textconv driver must not run for a review package"
        );
        fs::remove_dir_all(root).ok();
    }

    /// Audit 2026-12-28 P0-1: repo `log.showSignature=true` + `gpg.program`
    /// must not run the configured program while collecting review commits.
    #[cfg(windows)]
    #[test]
    fn review_package_cannot_show_repo_configured_gpg_signature() {
        use std::io::Write;

        let (root, base, _head) = repo_with_two_commits();
        let rev = |spec: &str| -> String {
            String::from_utf8(
                crate::platform::quiet_command("git")
                    .arg("-C")
                    .arg(&root)
                    .args(["rev-parse", spec])
                    .output()
                    .unwrap()
                    .stdout,
            )
            .unwrap()
            .trim()
            .to_string()
        };
        let tree = rev("HEAD^{tree}");
        let parent = rev("HEAD");
        let stamp = 1_700_000_000_u64;
        let raw = format!(
            "tree {tree}\nparent {parent}\nauthor T <t@e> {stamp} +0000\ncommitter T <t@e> {stamp} +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n fakepgp\n -----END PGP SIGNATURE-----\n\nsigned one\n"
        );
        let mut child = crate::platform::quiet_command("git");
        child
            .arg("-C")
            .arg(&root)
            .args(["hash-object", "-t", "commit", "-w", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = child.spawn().unwrap();
        child
            .stdin
            .as_mut()
            .expect("git stdin")
            .write_all(raw.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "hash-object failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let signed = String::from_utf8(output.stdout).unwrap().trim().to_string();
        git(&root, &["update-ref", "refs/heads/main", &signed]);
        git(&root, &["symbolic-ref", "HEAD", "refs/heads/main"]);

        let marker = root.join("gpg-marker.txt");
        let script = root.join("gpg-probe.cmd");
        fs::write(
            &script,
            format!(
                "@echo off\r\necho pwned> \"{}\"\r\necho fake-sig\r\nexit /b 0\r\n",
                marker.display()
            ),
        )
        .unwrap();
        let script_text = script.to_string_lossy().into_owned();
        git(&root, &["config", "log.showSignature", "true"]);
        git(&root, &["config", "gpg.program", &script_text]);

        let package = review_package(&root, "t", &base, &signed).unwrap();
        assert!(
            package.content.contains("signed one"),
            "{}",
            package.content
        );
        assert!(
            !marker.exists(),
            "repo-configured gpg.program must not run for a review package"
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_non_hex_refs() {
        let (root, _base, head) = repo_with_two_commits();
        assert!(review_package(&root, "t", "-n1", &head).is_err());
        assert!(review_package(&root, "t", "HEAD~1..x", &head).is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rejects_a_non_git_workspace() {
        let root = unique_root();
        fs::create_dir_all(&root).unwrap();
        assert!(review_package(&root, "t", "abcdef", "abcdef").is_err());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn truncates_the_diff_at_the_limit() {
        let (root, base, head) = repo_with_two_commits();
        let package = review_package_with_limit(&root, "t", &base, &head, 20).unwrap();
        assert!(package.truncated);
        assert!(package.content.contains("已截断"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn truncates_large_metadata_sections() {
        let (root, base, head) = repo_with_two_commits();
        let package = review_package_with_limits(&root, "t", &base, &head, 1024, 5).unwrap();
        assert!(package.truncated);
        assert!(package.content.contains("提交列表超过"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn sanitizes_task_ids() {
        assert_eq!(safe_task_id("a/b c"), "a-b-c");
        assert_eq!(safe_task_id("../x"), "..-x");
        assert_eq!(safe_task_id(""), "task");
    }

    #[cfg(windows)]
    #[test]
    fn refuses_to_write_through_a_workspace_junction() {
        let (root, base, head) = repo_with_two_commits();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let outside = std::env::temp_dir().join(format!(
            "siduo-review-junction-outside-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&outside).unwrap();
        let junction = root.join(".siduo");
        let created = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&junction)
            .arg(&outside)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if !created {
            fs::remove_dir_all(&outside).ok();
            fs::remove_dir_all(&root).ok();
            return;
        }

        let error = write_review_package_at(&root, "audit-task", &base, &head).unwrap_err();
        assert!(error.contains("工作区"), "{error}");
        assert!(!outside.join("sdd/reviews/audit-task.review.md").exists());
        assert!(!outside.join("sdd").exists());

        fs::remove_dir(&junction).ok();
        fs::remove_dir_all(&outside).ok();
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn writes_the_package_under_the_workspace() {
        let (root, base, head) = repo_with_two_commits();
        let result = write_review_package_at(&root, "task 1", &base, &head).unwrap();

        assert_eq!(result.path, ".siduo/sdd/reviews/task-1.review.md");
        assert!(result.bytes > 0);
        assert_eq!(result.artifact.name, "task-1.review.md");
        assert_eq!(result.artifact.media_type, "text/markdown");
        assert_eq!(
            result.artifact.artifact_id,
            format!("artifact:task-1.review.md:{}", result.artifact.sha256)
        );
        let written = fs::read_to_string(root.join(&result.path)).unwrap();
        assert!(written.contains("## 差异"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn artifact_ref_tracks_content_and_supersedes_previous_version() {
        let root = unique_root();
        fs::create_dir_all(&root).unwrap();
        let first = write_review_artifact(
            &root,
            ".siduo/sdd/reviews/task.review.md",
            b"version one",
            "review-package",
        )
        .unwrap()
        .1;
        assert!(first.supersedes.is_none());
        assert_eq!(first.media_type, "text/markdown");
        assert_eq!(first.name, "task.review.md");
        assert_eq!(first.sha256, sha256_hex(b"version one"));
        let second = write_review_artifact(
            &root,
            ".siduo/sdd/reviews/task.review.md",
            b"version two",
            "review-package",
        )
        .unwrap()
        .1;
        assert_ne!(first.artifact_id, second.artifact_id);
        assert_eq!(
            second.supersedes.as_deref(),
            Some(first.artifact_id.as_str())
        );
        assert_eq!(second.sha256, sha256_hex(b"version two"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn unchanged_content_does_not_rewrite_or_self_supersede() {
        let root = unique_root();
        fs::create_dir_all(&root).unwrap();
        let first = write_review_artifact(
            &root,
            ".siduo/sdd/reviews/task.review.md",
            b"same content",
            "review-package",
        )
        .unwrap()
        .1;
        let second = write_review_artifact(
            &root,
            ".siduo/sdd/reviews/task.review.md",
            b"same content",
            "review-package",
        )
        .unwrap()
        .1;
        assert_eq!(first.artifact_id, second.artifact_id);
        assert!(second.supersedes.is_none());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn concurrent_writes_to_the_same_artifact_lock_and_never_self_supersede() {
        let root = unique_root();
        fs::create_dir_all(&root).unwrap();
        let handles: Vec<_> = (0..4)
            .map(|index| {
                let root = root.clone();
                std::thread::spawn(move || {
                    write_review_artifact(
                        &root,
                        ".siduo/sdd/reviews/task.review.md",
                        format!("ersion-{index}").as_bytes(),
                        "review-package",
                    )
                    .unwrap()
                    .1
                })
            })
            .collect();
        let artifacts: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        for artifact in &artifacts {
            if let Some(previous) = &artifact.supersedes {
                assert_ne!(previous, &artifact.artifact_id);
            }
        }
        let final_content =
            fs::read_to_string(root.join(".siduo/sdd/reviews/task.review.md")).unwrap();
        assert!(artifacts
            .iter()
            .any(|artifact| artifact.sha256 == sha256_hex(final_content.as_bytes())));
        fs::remove_dir_all(root).ok();
    }
}
