pub mod builtins;
pub mod error;
pub mod registry;
pub mod surgical;
pub mod types;

pub use error::{AdapterError, Result};
pub use registry::AdapterRegistry;
pub use types::{
    AdapterSource, AdapterSpec, AttachPlan, AttachReport, ConfigFormat, DetachReport,
    HarnessDetection, InstructionMode, PlannedAction,
};

#[cfg(test)]
mod tests {
    use std::fs;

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
        fs::write(home.join(".dsh/cordis.patch.yml"), "profile: web\n").unwrap();

        let registry =
            AdapterRegistry::load(&store, home.to_path_buf(), "/usr/local/bin/pcontext".into())
                .unwrap();

        // Verify detection finds all 4 harnesses
        let detected = registry.detect_all();
        assert_eq!(detected.len(), 4);
        assert!(detected.iter().all(|d| d.installed));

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
        assert!(home.join(".gemini/antigravity/mcp_config.json").is_file());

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
}
