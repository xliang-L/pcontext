# PContext adapter reference

An adapter describes where a tool reads instructions, skills and MCP settings. Use `pcontext scan` to discover files and `pcontext attach <id> --scenes coding --dry-run` to preview destinations before making changes. Detection checks paths only. The host must load its own configuration, and may require a reload or restart.

## Built-in paths

Paths beginning with `~/` use the OS user's home, even when the PContext store is redirected using `--home` or `PCONTEXT_HOME`. The two roots are independent.

| Tool ID | Instructions | Skills | MCP file and entry |
| --- | --- | --- | --- |
| `claude-code` | `~/.claude/CLAUDE.md` | `~/.claude/skills` | `~/.claude.json` → `mcpServers.pcontext` |
| `codex` | `~/.codex/AGENTS.md` | `~/.codex/skills` | `~/.codex/config.toml` → `mcp_servers.pcontext` |
| `antigravity` | `~/.gemini/GEMINI.md` | `~/.gemini/config/skills` | `~/.gemini/config/mcp_config.json` → `mcpServers.pcontext` |
| `dsh` | `~/.dsh/skills/pcontext-core/SKILL.md` | `~/.dsh/skills` | `~/.dsh/cordis.patch.yml` → Cordis insert row `mcp-pcontext` for the stdio client |

[Antigravity's global MCP file](https://antigravity.google/docs/mcp/) lives in `~/.gemini/config/`. When reapplying a previous binding, PContext backs up the old file under `~/.gemini/antigravity/` and removes only an entry matching this profile's launch arguments. Preview the change first. The [global rules](https://antigravity.google/docs/rules/) and [skills](https://antigravity.google/docs/customization-discovery/?tab=cli) use separate paths.

The shared dsh overlay is a YAML **list**. PContext inserts a marked `@deepseek-ai/dsh-mcp-client` plugin row with `serverName: pcontext`, leaving the original list entries, comments and expressions intact. It can migrate an older PContext-only mapping after checking ownership. If the overlay contains unrelated mapping keys or a conflicting server, review the file manually. Use `dsh --profile web --dump-config` or `dsh --profile headless --dump-config` to inspect the composed profile. Avoid sharing this output as it may include other settings. See the [official memory integration guide](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/user/guide/mcp-memory.md) and [Cordis overlay example](https://github.com/deepseek-ai/deepseek-harness/discussions/8202).

Session collection reads matching local JSONL files and detects Zstandard from file contents. It never edits the originals.

| Tool ID | Session sources |
| --- | --- |
| `claude-code` | `~/.claude/{projects,sessions}/**/*.jsonl` |
| `codex` | `~/.codex/{sessions,archived_sessions}/**/*.jsonl` |
| `antigravity` | `~/.gemini/antigravity/brain/**/.system_generated/logs/transcript.jsonl` and `~/.t3/userdata/providers/antigravity/*/antigravity-acp/brain/*/.system_generated/logs/transcript.jsonl` |
| `dsh` | `~/.dsh/sessions/*/*`, including extensionless streams |

By default a sync reads up to 20 changed, readable sessions per source. Damaged files and malformed or oversized records produce warnings. Records over 8 MiB are skipped. The reader processes the whole stream and retains recent dialogue when it exceeds 16,384 turns or about 4 MiB of text. The model receives a smaller recent excerpt, in chronological order, up to 600 characters per turn and 14,000 bytes in total. Local filtering is best effort. Use `sync --offline` to keep content on your machine and `--rescan` to revisit unchanged sessions. A binding with `harvest.enabled = false` disables its collection. Unbound detected tools are eligible for manual and configured scheduled scans.

## Optional presets

Add these from **Add Harness** in the console. Confirm the path in the installed host before attaching. Existing custom adapters are kept across upgrades. If you previously saved a preset, compare the stored file under `adapters/` with the current paths. Detach before changing a target path. These presets do not collect sessions.

| Tool | Instructions and skills | MCP |
| --- | --- | --- |
| [Cursor](https://cursor.com/guides/coding-agent-mcp) | Use **Agent Files** to project `AGENTS.md` in each repository. Global user rules stay in Cursor settings. Skills use `~/.cursor/skills`. | `~/.cursor/mcp.json`, `mcpServers.pcontext` |
| Windsurf | `~/.codeium/windsurf/memories/global_rules.md` and `~/.codeium/windsurf/skills` | `~/.codeium/windsurf/mcp_config.json`, `mcpServers.pcontext` |
| [OpenCode](https://opencode.ai/docs/mcp-servers/) | `~/.config/opencode/AGENTS.md` and `~/.config/opencode/skills` | `~/.config/opencode/opencode.json`, `mcp.pcontext` with `type = local` and a command array |
| [Cline](https://docs.cline.bot/getting-started/config) | `~/.cline/rules/pcontext.md` and `~/.cline/skills` | [Shared settings](https://docs.cline.bot/mcp/mcp-overview) at `~/.cline/data/settings/cline_mcp_settings.json`, `mcpServers.pcontext`. When only the [legacy VS Code file](https://github.com/cline/cline/issues/13011) exists, the preset uses it. |
| [GitHub Copilot CLI](https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-custom-instructions) | `~/.copilot/copilot-instructions.md` and `~/.copilot/skills` | [CLI configuration](https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-mcp-servers) at `~/.copilot/mcp-config.json`, `mcpServers.pcontext` with `type = local` and `tools = ["*"]`. The PContext server limits which tools are exposed. |

Cline's legacy VS Code path ends in `Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json`. It is resolved under `~/Library/Application Support` on macOS, `~/.config` on Linux, and `~/AppData/Roaming` on Windows. A different editor, profile or installation directory can require a custom path.

## File ownership and recovery

- Managed Markdown uses a single pair of `pcontext:start` and `pcontext:end` HTML comments. The `pad` attribute records added newlines so detaching can retain the original trailing whitespace. Older fences are recognized. The dsh bundle is entirely managed. Its header identifies it as `managed_by: pcontext`. Change its source scenes instead of editing the generated file.
- A project binding writes only one recognized instruction file under a registered workspace. It has no global MCP or vault permissions and creates no skill links. Preview the diff, especially before committing a shared project file.
- Skill imports copy files by default. Takeover requires a real directory whose basename matches the canonical skill ID. It keeps the source under `runtime/backups/skill-sources/` and replaces it with a link. Inspect same-name installations separately. A library overwrite saves the previous version in `runtime/backups/skills/`. Only import trusted scripts. Copying rejects nested symbolic links and special files.
- The editor and adapter use the same per-file snapshot bucket under `runtime/backups/agent-files-…`. The editor lists the newest 20 and recognizes older built-in instruction snapshots. MCP configuration backups are stored separately under `runtime/backups/<id>`. Anyone with access to these files may see original configuration values.
- PContext parses strict JSON, TOML or YAML before writing. TOML editing retains surrounding comments. JSON and YAML may be reformatted and YAML comments may be lost. Invalid syntax, ambiguous managed markers or a server entry owned by another command or profile block replacement. Unrelated entries stay in place. Review the plan when changing a tool or profile.
- MCP uses an absolute executable path and `--home <store> mcp --binding <id>`. The desktop application implements the same stdio entry point. Run `pcontext mcp test --binding <id>` to inspect the on-disk configuration and exercise the installed CLI. After moving or upgrading an executable, reapply from its permanent location.
- A CLI-managed link or a successful stdio test cannot verify whether a third-party client loaded a file. In the client, check for `pcontext_scenes`, verify the returned scope and try `pcontext_search` with a known example. Vault requests require an active PContext service, a matching item policy and approval.

## Custom adapter example

Create `~/.pcontext/adapters/my-harness.toml` in the selected hub. Omit sections the tool does not support. The optional harvest section grants access to session files matched by its globs. Use a unique ID and distinct destinations.

```toml
id = "my-harness"
display_name = "My Harness"
detect_paths = ["~/.myharness"]

[instructions]
path = "~/.myharness/AGENTS.md"
mode = "managed-fence"

[skills]
dir = "~/.myharness/skills"

[mcp]
path = "~/.myharness/config.json"
format = "json"
key_path = "mcpServers.pcontext"
include_transport_field = false

[harvest]
globs = ["~/.myharness/sessions/**/*.jsonl"]
format = "jsonl"
```

Preview with `pcontext attach my-harness --scenes core,coding --dry-run`. The generic server format uses a string `command` and an `args` array. OpenCode and Copilot CLI use dedicated renderers under their preset IDs.
