use std::path::{Component, Path, PathBuf};

fn ensure_inside(root: &Path, path: &Path) -> Result<(), String> {
    if path.starts_with(root) {
        Ok(())
    } else {
        Err(format!("工作区必须位于 {} 之内", root.display()))
    }
}

#[cfg(windows)]
fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

#[cfg(not(windows))]
fn strip_verbatim(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// Resolves `raw` to a normalized path under `root` without creating
/// anything. Existing ancestors are canonicalized first, so a symlink inside
/// the root cannot be used to escape it.
pub fn resolve_candidate(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("工作区路径为空".to_string());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("工作区路径必须是绝对路径".to_string());
    }
    if path
        .components()
        .any(|part| matches!(part, Component::ParentDir))
    {
        return Err("工作区路径不能包含 ..".to_string());
    }
    // On Windows canonical paths carry a `\\?\` prefix while the caller's
    // path usually does not; compare both in the same form.
    if path.strip_prefix(root).is_err()
        && strip_verbatim(&path)
            .strip_prefix(strip_verbatim(root))
            .is_err()
    {
        return Err(format!("工作区必须位于 {} 之内", root.display()));
    }
    let mut existing = path.as_path();
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            return Err("工作区路径不合法".to_string());
        };
        missing.push(name.to_os_string());
        existing = existing.parent().ok_or("工作区路径不合法")?;
    }
    let canonical_existing =
        std::fs::canonicalize(existing).map_err(|error| format!("无法解析工作区路径：{error}"))?;
    ensure_inside(root, &canonical_existing)?;
    let mut candidate = canonical_existing;
    for name in missing.iter().rev() {
        candidate.push(name);
    }
    Ok(candidate)
}

pub fn create_workspace(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let candidate = resolve_candidate(root, raw)?;
    if candidate.exists() && !candidate.is_dir() {
        return Err(format!("工作区路径不是目录：{}", candidate.display()));
    }
    std::fs::create_dir_all(&candidate).map_err(|error| format!("无法创建工作区目录：{error}"))?;
    let canonical = std::fs::canonicalize(&candidate)
        .map_err(|error| format!("无法解析工作区目录：{error}"))?;
    ensure_inside(root, &canonical)?;
    if !canonical.is_dir() {
        return Err(format!("工作区路径不是目录：{}", canonical.display()));
    }
    Ok(canonical)
}

pub fn activate_workspace(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let candidate = resolve_candidate(root, raw)?;
    let canonical = std::fs::canonicalize(&candidate)
        .map_err(|_| format!("工作区目录不存在：{}", candidate.display()))?;
    ensure_inside(root, &canonical)?;
    if !canonical.is_dir() {
        return Err(format!("工作区路径不是目录：{}", canonical.display()));
    }
    std::fs::read_dir(&canonical).map_err(|error| format!("工作区目录无读取权限：{error}"))?;
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempRoot {
        path: PathBuf,
    }

    impl TempRoot {
        fn new(tag: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("siduo-workspaces-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self {
                path: std::fs::canonicalize(&path).unwrap(),
            }
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn creates_nested_workspaces_inside_the_root() {
        let root = TempRoot::new("create");
        let target = root.path.join("demo").join("nested");
        let created = create_workspace(&root.path, target.to_str().unwrap()).unwrap();
        assert!(created.is_dir());
        assert!(created.starts_with(&root.path));
        assert_eq!(created, target.canonicalize().unwrap());
    }

    #[test]
    fn rejects_outside_relative_and_parent_paths() {
        let root = TempRoot::new("reject");
        let outside = std::env::temp_dir().join(format!("siduo-outside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&outside);
        assert!(create_workspace(&root.path, outside.to_str().unwrap()).is_err());
        assert!(!outside.exists());
        assert!(create_workspace(&root.path, "relative/dir").is_err());
        let parent_escape = format!("{}/../escape", root.path.display());
        assert!(create_workspace(&root.path, &parent_escape).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape() {
        let root = TempRoot::new("symlink");
        let outside = TempRoot::new("symlink-outside");
        let link = root.path.join("link");
        std::os::unix::fs::symlink(&outside.path, &link).unwrap();
        let target = link.join("escaped");
        assert!(create_workspace(&root.path, target.to_str().unwrap()).is_err());
        assert!(!outside.path.join("escaped").exists());
    }

    #[test]
    fn activates_only_existing_directories() {
        let root = TempRoot::new("active");
        let dir = root.path.join("existing");
        std::fs::create_dir_all(&dir).unwrap();
        let active = activate_workspace(&root.path, dir.to_str().unwrap()).unwrap();
        assert_eq!(active, dir.canonicalize().unwrap());
        assert!(
            activate_workspace(&root.path, root.path.join("missing").to_str().unwrap()).is_err()
        );
    }
}
