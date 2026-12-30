//! Siduo-shipped methodology skills, delivered as ordinary goose global skills.
//!
//! The seven skills used to live in goose as compiled built-ins (patches
//! 0054/0056/0058/0059/0064 under `crates/goose/src/skills/builtins/`). They
//! are product content, not engine behaviour, so they now live here and are
//! written into `<goose config>/skills/<name>/SKILL.md` by
//! `goose::prepare_goose_home`. goose discovers `Paths::config_dir()/skills`
//! as a global skill root, so no goose patch is needed to ship them.
//!
//! Ownership rule: a file is only replaced when it is absent or still byte-for-
//! byte what Siduo last wrote (tracked in `.siduo-manifest.json`). A skill the
//! user edited (or created themselves) is left alone.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// `(name, contents)`. `name` is both the directory and the frontmatter name.
pub const BUNDLED_SKILLS: [(&str, &str); 7] = [
    ("brainstorm", include_str!("../skills/brainstorm.md")),
    ("companion", include_str!("../skills/companion.md")),
    ("debug", include_str!("../skills/debug.md")),
    ("plan", include_str!("../skills/plan.md")),
    ("sdd", include_str!("../skills/sdd.md")),
    ("tdd", include_str!("../skills/tdd.md")),
    ("verify", include_str!("../skills/verify.md")),
];

const MANIFEST_NAME: &str = ".siduo-manifest.json";

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Manifest {
    #[serde(default)]
    files: BTreeMap<String, String>,
    /// Names the user removed; sync leaves them absent until an explicit restore.
    #[serde(default)]
    removed: std::collections::BTreeSet<String>,
}

fn manifest_path(skills_dir: &Path) -> std::path::PathBuf {
    skills_dir.join(MANIFEST_NAME)
}

fn read_manifest(skills_dir: &Path) -> Manifest {
    fs::read_to_string(manifest_path(skills_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Write the bundled methodology skills into `<config_dir>/skills`.
pub fn sync_bundled_skills(config_dir: &Path) -> io::Result<()> {
    sync_with(config_dir, &BUNDLED_SKILLS)
}

fn sync_with(config_dir: &Path, skills: &[(&str, &str)]) -> io::Result<()> {
    sync_into_skills_dir(&config_dir.join("skills"), skills)
}

fn sync_into_skills_dir(skills_dir: &Path, skills: &[(&str, &str)]) -> io::Result<()> {
    fs::create_dir_all(skills_dir)?;
    let manifest_file = manifest_path(skills_dir);
    let mut manifest = read_manifest(skills_dir);
    let before = manifest.clone();

    for (name, content) in skills {
        let dir = skills_dir.join(name);
        let path = dir.join("SKILL.md");
        let bytes = content.as_bytes();
        let existing = fs::read(&path).ok();
        let previous = manifest.files.get(*name).cloned();
        let tombstoned = manifest.removed.contains(*name);
        let new_hash = crate::backend_profile::sha256_hex(bytes);
        if existing.is_none() && previous.is_some() {
            // Record the deletion once instead of resurrecting the skill on
            // the next startup; restore_bundled_skills clears this tombstone.
            manifest.files.remove(*name);
            manifest.removed.insert(name.to_string());
            continue;
        }
        if existing.is_none() && tombstoned {
            continue;
        }
        let should_write = match (&existing, &previous) {
            // Absent and never recorded: first install (unless tombstoned above).
            (None, _) => true,
            // Present and recorded by us: only rewrite while it is unchanged
            // since our last write (or already the new bytes).
            (Some(current), Some(last)) => {
                manifest.removed.remove(*name);
                crate::backend_profile::sha256_hex(current) == *last || current == bytes
            }
            // Present, never recorded by us: adopt only if it is exactly our content.
            (Some(current), None) => {
                manifest.removed.remove(*name);
                current == bytes
            }
        };
        if !should_write {
            continue;
        }
        if existing.as_deref() != Some(bytes) {
            fs::create_dir_all(&dir)?;
            crate::fsutil::atomic_write(&path, bytes)?;
        }
        manifest.files.insert(name.to_string(), new_hash);
    }

    if manifest != before || !manifest_file.exists() {
        let text = serde_json::to_string_pretty(&manifest)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        crate::fsutil::atomic_write(&manifest_file, format!("{text}\n").as_bytes())?;
    }
    Ok(())
}

fn restore_bundled_skills_at(config_dir: &Path) -> io::Result<()> {
    restore_with(config_dir, &BUNDLED_SKILLS)
}

fn restore_with(config_dir: &Path, skills: &[(&str, &str)]) -> io::Result<()> {
    restore_into_skills_dir(&config_dir.join("skills"), skills)
}

fn restore_into_skills_dir(skills_dir: &Path, skills: &[(&str, &str)]) -> io::Result<()> {
    fs::create_dir_all(skills_dir)?;
    let manifest_file = manifest_path(skills_dir);
    let mut manifest = read_manifest(skills_dir);
    for (name, _) in skills {
        manifest.removed.remove(*name);
    }
    let text = serde_json::to_string_pretty(&manifest)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    crate::fsutil::atomic_write(&manifest_file, format!("{text}\n").as_bytes())?;
    sync_into_skills_dir(skills_dir, skills)
}

/// Restores deleted bundled skills for configured external backend presets.
pub fn restore_bundled_skills_for_external_backends(
    home: &Path,
    presets: &[String],
) -> Vec<(String, io::Result<()>)> {
    let mut seen = std::collections::BTreeSet::new();
    let mut outcomes = Vec::new();
    for preset in presets {
        let Some(relative) = external_global_skill_dir(preset) else {
            continue;
        };
        if !seen.insert(relative) {
            continue;
        }
        let result = restore_into_skills_dir(&home.join(relative), &BUNDLED_SKILLS);
        outcomes.push((preset.clone(), result));
    }
    outcomes
}

/// Clears deletion tombstones for bundled skills and re-projects them.
#[tauri::command]
pub fn restore_bundled_skills() -> Result<(), String> {
    let root = crate::data_root()?;
    let config_dir = root
        .join("goose-home")
        .join("Block")
        .join("goose")
        .join("config");
    restore_bundled_skills_at(&config_dir).map_err(|error| format!("无法恢复随包技能：{error}"))?;
    let file = crate::backend::load(&root).unwrap_or_default();
    let presets: Vec<String> = file
        .profiles
        .iter()
        .filter_map(|profile| crate::backend::effective_preset(profile).map(str::to_string))
        .collect();
    if let Some(home) = dirs::home_dir() {
        for (preset, outcome) in restore_bundled_skills_for_external_backends(&home, &presets) {
            if let Err(error) = outcome {
                crate::log_warn!(
                    "skills",
                    "failed to restore bundled skills for {preset}: {error}"
                );
            }
        }
    }
    Ok(())
}

/// The home-relative global skill directory of an external backend preset,
/// from the shared adapter facts. goose is skipped: it reads the bundled
/// skills from Siduo's own goose config dir (`sync_bundled_skills`).
pub fn external_global_skill_dir(preset: &str) -> Option<&'static str> {
    if preset == "goose" {
        return None;
    }
    crate::adapter_facts::fact(preset).map(|fact| fact.global_dir)
}

/// Writes the bundled methodology skills into each configured external
/// backend's global skill directory (home-relative, from the adapter facts).
///
/// Ownership follows `sync_with`: a file is only written when absent, already
/// identical, or still byte-for-byte what Siduo last wrote; a user-edited or
/// foreign same-named skill is left alone. Presets that resolve to the same
/// directory are synced once. Best-effort: failures are returned for the
/// caller to log and never abort startup.
pub fn sync_bundled_skills_for_external_backends(
    home: &Path,
    presets: &[String],
) -> Vec<(String, io::Result<()>)> {
    let mut seen = std::collections::BTreeSet::new();
    let mut outcomes = Vec::new();
    for preset in presets {
        let Some(relative) = external_global_skill_dir(preset) else {
            continue;
        };
        if !seen.insert(relative) {
            continue;
        }
        let result = sync_into_skills_dir(&home.join(relative), &BUNDLED_SKILLS);
        outcomes.push((preset.clone(), result));
    }
    outcomes
}

/// Applies [`sync_bundled_skills_for_external_backends`] for the presets of
/// the configured backend profiles, logging (never propagating) failures.
pub fn sync_external_bundled_skills(profiles: &[crate::backend::BackendProfile]) {
    let Some(home) = dirs::home_dir() else {
        return;
    };
    let presets: Vec<String> = profiles
        .iter()
        .filter_map(|profile| crate::backend::effective_preset(profile).map(str::to_string))
        .collect();
    for (preset, outcome) in sync_bundled_skills_for_external_backends(&home, &presets) {
        if let Err(error) = outcome {
            crate::log_warn!(
                "skills",
                "failed to project bundled skills for {preset}: {error}"
            );
        }
    }
}

/// Copy the bundled skills into a probe workspace's `.agents/skills`.
///
/// Skill probes run with `GOOSE_DISABLE_GLOBAL_SKILLS=1` so user-level skills
/// do not skew the test. That switch also hides the app-managed global skills,
/// so the probe workspace gets its own project-level copy; `skip` is the
/// directory name of the draft skill under test and is never overwritten.
pub fn write_probe_pack(workspace: &Path, skip: &str) -> io::Result<()> {
    let root = workspace.join(".agents").join("skills");
    let skip_key = normalized_skill_dir(skip);
    for (name, content) in BUNDLED_SKILLS {
        if normalized_skill_dir(name) == skip_key {
            continue;
        }
        let dir = root.join(name);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("SKILL.md"), content.as_bytes())?;
    }
    Ok(())
}

/// Windows treats names as case-insensitive and strips trailing dots/spaces.
fn normalized_skill_dir(name: &str) -> String {
    name.trim_end_matches(['.', ' ']).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "siduo-skill-pack-{label}-{}",
            crate::goose::generate_token()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writes_all_bundled_skills_and_manifest() {
        let config = temp_dir("write");
        sync_bundled_skills(&config).unwrap();
        for (name, content) in BUNDLED_SKILLS {
            let text = fs::read_to_string(config.join("skills").join(name).join("SKILL.md"))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(text, content);
        }
        let manifest: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(config.join("skills").join(MANIFEST_NAME)).unwrap(),
        )
        .unwrap();
        assert_eq!(
            manifest["files"].as_object().unwrap().len(),
            BUNDLED_SKILLS.len()
        );
        let _ = fs::remove_dir_all(&config);
    }

    #[test]
    fn re_prepare_is_idempotent_and_updates_untouched_content() {
        let config = temp_dir("upgrade");
        sync_with(&config, &[("plan", "v1")]).unwrap();
        let path = config.join("skills").join("plan").join("SKILL.md");
        assert_eq!(fs::read_to_string(&path).unwrap(), "v1");
        // Second run with new shipped content: file was untouched -> upgraded.
        sync_with(&config, &[("plan", "v2")]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "v2");
        // Running the same version again keeps the manifest stable.
        sync_with(&config, &[("plan", "v2")]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "v2");
        let _ = fs::remove_dir_all(&config);
    }

    #[test]
    fn user_deleted_skill_stays_deleted_until_explicit_restore() {
        let config = temp_dir("deleted");
        sync_with(&config, &[("plan", "v1"), ("tdd", "t1")]).unwrap();
        let plan = config.join("skills").join("plan").join("SKILL.md");
        fs::remove_file(&plan).unwrap();
        sync_with(&config, &[("plan", "v2"), ("tdd", "t2")]).unwrap();
        assert!(!plan.exists(), "deleted bundled skill must not be restored");

        restore_with(&config, &[("plan", "v2"), ("tdd", "t2")]).unwrap();
        assert_eq!(fs::read_to_string(&plan).unwrap(), "v2");
        let _ = fs::remove_dir_all(&config);
    }

    #[test]
    fn preserves_user_edited_skill_but_updates_others() {
        let config = temp_dir("edited");
        sync_with(&config, &[("plan", "v1"), ("tdd", "t1")]).unwrap();
        let plan = config.join("skills").join("plan").join("SKILL.md");
        let tdd = config.join("skills").join("tdd").join("SKILL.md");
        fs::write(&plan, "my own plan").unwrap();
        sync_with(&config, &[("plan", "v2"), ("tdd", "t2")]).unwrap();
        assert_eq!(fs::read_to_string(&plan).unwrap(), "my own plan");
        assert_eq!(fs::read_to_string(&tdd).unwrap(), "t2");
        let _ = fs::remove_dir_all(&config);
    }

    #[test]
    fn never_clobbers_a_same_named_user_skill() {
        let config = temp_dir("foreign");
        let path = config.join("skills").join("plan").join("SKILL.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "user skill that predates the pack").unwrap();
        sync_with(&config, &[("plan", "v1")]).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "user skill that predates the pack"
        );
        let _ = fs::remove_dir_all(&config);
    }

    #[test]
    fn probe_pack_writes_skills_and_skips_the_draft() {
        let workspace = temp_dir("probe");
        write_probe_pack(&workspace, "plan").unwrap();
        assert!(!workspace
            .join(".agents")
            .join("skills")
            .join("plan")
            .exists());
        for (name, content) in BUNDLED_SKILLS {
            if name == "plan" {
                continue;
            }
            let text = fs::read_to_string(
                workspace
                    .join(".agents")
                    .join("skills")
                    .join(name)
                    .join("SKILL.md"),
            )
            .unwrap();
            assert_eq!(text, content);
        }
        let _ = fs::remove_dir_all(&workspace);
    }

    #[test]
    fn probe_pack_skips_draft_name_case_insensitively_and_with_trailing_dots() {
        for skip in ["Plan", "plan.", "PLAN "] {
            let workspace = temp_dir("probe-skip-normalized");
            write_probe_pack(&workspace, skip).unwrap();
            assert!(
                !workspace
                    .join(".agents")
                    .join("skills")
                    .join("plan")
                    .exists(),
                "draft variant {skip:?} collides with the bundled plan skill"
            );
            let _ = fs::remove_dir_all(&workspace);
        }
    }

    #[test]
    fn bundled_skill_docs_advertise_the_ledger_workflow() {
        let sdd = BUNDLED_SKILLS
            .iter()
            .find(|(name, _)| *name == "sdd")
            .unwrap()
            .1;
        for keyword in ["任务账本", "任务简报", "审查包", "验收单"] {
            assert!(sdd.contains(keyword), "sdd missing {keyword}");
        }
        let plan = BUNDLED_SKILLS
            .iter()
            .find(|(name, _)| *name == "plan")
            .unwrap()
            .1;
        assert!(plan.contains("先加载 sdd"));
        assert!(plan.contains(".siduo/sdd/ledger.json"));
    }

    #[test]
    fn projects_bundled_skills_into_external_global_dirs_only() {
        let home = temp_dir("external-home");
        let presets = vec![
            "claude-code".to_string(),
            "codex".to_string(),
            "goose".to_string(),
            "unknown-preset".to_string(),
        ];
        let outcomes = sync_bundled_skills_for_external_backends(&home, &presets);
        assert_eq!(
            outcomes
                .iter()
                .map(|(preset, _)| preset.as_str())
                .collect::<Vec<_>>(),
            vec!["claude-code", "codex"]
        );
        assert!(outcomes.iter().all(|(_, result)| result.is_ok()));
        for (name, content) in BUNDLED_SKILLS {
            let claude = home.join(".claude/skills").join(name).join("SKILL.md");
            let codex = home.join(".codex/skills").join(name).join("SKILL.md");
            assert_eq!(fs::read_to_string(&claude).unwrap(), content, "{name}");
            assert_eq!(fs::read_to_string(&codex).unwrap(), content, "{name}");
        }
        // goose gets its skills from Siduo's config dir, not the home dir.
        assert!(!home.join(".agents/skills/sdd").exists());
        // Unknown presets map to no directory and create nothing.
        assert!(!home.join(".unknown/skills").exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn external_projection_preserves_user_edited_and_foreign_skills() {
        let home = temp_dir("external-edit");
        let plan_path = home.join(".claude/skills/plan/SKILL.md");
        fs::create_dir_all(plan_path.parent().unwrap()).unwrap();
        fs::write(&plan_path, "my own plan skill").unwrap();
        let presets = vec!["claude-code".to_string()];
        let outcomes = sync_bundled_skills_for_external_backends(&home, &presets);
        assert!(outcomes.iter().all(|(_, result)| result.is_ok()));
        assert_eq!(fs::read_to_string(&plan_path).unwrap(), "my own plan skill");
        let sdd_path = home.join(".claude/skills/sdd/SKILL.md");
        assert_eq!(
            fs::read_to_string(&sdd_path).unwrap(),
            BUNDLED_SKILLS
                .iter()
                .find(|(name, _)| *name == "sdd")
                .unwrap()
                .1
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn external_projection_is_idempotent_and_does_not_rewrite() {
        let home = temp_dir("external-idempotent");
        let presets = vec!["claude-code".to_string()];
        sync_bundled_skills_for_external_backends(&home, &presets);
        let path = home.join(".claude/skills/sdd/SKILL.md");
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let outcomes = sync_bundled_skills_for_external_backends(&home, &presets);
        assert!(outcomes.iter().all(|(_, result)| result.is_ok()));
        let after = fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(before, after);
        let _ = fs::remove_dir_all(&home);
    }
}
