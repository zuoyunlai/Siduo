//! Single source of truth for host adapter facts (FR-035).
//!
//! Every backend preset with a Host-managed native skill directory is listed
//! once here: display name, workspace-relative project directory,
//! home-relative global directory and its verified Library projection target.
//! `native_skills` derives its directory lookup and exported target list from
//! this table; `library` derives its projection targets from the same rows.
//! The UI consumes the same table through the `native_skill_targets` command.

/// Verified Library projection facts for a backend preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectionFact {
    /// Stable binding scope used by `.siduo/library/bindings.json`.
    pub binding_id: &'static str,
    /// True when the backend exposes its own native on/off switch.
    pub native_switch: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdapterFact {
    pub preset: &'static str,
    pub display_name: &'static str,
    /// Project-level skill directory, relative to the workspace root.
    pub project_dir: &'static str,
    /// Global skill directory, relative to the user's home directory.
    pub global_dir: &'static str,
    /// Verified Library projection target for this preset, if any.
    pub projection: Option<ProjectionFact>,
}

/// Ordered so the derived projection targets keep `.agents/skills` before
/// `.claude/skills` (the established projection plan order).
pub const ADAPTER_FACTS: [AdapterFact; 9] = [
    AdapterFact {
        preset: "goose",
        display_name: "goose",
        project_dir: ".agents/skills",
        global_dir: ".agents/skills",
        projection: Some(ProjectionFact {
            binding_id: "shared",
            native_switch: false,
        }),
    },
    AdapterFact {
        preset: "claude-code",
        display_name: "Claude Code",
        project_dir: ".claude/skills",
        global_dir: ".claude/skills",
        projection: Some(ProjectionFact {
            binding_id: "claude-code",
            native_switch: true,
        }),
    },
    AdapterFact {
        preset: "codex",
        display_name: "Codex",
        project_dir: ".agents/skills",
        global_dir: ".codex/skills",
        projection: None,
    },
    AdapterFact {
        preset: "gemini",
        display_name: "Gemini CLI",
        project_dir: ".gemini/skills",
        global_dir: ".gemini/skills",
        projection: None,
    },
    AdapterFact {
        preset: "qwen-code",
        display_name: "Qwen Code",
        project_dir: ".qwen/skills",
        global_dir: ".qwen/skills",
        projection: None,
    },
    AdapterFact {
        preset: "kimi",
        display_name: "Kimi Code",
        project_dir: ".kimi/skills",
        global_dir: ".kimi/skills",
        projection: None,
    },
    AdapterFact {
        preset: "qoder",
        display_name: "Qoder",
        project_dir: ".qoder/skills",
        global_dir: ".qoder/skills",
        projection: None,
    },
    AdapterFact {
        preset: "codebuddy",
        display_name: "CodeBuddy",
        project_dir: ".codebuddy/skills",
        global_dir: ".codebuddy/skills",
        projection: None,
    },
    AdapterFact {
        preset: "antigravity",
        display_name: "Antigravity CLI",
        project_dir: ".agents/skills",
        global_dir: ".gemini/config/skills",
        projection: None,
    },
];

/// Looks up one preset's Host adapter facts.
pub fn fact(preset: &str) -> Option<&'static AdapterFact> {
    ADAPTER_FACTS.iter().find(|fact| fact.preset == preset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_lists_every_verified_preset_once_with_complete_directories() {
        let presets: Vec<&str> = ADAPTER_FACTS.iter().map(|fact| fact.preset).collect();
        assert_eq!(
            presets,
            vec![
                "goose",
                "claude-code",
                "codex",
                "gemini",
                "qwen-code",
                "kimi",
                "qoder",
                "codebuddy",
                "antigravity",
            ]
        );
        for fact in ADAPTER_FACTS {
            assert!(!fact.display_name.is_empty(), "{}", fact.preset);
            assert!(!fact.project_dir.is_empty(), "{}", fact.preset);
            assert!(!fact.global_dir.is_empty(), "{}", fact.preset);
        }
        assert_eq!(fact("claude-code").unwrap().display_name, "Claude Code");
        assert_eq!(fact("codex").unwrap().project_dir, ".agents/skills");
        assert_eq!(fact("codex").unwrap().global_dir, ".codex/skills");
        assert_eq!(fact("goose").unwrap().project_dir, ".agents/skills");
        assert_eq!(fact("goose").unwrap().global_dir, ".agents/skills");
        assert_eq!(fact("qwen-code").unwrap().display_name, "Qwen Code");
        assert_eq!(fact("antigravity").unwrap().project_dir, ".agents/skills");
        assert_eq!(
            fact("antigravity").unwrap().global_dir,
            ".gemini/config/skills"
        );
        assert!(fact("unknown-preset").is_none());
    }

    #[test]
    fn library_projection_targets_are_derived_from_the_adapter_table() {
        let derived: Vec<(String, String, Option<String>, bool)> = ADAPTER_FACTS
            .iter()
            .filter_map(|fact| {
                fact.projection.map(|projection| {
                    (
                        fact.project_dir.to_string(),
                        projection.binding_id.to_string(),
                        Some(fact.preset.to_string()),
                        projection.native_switch,
                    )
                })
            })
            .collect();
        assert_eq!(
            derived,
            vec![
                (
                    ".agents/skills".to_string(),
                    "shared".to_string(),
                    Some("goose".to_string()),
                    false
                ),
                (
                    ".claude/skills".to_string(),
                    "claude-code".to_string(),
                    Some("claude-code".to_string()),
                    true
                ),
            ]
        );

        let targets = crate::library::verified_targets();
        assert_eq!(targets.len(), derived.len());
        for (target, expected) in targets.iter().zip(derived.iter()) {
            assert_eq!(target.dir, expected.0);
            assert_eq!(target.binding_id, expected.1);
            assert_eq!(target.preset.map(str::to_string), expected.2);
            assert_eq!(target.native_switch, expected.3);
        }
        assert_eq!(
            crate::library::target_dirs(),
            vec![".agents/skills", ".claude/skills"]
        );
    }

    #[test]
    fn exported_targets_include_every_row_and_derive_projection_fields() {
        let exported = crate::native_skills::native_skill_targets();
        assert_eq!(exported.len(), ADAPTER_FACTS.len());
        for (target, fact) in exported.iter().zip(ADAPTER_FACTS.iter()) {
            assert_eq!(target.preset, fact.preset);
            assert_eq!(target.display_name, fact.display_name);
            assert_eq!(target.project_dir, fact.project_dir);
            assert_eq!(target.global_dir, format!("~/{}", fact.global_dir));
            assert_eq!(target.projectable, fact.projection.is_some());
            assert_eq!(
                target.projection_dir.as_deref(),
                fact.projection.map(|_| fact.project_dir)
            );
            assert_eq!(
                target.binding_id.as_deref(),
                fact.projection.map(|projection| projection.binding_id)
            );
            assert_eq!(
                target.native_switch,
                fact.projection
                    .is_some_and(|projection| projection.native_switch)
            );
        }
    }
}
