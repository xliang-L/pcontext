pub mod builtins;
mod cc_clients;
pub mod discovery;
mod dsh;
mod editor_clients;
pub mod error;
mod hooks;
mod json_config;
mod mcp_config;
pub mod projects;
pub mod registry;
pub mod skills_radar;
pub mod surgical;
pub mod types;
mod vibe;

pub use builtins::harness_templates;
pub use discovery::{
    absorb_agent_file, compute_unified_diff, deduplicate_user_vs_managed, inspect_agent_file,
    list_file_backups, restore_file_backup, save_agent_file_safely, scan_agent_files,
    starter_agent_template, validate_agent_file_path, AbsorbReport, AgentFileScope, BackupSnapshot,
    DiffLine, DiffPreview, DiscoveredAgentFile, InspectedAgentFile,
};
pub use error::{AdapterError, Result};
pub use registry::AdapterRegistry;
pub use skills_radar::{
    adopt_external_skills, adopt_external_skills_with_options, adopt_skills, release_skill,
    scan_external_skills, AdoptSkillsReport, DiscoveredExternalSkill,
};
pub use types::{
    AdapterSource, AdapterSpec, AttachPlan, AttachReport, ConfigFormat, DetachReport,
    HarnessDetection, InstructionMode, PlannedAction,
};

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use pcontext_core::{
        compile_for_binding, new_context_item, ContextKind, HarnessBinding, PContextStore,
        Priority, VaultAccess,
    };
    use tempfile::TempDir;

    use super::*;

    fn setup_store_and_home() -> (TempDir, TempDir, PContextStore) {
        let pctx_dir = TempDir::new().unwrap();
        let fake_home = TempDir::new().unwrap();
        let store = PContextStore::new(pctx_dir.path().to_path_buf());
        store.init().unwrap();

        store
            .save_context_item(&new_context_item(
                "rust-style".into(),
                ContextKind::Methodology,
                "Prefer minimal idiomatic Rust".into(),
                vec!["coding".into()],
                Priority::High,
                "Keep crate boundaries crisp and error types explicit.".into(),
            ))
            .unwrap();

        store
            .create_skill(
                "cargo-audit",
                "Verify formatting, clippy, and tests",
                &["coding".into()],
                "# Cargo Audit\nRun cargo clippy && cargo test.",
            )
            .unwrap();

        store
            .create_skill(
                "kyc-helper",
                "Personal KYC checklist",
                &["life-admin".into()],
                "# KYC Helper\nAsk user before reading vault.",
            )
            .unwrap();

        (pctx_dir, fake_home, store)
    }

    #[test]
    fn claude_codex_antigravity_dsh_attach_and_clean_detach() {
        let (_pctx_dir, fake_home, store) = setup_store_and_home();
        let home = fake_home.path();

        // Pre-seed user-authored configs and a colliding user skill to prove surgical safety
        fs::create_dir_all(home.join(".claude/skills/cargo-audit")).unwrap();
        fs::write(
            home.join(".claude/skills/cargo-audit/SKILL.md"),
            "user owned",
        )
        .unwrap();
        fs::write(
            home.join(".claude/CLAUDE.md"),
            "# My Existing Rules\nKeep me.\n",
        )
        .unwrap();
        fs::write(
            home.join(".claude.json"),
            "{\n  \"theme\": \"dark\",\n  \"mcpServers\": {\n    \"other\": { \"command\": \"foo\" }\n  }\n}\n",
        )
        .unwrap();

        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(
            home.join(".codex/config.toml"),
            "# User comment must survive\nmodel = \"o3\"\n",
        )
        .unwrap();

        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        fs::create_dir_all(home.join(".dsh")).unwrap();
        fs::write(home.join(".dsh/cordis.patch.yml"), "# profile: web\n[]\n").unwrap();

        let registry =
            AdapterRegistry::load(&store, home.to_path_buf(), "/usr/local/bin/pcontext".into())
                .unwrap();

        // Verify detection finds all 4 harnesses
        let detected = registry.detect_all();
        assert_eq!(detected.iter().filter(|d| d.installed).count(), 4);
        assert!(detected
            .iter()
            .filter(|d| d.source == AdapterSource::BuiltIn)
            .all(|d| d.installed));

        // 1. Attach Claude Code (coding only -> should NOT link kyc-helper; should skip conflicting cargo-audit)
        let b_claude = HarnessBinding::new("claude-code", vec!["coding".into()], VaultAccess::Deny);
        let c_claude = compile_for_binding(&store, &b_claude).unwrap();
        let r_claude = registry.attach(&store, &b_claude, &c_claude).unwrap();
        assert_eq!(r_claude.skills_skipped_conflicts, vec!["cargo-audit"]);
        assert!(r_claude.skills_linked.is_empty());

        let claude_md = fs::read_to_string(home.join(".claude/CLAUDE.md")).unwrap();
        assert!(claude_md.contains("# My Existing Rules"));
        assert!(claude_md.contains("Prefer minimal idiomatic Rust"));

        let claude_json = fs::read_to_string(home.join(".claude.json")).unwrap();
        assert!(claude_json.contains("\"theme\": \"dark\""));
        assert!(claude_json.contains("\"other\""));
        assert!(claude_json.contains("\"pcontext\""));

        // 2. Attach Codex (coding -> preserves TOML comments!)
        let b_codex = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
        let c_codex = compile_for_binding(&store, &b_codex).unwrap();
        let r_codex = registry.attach(&store, &b_codex, &c_codex).unwrap();
        assert_eq!(r_codex.skills_linked, vec!["cargo-audit"]);
        let codex_toml = fs::read_to_string(home.join(".codex/config.toml")).unwrap();
        assert!(codex_toml.contains("# User comment must survive"));
        assert!(codex_toml.contains("[mcp_servers.pcontext]"));

        // 3. Attach Antigravity (coding)
        let b_agy = HarnessBinding::new("antigravity", vec!["coding".into()], VaultAccess::Deny);
        let c_agy = compile_for_binding(&store, &b_agy).unwrap();
        let r_agy = registry.attach(&store, &b_agy, &c_agy).unwrap();
        assert_eq!(r_agy.skills_linked, vec!["cargo-audit"]);
        assert!(home.join(".gemini/config/mcp_config.json").is_file());

        // 4. Attach DeepSeek Harness (life-admin -> gets kyc-helper, NOT cargo-audit; YAML has transport: stdio)
        let b_dsh = HarnessBinding::new("dsh", vec!["life-admin".into()], VaultAccess::AskEachTime);
        let c_dsh = compile_for_binding(&store, &b_dsh).unwrap();
        let r_dsh = registry.attach(&store, &b_dsh, &c_dsh).unwrap();
        assert_eq!(r_dsh.skills_linked, vec!["kyc-helper"]);
        assert!(home.join(".dsh/skills/pcontext-core/SKILL.md").is_file());
        let dsh_yaml = fs::read_to_string(home.join(".dsh/cordis.patch.yml")).unwrap();
        assert!(dsh_yaml.contains("profile: web"));
        assert!(dsh_yaml.contains("transport: stdio"));

        // Detach all 4 and verify clean restoration without losing user data
        let d_claude = registry.detach(&store, "claude-code").unwrap();
        assert!(d_claude.instructions_cleaned && d_claude.mcp_removed);
        assert_eq!(
            fs::read_to_string(home.join(".claude/CLAUDE.md")).unwrap(),
            "# My Existing Rules\nKeep me.\n"
        );
        // User-owned skill must still be untouched!
        assert_eq!(
            fs::read_to_string(home.join(".claude/skills/cargo-audit/SKILL.md")).unwrap(),
            "user owned"
        );
        let claude_json_after = fs::read_to_string(home.join(".claude.json")).unwrap();
        assert!(claude_json_after.contains("\"other\""));
        assert!(!claude_json_after.contains("\"pcontext\""));

        let d_codex = registry.detach(&store, "codex").unwrap();
        assert!(d_codex.instructions_cleaned && d_codex.mcp_removed);
        assert_eq!(d_codex.skills_removed, vec!["cargo-audit"]);
        let codex_toml_after = fs::read_to_string(home.join(".codex/config.toml")).unwrap();
        assert!(codex_toml_after.contains("# User comment must survive"));
        assert!(!codex_toml_after.contains("pcontext"));

        let d_dsh = registry.detach(&store, "dsh").unwrap();
        assert!(d_dsh.instructions_cleaned && d_dsh.mcp_removed);
        assert_eq!(d_dsh.skills_removed, vec!["kyc-helper"]);
        assert!(!home.join(".dsh/skills/pcontext-core/SKILL.md").exists());
    }

    #[test]
    fn declarative_adapter_toml_onboards_brand_new_harness() {
        let (_pctx_dir, fake_home, store) = setup_store_and_home();
        let home = fake_home.path();
        fs::create_dir_all(home.join(".future-agent")).unwrap();

        fs::write(
            store.adapters_dir().join("future-agent.toml"),
            r#"
id = "future-agent"
display_name = "Future Agent 2027"
detect_paths = ["~/.future-agent"]

[instructions]
path = "~/.future-agent/AGENTS.md"
mode = "managed-fence"

[skills]
dir = "~/.future-agent/skills"

[mcp]
path = "~/.future-agent/mcp.json"
format = "json"
key_path = "mcpServers.pcontext"
"#,
        )
        .unwrap();

        let registry =
            AdapterRegistry::load(&store, home.to_path_buf(), "pcontext".into()).unwrap();
        let binding = HarnessBinding::new("future-agent", vec!["coding".into()], VaultAccess::Deny);
        let compiled = compile_for_binding(&store, &binding).unwrap();
        let report = registry.attach(&store, &binding, &compiled).unwrap();
        assert_eq!(report.skills_linked, vec!["cargo-audit"]);
        assert!(home.join(".future-agent/AGENTS.md").is_file());
        assert!(home.join(".future-agent/mcp.json").is_file());
    }

    #[test]
    fn agent_files_radar_diff_dedup_backup_restore_absorb_and_path_guard() {
        let (_pctx_dir, fake_home, store) = setup_store_and_home();
        let home = fake_home.path();

        // Seed global CLAUDE.md + project AGENTS.md + an existing external skill in ~/.gemini/config/skills
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::create_dir_all(home.join("work/alpha")).unwrap();
        fs::create_dir_all(home.join(".gemini/config/skills/my-deploy")).unwrap();
        fs::write(
            home.join(".gemini/config/skills/my-deploy/SKILL.md"),
            "---\nname: my-deploy\ndescription: Deploy Rust service cleanly\n---\n\n# Deploy\nRun tests first.\n",
        )
        .unwrap();

        let claude_md = home.join(".claude/CLAUDE.md");
        fs::write(
            &claude_md,
            "# Global Rules\n\n## Rust Testing\n- Always run cargo clippy before pushing.\n- Never leak key sk-ant-api03-secret1234567890abcdef.\n",
        )
        .unwrap();

        let proj_agents = home.join("work/alpha/AGENTS.md");
        fs::write(
            &proj_agents,
            "## Alpha Conventions\n- Keep diffs surgical.\n",
        )
        .unwrap();

        let ws_roots = vec![home.join("work").display().to_string()];
        let registry =
            AdapterRegistry::load(&store, home.to_path_buf(), "pcontext".into()).unwrap();

        // 1. Scan finds both global CLAUDE.md and project work/alpha/AGENTS.md
        let found = scan_agent_files(&registry, home, &ws_roots);
        assert!(found.iter().any(|f| f.path == claude_md && f.exists));
        assert!(found
            .iter()
            .any(|f| f.path == proj_agents && f.scope == AgentFileScope::Project));

        // 2. Path safety guard rejects arbitrary sensitive files & traversal
        assert!(
            validate_agent_file_path(Path::new("/etc/passwd"), &registry, home, &ws_roots).is_err()
        );
        assert!(
            validate_agent_file_path(&home.join(".ssh/id_rsa"), &registry, home, &ws_roots)
                .is_err()
        );
        assert!(validate_agent_file_path(
            &home.join("work/../.ssh/AGENTS.md"),
            &registry,
            home,
            &ws_roots
        )
        .is_err());
        assert!(validate_agent_file_path(&claude_md, &registry, home, &ws_roots).is_ok());
        assert!(validate_agent_file_path(&proj_agents, &registry, home, &ws_roots).is_ok());

        // 3. Attach claude-code so managed block exists, then edit user section safely + verify backup & restore
        let b = HarnessBinding::new("claude-code", vec!["coding".into()], VaultAccess::Deny);
        let c = compile_for_binding(&store, &b).unwrap();
        registry.attach(&store, &b, &c).unwrap();

        let inspected = inspect_agent_file(&claude_md, home, &store.backups_dir()).unwrap();
        assert!(inspected.managed_block.is_some());
        assert!(inspected.user_content.contains("Rust Testing"));

        let diff =
            compute_unified_diff(&inspected.user_content, "## New Rule\n- Use Rust 1.101.\n");
        assert!(diff.changed && diff.added > 0 && diff.removed > 0);

        let (bak, saved_raw) = save_agent_file_safely(
            &claude_md,
            "## New Rule\n- Use Rust 1.101.\n",
            true,
            &store.backups_dir(),
        )
        .unwrap();
        assert!(bak.is_some());
        assert!(saved_raw.contains("<!-- pcontext:start")); // managed block preserved!
        assert!(saved_raw.contains("Use Rust 1.101"));

        let backups = list_file_backups(&claude_md, &store.backups_dir());
        assert!(!backups.is_empty());
        restore_file_backup(&claude_md, &backups[0].filename, &store.backups_dir()).unwrap();
        assert!(fs::read_to_string(&claude_md)
            .unwrap()
            .contains("Rust Testing"));

        // 4. Reverse absorb extracts rules & scrubs secret before queueing in Inbox
        let absorbed = absorb_agent_file(&store, &claude_md, &["coding".into()], false).unwrap();
        assert_eq!(absorbed.candidates_created, 1);
        assert_eq!(absorbed.secrets_scrubbed, 1);
        assert!(!absorbed.candidates[0].body.contains("sk-ant-api03-secret"));

        // 5. External skills radar discovers & safely adopts `~/.gemini/config/skills/my-deploy`
        let ext = scan_external_skills(&store, &registry, home);
        let target = ext.iter().find(|s| s.name == "my-deploy").unwrap();
        assert!(!target.already_in_pcontext);
        let adopt_rep = adopt_external_skills(
            &store,
            &registry,
            home,
            &[(target.source_dir.clone(), vec!["coding".into()])],
        )
        .unwrap();
        assert_eq!(adopt_rep.adopted, vec!["my-deploy"]);
        assert!(store.skills_dir().join("my-deploy/SKILL.md").is_file());
    }
}
