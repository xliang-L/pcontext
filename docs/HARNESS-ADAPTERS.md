# Harness Adapters Specification

This document defines how **PContext** attaches to, projects context into, harvests sessions from, and cleanly detaches from each supported AI harness.

## Design Invariants (Applied to Every Adapter)

1. **Backup Before Mutate**: Before modifying any external harness config file, PContext writes a timestamped backup into `~/.pcontext/runtime/backups/<harness>/`.
2. **Surgical Edits Only**: Never overwrite a user's existing rules, skills, or MCP entries.
   - Markdown instruction files use explicit managed fences:
     ```markdown
     <!-- pcontext:start binding="claude-code" scenes="core,coding" -->
     ... generated compact summary ...
     <!-- pcontext:end -->
     ```
   - JSON files are merged preserving unknown keys.
   - TOML files are edited with `toml_edit` to preserve comments and formatting.
   - YAML patch files merge only the `pcontext` entry under `mcp.servers` (or a dedicated overlay block).
3. **Collision-Safe Skill Projection**: Skills belonging to mounted scenes are projected via symlinks tagged with a `.pcontext-managed` marker (or tracked in `runtime/index.sqlite`). User-authored skills with the same name are never overwritten without `--force`.
4. **Clean Rollback (`pcontext detach <harness>`)**: Removes only the managed fence block, managed skill symlinks, and the `pcontext` MCP entry — leaving all other user configuration intact.
5. **Read-Only Harvesting**: Session harvesters open harness session files strictly read-only and never modify or lock active harness databases/logs.

---

## Rust Trait Contract (`pcontext-adapters`)

```rust
pub trait HarnessAdapter: Send + Sync {
    fn id(&self) -> &str;
    fn display_name(&self) -> &str;

    /// Detect whether this harness is installed and locate its root config paths.
    fn detect(&self) -> Result<HarnessDetection>;

    /// Compute a dry-run diff before writing anything to disk.
    fn plan_attach(&self, binding: &HarnessBinding, compiled: &CompiledContext) -> Result<AttachPlan>;

    /// Apply static projection, skill links, and scoped MCP registration.
    fn attach(&self, plan: &AttachPlan) -> Result<AttachReport>;

    /// Cleanly remove all PContext-managed artifacts for this harness.
    fn detach(&self, binding: &HarnessBinding) -> Result<DetachReport>;

    /// Incrementally yield new normalized session turns since the last checkpoint.
    fn harvest(&self, cursor: &HarvestCursor) -> Result<HarvestBatch>;
}
```

---

## Tier-1 Built-In Harnesses

### 1. Claude Code (`claude-code`)

| Capability | Target Path / Mechanism | Notes |
| :--- | :--- | :--- |
| **Detection** | `~/.claude/` | Checks directory presence and `claude` binary on PATH. |
| **Static Instructions** | `~/.claude/CLAUDE.md` (global) or `<repo>/CLAUDE.md` (optional workspace scope) | Managed `<!-- pcontext:start --> ... <!-- pcontext:end -->` block. |
| **Skills Projection** | `~/.claude/skills/<skill-name>` | Symlinks to canonical `~/.pcontext/skills/<skill-name>` filtered by mounted scenes. |
| **MCP Registration** | `~/.claude.json` (`mcpServers.pcontext`) or `~/.claude/settings.json` | Registers `pcontext mcp --binding claude-code` (stdio) or daemon HTTP endpoint. Surgical JSON merge. |
| **Session Harvesting** | `~/.claude/projects/**/*.jsonl` & `~/.claude/sessions/` | Line-by-line JSONL incremental reader with byte-offset checkpointing. |

---

### 2. Codex (`codex`)

| Capability | Target Path / Mechanism | Notes |
| :--- | :--- | :--- |
| **Detection** | `~/.codex/` | Checks `~/.codex/config.toml` and `codex` binary. |
| **Static Instructions** | `~/.codex/AGENTS.md` | Managed `<!-- pcontext:start --> ... <!-- pcontext:end -->` block. |
| **Skills Projection** | `~/.codex/skills/<skill-name>` (and optional shared `~/.agents/skills/`) | Scene-filtered symlinks with ownership tracking. |
| **MCP Registration** | `~/.codex/config.toml` (`[mcp_servers.pcontext]`) | Comment-preserving surgical edit via `toml_edit`. |
| **Session Harvesting** | `~/.codex/sessions/**/*.jsonl` & `~/.codex/archived_sessions/` | Incremental JSONL reader; skips `.lock` and SQLite runtime WAL files. |

---

### 3. Antigravity (`antigravity`)

| Capability | Target Path / Mechanism | Notes |
| :--- | :--- | :--- |
| **Detection** | `~/.gemini/` (and optional Antigravity app/provider data roots) | Supports custom `brain_roots` in `bindings/antigravity.toml` (e.g., standalone Antigravity or T3 Code Antigravity provider userdata). |
| **Static Instructions** | `~/.gemini/GEMINI.md` / configured rules path | Managed `<!-- pcontext:start --> ... <!-- pcontext:end -->` block. |
| **Skills Projection** | `~/.gemini/config/skills/<skill-name>` | Scene-filtered symlinks to canonical PContext skills. |
| **MCP Registration** | `~/.gemini/antigravity/mcp_config.json` (or user-configured MCP path) | Surgical JSON merge registering scoped `pcontext` MCP server. |
| **Session Harvesting** | Configured `brain/<conversation-id>/.system_generated/logs/transcript.jsonl` | Compact transcript JSONL reader with incremental line cursor. |

---

### 4. DeepSeek Harness (`dsh`)

| Capability | Target Path / Mechanism | Notes |
| :--- | :--- | :--- |
| **Detection** | `~/.dsh/` | Checks `~/.dsh/profiles/`, `~/.dsh/cordis.patch.yml`, and `dsh` binary. |
| **Static Instructions** | Profile instruction overlay or `~/.dsh/skills/pcontext-core/SKILL.md` + profile patch | Respects DSH's Cordis plugin-first & profile overlay architecture (`~/.dsh/profiles/<profile>/`). |
| **Skills Projection** | `~/.dsh/skills/<skill-name>` (and shared `~/.agents/skills/` when enabled) | Auto-discovered by DSH's built-in filesystem skill provider (`dsh-skill`). |
| **MCP Registration** | `~/.dsh/cordis.patch.yml` or `~/.dsh/profiles/<profile>/cordis.patch.yml` | Surgical YAML merge under `mcp.servers.pcontext` (`transport: stdio` or `streamable-http` to `127.0.0.1:4720/mcp`). |
| **Session Harvesting** | `~/.dsh/sessions/*/*` | Native Rust `zstd` streaming decoder over DSH's append-only compressed JSONL trajectory logs. |

---

## Onboarding Any New Harness (`adapter.toml`)

When a brand-new AI harness is released, users do not need to wait for a Rust code release. Drop a declarative file into `~/.pcontext/adapters/<harness-id>.toml`:

```toml
id = "my-new-harness"
display_name = "My New Harness"
detect_paths = ["~/.myharness"]

[instructions]
path = "~/.myharness/AGENTS.md"
mode = "managed-fence"

[skills]
dir = "~/.myharness/skills"
mode = "symlink"

[mcp]
path = "~/.myharness/config.json"
format = "json"
key_path = "mcpServers.pcontext"
transport = "stdio"

[harvest]
globs = ["~/.myharness/sessions/**/*.jsonl"]
compression = "none" # none | zstd | gzip
format = "jsonl"
```

Run `pcontext attach my-new-harness --scenes core,coding` and the new harness immediately receives your selected scenes, skills, and scoped MCP server.
