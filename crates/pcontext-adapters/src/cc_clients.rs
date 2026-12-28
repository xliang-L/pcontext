//! User-scoped clients with separate roots for editions that can coexist.
use std::path::Path;

#[cfg(test)]
use crate::surgical::expand_home;
use crate::types::{
    AdapterSpec, ConfigFormat, InstructionMode, InstructionsSpec, McpConfigSpec, SkillsSpec,
};

pub(crate) fn specs(home: &Path) -> Vec<AdapterSpec> {
    // CodeBuddy loads exactly one file. Creating .mcp.json unconditionally
    // would hide the user's servers in an older installation.
    let codebuddy_mcp = crate::builtins::select_mcp_path("codebuddy", home);
    let mut codebuddy = client(
        "codebuddy",
        "CodeBuddy",
        "~/.codebuddy",
        Some("CODEBUDDY.md"),
    );
    codebuddy.detect_paths.push(codebuddy_mcp.into());
    codebuddy.mcp = Some(json_mcp(codebuddy_mcp, "mcpServers.pcontext"));

    let mut zcode = client("zcode", "ZCode", "~/.zcode", Some("AGENTS.md"));
    zcode.mcp = Some(json_mcp("~/.zcode/cli/config.json", "mcp.servers.pcontext"));

    let qoder = |id: &str, name: &str, root: &str| {
        let mut spec = client(id, name, root, Some("AGENTS.md"));
        spec.mcp = Some(json_mcp(
            &format!("{root}/settings.json"),
            "mcpServers.pcontext",
        ));
        spec
    };

    // Step Code keeps config.toml above the agent directory.
    let mut step = client(
        "stepcode",
        "Step Code",
        "~/.stepcode/agent",
        Some("AGENTS.md"),
    );
    step.detect_paths = vec!["~/.stepcode".into()];
    step.mcp = Some(McpConfigSpec {
        path: "~/.stepcode/config.toml".into(),
        format: ConfigFormat::Toml,
        key_path: "mcp_servers.pcontext".into(),
        include_transport_field: false,
    });

    vec![
        client("kimi", "Kimi Code", "~/.kimi-code", Some("AGENTS.md")),
        // The legacy CLI discovers AGENTS.md only inside the project.
        client("kimi-cli", "Kimi CLI (legacy)", "~/.kimi", None),
        client("mcode", "MiniMax Code", "~/.minimax", Some("AGENTS.md")),
        // WorkBuddy's MEMORY.md belongs to a signed-in account. Project a
        // skill instead of guessing the active user or accessing login data.
        client("workbuddy", "WorkBuddy", "~/.workbuddy", None),
        client("workbuddy-ai", "WorkBuddy AI", "~/.workbuddy-ai", None),
        codebuddy,
        zcode,
        qoder("qoder", "Qoder CLI", "~/.qoder"),
        qoder("qoder-cn", "Qoder CLI (CN)", "~/.qoder-cn"),
        step,
    ]
}

fn json_mcp(path: &str, key_path: &str) -> McpConfigSpec {
    McpConfigSpec {
        path: path.into(),
        format: ConfigFormat::Json,
        key_path: key_path.into(),
        include_transport_field: false,
    }
}

fn client(id: &str, name: &str, root: &str, global_rules: Option<&str>) -> AdapterSpec {
    let dir = format!("{root}/skills");
    let instructions = match global_rules {
        Some(file) => InstructionsSpec {
            path: format!("{root}/{file}"),
            mode: InstructionMode::ManagedFence,
        },
        None => InstructionsSpec {
            path: format!("{dir}/pcontext-core/SKILL.md"),
            mode: InstructionMode::SkillBundle,
        },
    };
    AdapterSpec {
        id: id.into(),
        display_name: name.into(),
        detect_paths: vec![root.into()],
        instructions: Some(instructions),
        skills: Some(SkillsSpec { dir }),
        mcp: Some(json_mcp(&format!("{root}/mcp.json"), "mcpServers.pcontext")),
        harvest: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editions_never_share_targets_even_when_both_are_installed() {
        let home = tempfile::tempdir().unwrap();
        let roots = [
            ("kimi", "~/.kimi-code"),
            ("kimi-cli", "~/.kimi"),
            ("workbuddy", "~/.workbuddy"),
            ("workbuddy-ai", "~/.workbuddy-ai"),
            ("qoder", "~/.qoder"),
            ("qoder-cn", "~/.qoder-cn"),
        ];
        for (_, root) in roots {
            std::fs::create_dir(expand_home(root, home.path())).unwrap();
        }
        let clients = specs(home.path());
        for (id, root) in roots {
            let spec = clients.iter().find(|spec| spec.id == id).unwrap();
            assert_eq!(spec.detect_paths, [root]);
            for path in [
                &spec.instructions.as_ref().unwrap().path,
                &spec.skills.as_ref().unwrap().dir,
                &spec.mcp.as_ref().unwrap().path,
            ] {
                assert!(Path::new(path).starts_with(root), "{id}: {path}");
            }
        }
    }

    #[test]
    fn codebuddy_follows_the_host_file_precedence_without_creating_files() {
        let home = tempfile::tempdir().unwrap();
        let selected = || {
            specs(home.path())
                .into_iter()
                .find(|s| s.id == "codebuddy")
                .unwrap()
                .mcp
                .unwrap()
                .path
        };
        assert_eq!(selected(), "~/.codebuddy/.mcp.json");
        assert!(!home.path().join(".codebuddy").exists());
        std::fs::create_dir(home.path().join(".codebuddy")).unwrap();
        for path in [
            "~/.codebuddy.json",
            "~/.codebuddy/mcp.json",
            "~/.codebuddy/.mcp.json",
        ] {
            std::fs::write(expand_home(path, home.path()), "{}").unwrap();
            assert_eq!(selected(), path);
        }
    }
}
