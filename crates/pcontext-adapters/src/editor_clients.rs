//! Local profiles for editors and coding clients. Keep each target private to one
//! adapter: shared search paths such as ~/.agents/skills cannot represent distinct
//! scene selections and detaching one tool would unlink another tool's skills.
use crate::surgical::expand_home;
use crate::types::{
    AdapterSpec, ConfigFormat, InstructionMode, InstructionsSpec, McpConfigSpec, SkillsSpec,
};
use std::path::Path;

const MCP: &str = "mcpServers.pcontext";

fn profile(
    id: &str,
    name: &str,
    root: &str,
    rules: Option<&str>,
    skills: Option<&str>,
    mcp: Option<(&str, &str)>,
) -> AdapterSpec {
    let path = |file: &str| {
        if file.starts_with("~/") {
            file.to_owned()
        } else {
            format!("{root}/{file}")
        }
    };
    AdapterSpec {
        id: id.into(),
        display_name: name.into(),
        detect_paths: vec![root.into()],
        instructions: rules.map(|file| InstructionsSpec {
            path: path(file),
            mode: if file.ends_with("/SKILL.md") {
                InstructionMode::SkillBundle
            } else {
                InstructionMode::ManagedFence
            },
        }),
        skills: skills.map(|dir| SkillsSpec { dir: path(dir) }),
        mcp: mcp.map(|(file, key)| McpConfigSpec {
            path: path(file),
            format: match Path::new(file).extension().and_then(|s| s.to_str()) {
                Some("yaml") => ConfigFormat::Yaml,
                Some("toml") => ConfigFormat::Toml,
                _ => ConfigFormat::Json,
            },
            key_path: key.into(),
            include_transport_field: false,
        }),
        harvest: None,
    }
}

// Editors in their default local profile. Remote containers, portable builds
// and non-default profile directories need an explicit custom path.
fn user_dir(editor: &str) -> String {
    let config = if cfg!(target_os = "macos") {
        "~/Library/Application Support"
    } else if cfg!(windows) {
        "~/AppData/Roaming"
    } else {
        "~/.config"
    };
    format!("{config}/{editor}/User")
}

pub(crate) fn specs(home: &Path) -> Vec<AdapterSpec> {
    let zed = if cfg!(windows) {
        "~/AppData/Roaming/Zed"
    } else {
        "~/.config/zed"
    };
    let devin = if cfg!(windows) {
        "~/AppData/Roaming/devin"
    } else {
        "~/.config/devin"
    };
    let goose = if cfg!(windows) {
        "~/AppData/Roaming/Block/goose/config"
    } else {
        "~/.config/goose"
    };
    let code = user_dir("Code");
    let roo = format!("{code}/globalStorage/rooveterinaryinc.roo-cline/settings/mcp_settings.json");
    let exists = |path: &str| expand_home(path, home).is_file();
    let kilo = crate::builtins::select_mcp_path("kilo", home);
    let codearts = crate::builtins::select_mcp_path("codearts", home);
    let agents = Some("AGENTS.md");
    let skills = Some("skills");
    let rules = Some("rules/pcontext.md");
    let mut result = vec![
        // Editor-managed Local mode uses "servers". Newer Copilot sessions
        // read the separate "copilot" profile, shared with Copilot CLI.
        profile(
            "vscode",
            "VS Code (Local MCP)",
            &code,
            None,
            None,
            Some(("mcp.json", "servers.pcontext")),
        ),
        profile(
            "vscode-insiders",
            "VS Code Insiders (Local MCP)",
            &user_dir("Code - Insiders"),
            None,
            None,
            Some(("mcp.json", "servers.pcontext")),
        ),
        profile(
            "zed",
            "Zed",
            zed,
            agents,
            None,
            Some(("settings.json", "context_servers.pcontext")),
        ),
        profile(
            "roo",
            "Roo Code",
            "~/.roo",
            rules,
            skills,
            Some((&roo, MCP)),
        ),
        profile(
            "kilo",
            "Kilo Code",
            "~/.config/kilo",
            agents,
            Some("~/.kilo/skills"),
            Some((kilo, "mcp.pcontext")),
        ),
        profile(
            "kiro",
            "Kiro",
            "~/.kiro",
            Some("steering/AGENTS.md"),
            skills,
            Some(("settings/mcp.json", MCP)),
        ),
        profile(
            "qwen-code",
            "Qwen Code",
            "~/.qwen",
            Some("QWEN.md"),
            skills,
            Some(("settings.json", MCP)),
        ),
        profile(
            "augment",
            "Augment Code (Auggie)",
            "~/.augment",
            rules,
            skills,
            Some(("settings.json", MCP)),
        ),
        profile(
            "goose",
            "Goose",
            goose,
            Some(".goosehints"),
            skills,
            Some(("config.yaml", "extensions.pcontext")),
        ),
        profile(
            "continue",
            "Continue",
            "~/.continue",
            rules,
            skills,
            Some(("mcpServers/pcontext.json", MCP)),
        ),
        profile(
            "droid",
            "Factory Droid",
            "~/.factory",
            agents,
            skills,
            Some(("mcp.json", MCP)),
        ),
        profile(
            "amp",
            "Amp",
            "~/.config/amp",
            agents,
            skills,
            Some(("settings.json", "amp.mcpServers.pcontext")),
        ),
        profile(
            "junie",
            "JetBrains Junie",
            "~/.junie",
            agents,
            skills,
            Some(("mcp/mcp.json", MCP)),
        ),
        profile(
            "jetbrains-air",
            "JetBrains Air (shared MCP)",
            "~/.jetbrains/mcp",
            None,
            None,
            Some(("mcp.json", MCP)),
        ),
        profile(
            "amazon-q",
            "Amazon Q Developer (IDE)",
            "~/.aws/amazonq",
            None,
            None,
            Some(("default.json", MCP)),
        ),
        profile(
            "lmstudio",
            "LM Studio",
            "~/.lmstudio",
            None,
            None,
            Some(("mcp.json", MCP)),
        ),
        profile(
            "warp",
            "Warp",
            "~/.warp",
            None,
            skills,
            Some((".mcp.json", MCP)),
        ),
        profile(
            "crush",
            "Crush",
            "~/.config/crush",
            Some("CRUSH.md"),
            skills,
            Some(("crush.json", "mcp.pcontext")),
        ),
        // Vibe stores servers as an array of TOML tables, not a keyed map.
        profile(
            "mistral-vibe",
            "Mistral Vibe",
            "~/.vibe",
            agents,
            skills,
            Some(("config.toml", crate::vibe::KEY)),
        ),
        profile(
            "deepagents",
            "Deep Agents Code",
            "~/.deepagents",
            Some("agent/AGENTS.md"),
            Some("agent/skills"),
            Some((".mcp.json", MCP)),
        ),
        profile(
            "devin",
            "Devin CLI",
            devin,
            agents,
            skills,
            Some(("mcp_config.json", MCP)),
        ),
        profile(
            "cortex",
            "Snowflake Cortex Code",
            "~/.snowflake/cortex",
            agents,
            skills,
            Some(("mcp.json", MCP)),
        ),
        profile(
            "bob",
            "IBM Bob",
            "~/.bob",
            rules,
            skills,
            Some(("settings/mcp.json", MCP)),
        ),
        profile(
            "codearts",
            "Huawei CodeArts",
            "~/.codeartsdoer",
            agents,
            skills,
            Some((codearts, "mcp.pcontext")),
        ),
        profile(
            "lingma",
            "Tongyi Lingma",
            "~/.lingma",
            Some("skills/pcontext-core/SKILL.md"),
            skills,
            None,
        ),
    ];
    for spec in &mut result {
        match spec.id.as_str() {
            "roo" => spec.detect_paths.push(roo.clone()),
            "kilo" => spec.detect_paths.push("~/.kilo".into()),
            _ => {}
        }
    }

    // TRAE manages its own global MCP file. Only select an existing IDE file,
    // since the Work / SOLO apps can use different locations on the same host.
    for (id, name, root, editor) in [
        ("trae", "TRAE", "~/.trae", "Trae"),
        ("trae-cn", "TRAE CN", "~/.trae-cn", "Trae CN"),
    ] {
        let dir = user_dir(editor);
        let config = format!("{dir}/mcp.json");
        let mut spec = profile(
            id,
            name,
            root,
            Some("user_rules/pcontext.md"),
            skills,
            exists(&config).then_some((config.as_str(), MCP)),
        );
        spec.detect_paths.push(dir);
        result.push(spec);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashSet, fs};

    fn get(home: &Path, id: &str) -> AdapterSpec {
        specs(home).into_iter().find(|s| s.id == id).unwrap()
    }

    #[test]
    fn editor_profiles_do_not_compete_for_global_targets() {
        let home = tempfile::tempdir().unwrap();
        let mut paths = HashSet::new();
        for spec in specs(home.path()) {
            for path in [
                spec.instructions.map(|s| s.path),
                spec.skills.map(|s| s.dir),
                spec.mcp.map(|s| s.path),
            ]
            .into_iter()
            .flatten()
            {
                assert!(
                    path.starts_with("~/") && !path.starts_with("~/.agents/"),
                    "{path}"
                );
                assert!(paths.insert(path.clone()), "shared target {path}");
            }
        }
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    }

    #[test]
    fn local_server_launchers_follow_each_host_schema_and_detach_cleanly() {
        use pcontext_core::{compile_for_binding, HarnessBinding, PContextStore, VaultAccess};
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let store = PContextStore::new(home.join("PContext home"));
        store.init().unwrap();
        let exe = "/path with spaces/pcontext";
        let registry = crate::AdapterRegistry::load(&store, home.into(), exe.into()).unwrap();
        for id in [
            "vscode",
            "vscode-insiders",
            "amp",
            "zed",
            "kilo",
            "codearts",
            "goose",
            "crush",
            "droid",
            "cortex",
        ] {
            let config = registry.get(id).unwrap().mcp.as_ref().unwrap();
            let path = expand_home(&config.path, home);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let original = if id == "goose" {
                "extensions:\n  other:\n    enabled: true\n"
            } else {
                r#"{"other": true}"#
            };
            fs::write(&path, original).unwrap();
            let mut binding = HarnessBinding::new(id, vec!["core".into()], VaultAccess::Deny);
            registry.constrain_binding(&mut binding).unwrap();
            let compiled = compile_for_binding(&store, &binding).unwrap();
            registry
                .attach_and_save(&store, &mut binding, &compiled)
                .unwrap();
            let updated = fs::read_to_string(&path).unwrap();
            let value: serde_json::Value = if id == "goose" {
                serde_yaml::from_str(&updated).unwrap()
            } else {
                serde_json::from_str(&updated).unwrap()
            };
            let key = match id {
                "vscode" | "vscode-insiders" => "servers",
                "amp" => "amp.mcpServers",
                "zed" => "context_servers",
                "kilo" | "codearts" | "crush" => "mcp",
                "goose" => "extensions",
                _ => "mcpServers",
            };
            let entry = &value[key]["pcontext"];
            let args = serde_json::json!(["--home", store.root(), "mcp", "--binding", id]);
            if matches!(id, "kilo" | "codearts") {
                assert_eq!(entry["type"], "local");
                assert_eq!(entry["command"][0], exe);
                assert_eq!(
                    &entry["command"].as_array().unwrap()[1..],
                    &args.as_array().unwrap()[..]
                );
            } else {
                if !matches!(id, "amp" | "zed") {
                    assert_eq!(entry["type"], "stdio", "{id}");
                }
                assert_eq!(entry[if id == "goose" { "cmd" } else { "command" }], exe);
                assert_eq!(entry["args"], args);
            }
            let report = registry.detach_and_forget(&store, id).unwrap();
            assert!(report.mcp_removed, "{id}");
            let restored = fs::read_to_string(path).unwrap();
            assert!(
                restored.contains("other") && !restored.contains("pcontext"),
                "{id}"
            );
        }
    }

    #[test]
    fn vibe_keeps_existing_tables_when_adding_and_removing_its_server() {
        use pcontext_core::{compile_for_binding, HarnessBinding, PContextStore, VaultAccess};
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let store = PContextStore::new(home.join(".pcontext"));
        store.init().unwrap();
        let registry =
            crate::AdapterRegistry::load(&store, home.into(), "pcontext".into()).unwrap();
        let path = home.join(".vibe/config.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original =
            "# preserve\n[[mcp_servers]]\nname = 'other'\ntransport = 'stdio'\ncommand = 'tool'\n";
        fs::write(&path, original).unwrap();
        let mut b = HarnessBinding::new("mistral-vibe", vec!["core".into()], VaultAccess::Deny);
        let compiled = compile_for_binding(&store, &b).unwrap();
        registry.attach_and_save(&store, &mut b, &compiled).unwrap();
        let actual = fs::read_to_string(&path).unwrap();
        let config: toml::Value = toml::from_str(&actual).unwrap();
        let tables = config["mcp_servers"].as_array().unwrap();
        assert_eq!(tables.len(), 2);
        assert_eq!(tables[1]["name"].as_str(), Some("pcontext"));
        assert_eq!(tables[1]["transport"].as_str(), Some("stdio"));
        assert_eq!(tables[1]["args"][4].as_str(), Some("mistral-vibe"));
        assert!(
            registry
                .detach_and_forget(&store, "mistral-vibe")
                .unwrap()
                .mcp_removed
        );
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }

    #[test]
    fn editor_settings_respect_the_given_home_and_existing_files() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let seed = |path: &str| {
            let path = expand_home(path, home);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "{}").unwrap();
        };
        for (id, json) in [
            ("kilo", "~/.config/kilo/kilo.json"),
            ("codearts", "~/.codeartsdoer/codearts_cli.json"),
        ] {
            let jsonc = format!("{json}c");
            assert_eq!(get(home, id).mcp.unwrap().path, jsonc);
            seed(json);
            assert_eq!(get(home, id).mcp.unwrap().path, json);
            seed(&jsonc);
            assert_eq!(get(home, id).mcp.unwrap().path, jsonc);
        }
        let trae_cn = format!("{}/mcp.json", user_dir("Trae CN"));
        assert!(get(home, "trae-cn").mcp.is_none());
        seed(&trae_cn);
        assert_eq!(get(home, "trae-cn").mcp.unwrap().path, trae_cn);
        assert!(get(home, "trae").mcp.is_none());
        assert_eq!(
            get(home, "vscode-insiders").mcp.unwrap().path,
            format!("{}/mcp.json", user_dir("Code - Insiders"))
        );
        assert_eq!(
            get(home, "amp").mcp.unwrap().key_segments(),
            ["amp.mcpServers", "pcontext"]
        );
    }
}
