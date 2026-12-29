# PContext adapter reference

An adapter describes where a tool reads instructions, skills and MCP settings. Use `pcontext scan` to discover files and `pcontext attach <id> --scenes coding --dry-run` to preview destinations before making changes. Detection checks paths only. The host must load its own configuration, and may require a reload or restart.

## Optional task events

Only `codex` and `claude-code` support this integration. It is disabled by default. The host starts the CLI or desktop executable with its absolute path and the attached library. The handler reads one JSON event from stdin, returns at most one `additionalContext` result and never grants permission or rewrites tool input.

| Host | Standard user file | Before the task | Additional events with workflow consent |
| --- | --- | --- | --- |
| [Codex](https://developers.openai.com/codex/hooks/) | `~/.codex/hooks.json` | `UserPromptSubmit` and `PreToolUse` for Bash and apply_patch | Bash `PostToolUse` and `Stop` |
| [Claude Code](https://code.claude.com/docs/en/hooks) | `~/.claude/settings.json` | `UserPromptSubmit` and `PreToolUse` for Bash, Edit, Write and NotebookEdit | Bash `PostToolUse`, `PostToolUseFailure` and `Stop` |

Both use `SessionStart` with the `compact` matcher to reset delivery history. After saving, restart the client and review user hooks in Codex with `/hooks`. New, moved and modified handlers can require fresh trust. A custom CLI home can read a different file. The adapter targets the paths above. Review the dry run before applying it.

Hook settings must be valid JSON. The adapter owns only an exact handler for the recorded executable and library. It preserves other handlers, refuses malformed settings and reports hand-edited managed groups. The dry run lists file updates. Turning off recall also disables workflow collection. See [task-aware recall](GUIDE.md#task-aware-recall) for usage, scope and retention.

## Built-in paths

Paths beginning with `~/` use the OS user's home, even when the PContext store is redirected using `--home` or `PCONTEXT_HOME`. The two roots are independent.

| Tool ID | Instructions | Skills | MCP file and entry |
| --- | --- | --- | --- |
| `claude-code` | `~/.claude/CLAUDE.md` | `~/.claude/skills` | `~/.claude.json` → `mcpServers.pcontext` |
| `codex` | `~/.codex/AGENTS.md` | `~/.codex/skills` | `~/.codex/config.toml` → `mcp_servers.pcontext` |
| `antigravity` | `~/.gemini/config/AGENTS.md` | `~/.gemini/config/skills` | `~/.gemini/config/mcp_config.json` → `mcpServers.pcontext` |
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

Manual sync snapshots the selected source's eligible files in reverse modification order and processes them in batches of 20, opening one transcript at a time. Set `--max-sessions` for a smaller sample. Completed windows save the eligible user message count and a rolling fingerprint alongside the file metadata. Appends resume after the verified prefix. An edit or rewind invalidates the prefix for that file. Older file-only cursors are revisited once on full backfill. `--rescan` revisits unchanged sessions. `--dry-run` still calls the model but never advances these checkpoints.

Damaged files and malformed or oversized records produce warnings. Records over 8 MiB are skipped. The reader retains the most recent 16,384 turns or about 4 MiB of text, whichever limit is reached first. Session sync excludes assistant turns before applying these limits. Each model window contains at most 80 whole eligible user messages within 14,000 bytes, including up to four short turns of lookahead to check for corrections. A single message too large for any window cuts off earlier unprocessed text to avoid missing a withdrawal. Secret filtering is best effort. See [model setup and review](GUIDE.md#distill-with-a-model).

A binding with `harvest.enabled = false` disables its collection. Automatic discovery includes the four original tools and custom sources as before. New presets require a binding for default or scheduled collection. Selecting sources in the console or passing `--from` explicitly can include unbound presets. A connected tool accepts only one source. `sync --offline` requires a configured loopback model.

## Optional presets

Search all 53 entries by name or ID in **Tools**, including tools with no local files. Select scenes and preview before applying. **Add Tool** is for custom paths. A saved adapter takes priority over the bundled preset. Detach before changing paths. A non-default profile, container, remote host or editor can have different paths.

在「工具与挂载」中搜索名称或 ID，未安装的工具也能预览。选好场景后确认应用，重启目标工具或打开新会话。命令行可用 `pcontext doctor` 查看完整目录和各项能力。下表中 `bundle` 表示按需加载的上下文技能包，`—` 表示没有配置该项。工具识别只检查文件路径，不代表客户端已经读取配置。

```bash
pcontext doctor
pcontext attach kimi --scenes coding --dry-run
pcontext attach kimi --scenes coding
pcontext mcp test --binding kimi
pcontext detach kimi
```

### CC Switch coverage

The catalog covers all 20 application types in the [CC Switch application list](https://github.com/farion1231/cc-switch/blob/ce808d425fad3a4bc1fecab286e06749cb2ff9c8/src-tauri/src/app_config.rs#L599-L620). PContext delivers personal context. It leaves provider switching, model credentials and proxy settings with the host. The four built-ins above plus the 16 primary entries below make up this set. Regional and legacy variants have their own IDs. See also the upstream [prompt paths](https://github.com/farion1231/cc-switch/blob/ce808d425fad3a4bc1fecab286e06749cb2ff9c8/src-tauri/src/prompt_files.rs), [skill roots](https://github.com/farion1231/cc-switch/blob/ce808d425fad3a4bc1fecab286e06749cb2ff9c8/src-tauri/src/services/skill.rs) and [MCP formats](https://github.com/farion1231/cc-switch/tree/ce808d425fad3a4bc1fecab286e06749cb2ff9c8/src-tauri/src/mcp).

Paths are relative to the listed root unless they start with `~/` or `D/`. **D** means `~/Library/Application Support` on macOS, `~/AppData/Roaming` on Windows and `~/.config` on Linux. **✓** in the Skills column means `skills/`. A **bundle** lives in `skills/pcontext-core/SKILL.md`. The default MCP key is `mcpServers.pcontext`. For other maps the table gives the parent key.

| Tool and ID | Root | Instructions | Skills | MCP |
| --- | --- | --- | --- | --- |
| [Claude Desktop](https://modelcontextprotocol.io/docs/develop/build-server) `claude-desktop` | `D/Claude` | — | — | `claude_desktop_config.json` |
| [Gemini CLI](https://geminicli.com/docs/tools/mcp-server/) `gemini` | `~/.gemini` | `GEMINI.md` | ✓ | `settings.json` |
| Grok Build CLI `grokbuild` | `~/.grok` | `AGENTS.md` | ✓ | `config.toml` → `mcp_servers` |
| [OpenCode](https://opencode.ai/docs/mcp-servers/) `opencode` | `~/.config/opencode` | `AGENTS.md` | ✓ | `opencode.jsonc` if present, otherwise `opencode.json` → `mcp` |
| [OpenClaw](https://docs.openclaw.ai/tools/mcp) `openclaw` | `~/.openclaw` | `workspace/AGENTS.md` | ✓ | `openclaw.json` → `mcp.servers` |
| Hermes Agent `hermes` | `~/.hermes` | `SOUL.md` | ✓ | `config.yaml` → `mcp_servers` |
| [Pi](https://pi.dev/docs/mcp) `pi` | `~/.pi/agent` | `AGENTS.md` | ✓ | `mcp.json` (native MCP) |
| MiniMax Code `mcode` | `~/.minimax` | `AGENTS.md` (32 KiB max) | ✓ | `mcp.json` |
| [Kimi Code](https://moonshotai.github.io/kimi-code/en/customization/mcp) `kimi` | `~/.kimi-code` | `AGENTS.md` | ✓ | `mcp.json` |
| Oh My Pi `omp` | `~/.omp/agent` | `AGENTS.md` | ✓ | `mcp.json` |
| [GitHub Copilot CLI](https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-mcp-servers) `copilot` | `~/.copilot` | `copilot-instructions.md` | ✓ | `mcp-config.json`, local server with `tools = ["*"]` scoped by the binding |
| WorkBuddy `workbuddy` | `~/.workbuddy` | bundle | ✓ | `mcp.json` |
| [CodeBuddy CLI](https://www.codebuddy.ai/docs/cli/mcp) `codebuddy` | `~/.codebuddy` | `CODEBUDDY.md` | ✓ | first existing `.mcp.json`, `mcp.json`, `~/.codebuddy.json`. Defaults to `.mcp.json` |
| ZCode `zcode` | `~/.zcode` | `AGENTS.md` | ✓ | `cli/config.json` → `mcp.servers` |
| [Qoder CLI](https://docs.qoder.com/cli/mcp-reference) `qoder` | `~/.qoder` | `AGENTS.md` | ✓ | `settings.json` |
| Step Code `stepcode` | `~/.stepcode` | `agent/AGENTS.md` | `agent/skills` | `config.toml` → `mcp_servers` |

- [Kimi CLI (legacy)](https://moonshotai.github.io/kimi-cli/en/customization/mcp.html) `kimi-cli` uses `~/.kimi` with a bundle, skills and `mcp.json`. WorkBuddy AI `workbuddy-ai` uses `~/.workbuddy-ai` and Qoder CN `qoder-cn` uses `~/.qoder-cn`. WorkBuddy account-specific memory files stay untouched. Invoke the context skill when needed.
- [OpenClaw’s default workspace](https://docs.openclaw.ai/concepts/agent-workspace) and shared skills can be visible to multiple agents. Review custom workspaces before attaching. On Windows Hermes uses `~/AppData/Local/hermes`.
- Antigravity can read Gemini CLI's `GEMINI.md` as well as its own file. To keep Gemini's static rules out of that shared location, uncheck **Write instruction file** or use `pcontext attach gemini --scenes coding --instructions false`. Use `--instructions true` to turn writing back on. Reapply the old Antigravity binding first. PContext previews and backs up removal of its old block only when it finds the stored binding, matching launcher and Antigravity marker. User text stays intact.
- A preset with multiple MCP filenames keeps its initial path until detach. After a host upgrade, compare the preview with its active file before resyncing. Changing the adapter ID can change the launcher format.

### More editors and agents

| Tool and ID | Root | Instructions | Skills | MCP |
| --- | --- | --- | --- | --- |
| [Cursor](https://cursor.com/guides/coding-agent-mcp) `cursor` | `~/.cursor` | project `AGENTS.md` via Agent Files | ✓ | `mcp.json` |
| Windsurf `windsurf` | `~/.codeium/windsurf` | `memories/global_rules.md` | ✓ | `mcp_config.json` |
| [Cline](https://docs.cline.bot/mcp/mcp-overview) `cline` | `~/.cline` | `rules/pcontext.md` | ✓ | `data/settings/cline_mcp_settings.json` or existing legacy VS Code file |
| [VS Code](https://code.visualstudio.com/docs/agents/reference/mcp-configuration) `vscode`, `vscode-insiders` | `D/Code/User` or `D/Code - Insiders/User` | — | — | `mcp.json` → `servers` in Local mode. For Copilot CLI configuration use `copilot` |
| [Zed](https://zed.dev/docs/ai/instructions) `zed` | `~/.config/zed` (Windows `D/Zed`) | `AGENTS.md` | — | `settings.json` → `context_servers` |
| [Roo Code](https://docs.roocode.com/features/mcp/using-mcp-in-roo) `roo` | `~/.roo` | `rules/pcontext.md` | ✓ | `D/Code/User/globalStorage/rooveterinaryinc.roo-cline/settings/mcp_settings.json` |
| [Kilo Code](https://kilo.ai/docs/automate/mcp/using-in-cli) `kilo` | `~/.config/kilo` | `AGENTS.md` | `~/.kilo/skills` | `kilo.jsonc` or existing `kilo.json` → `mcp` |
| [Kiro](https://kiro.dev/docs/cli/chat/configuration/) `kiro` | `~/.kiro` | `steering/AGENTS.md` | ✓ | `settings/mcp.json` |
| [Qwen Code](https://qwenlm.github.io/qwen-code-docs/en/users/features/mcp/) `qwen-code` | `~/.qwen` | `QWEN.md` | ✓ | `settings.json` |
| [TRAE](https://docs.trae.cn/ide_add-mcp-servers) `trae`, `trae-cn` | `~/.trae` or `~/.trae-cn` | `user_rules/pcontext.md` | ✓ | only an existing `D/Trae/User/mcp.json` or `D/Trae CN/User/mcp.json` |
| [Augment Code](https://docs.augmentcode.com/cli/integrations) `augment` | `~/.augment` | `rules/pcontext.md` | ✓ | `settings.json` |
| [Goose](https://goose-docs.ai/docs/guides/config-files/) `goose` | `~/.config/goose` (Windows `D/Block/goose/config`) | `.goosehints` | ✓ | `config.yaml` → `extensions`, stdio with `cmd` |
| [Continue](https://github.com/continuedev/continue/blob/main/core/context/mcp/json/loadJsonMcpConfigs.ts) `continue` | `~/.continue` | `rules/pcontext.md` | ✓ | `mcpServers/pcontext.json` |
| [Factory Droid](https://docs.factory.ai/cli/configuration/mcp) `droid` | `~/.factory` | `AGENTS.md` | ✓ | `mcp.json` |
| [Amp](https://ampcode.com/docs/customize/mcp) `amp` | `~/.config/amp` | `AGENTS.md` | ✓ | `settings.json` → literal `"amp.mcpServers"` |
| [JetBrains Junie](https://junie.jetbrains.com/docs/junie-cli-mcp-configuration.html) `junie` | `~/.junie` | `AGENTS.md` | ✓ | `mcp/mcp.json` |
| JetBrains Air `jetbrains-air` | `~/.jetbrains/mcp` | — | — | `mcp.json`, shared JetBrains profile |
| [Amazon Q Developer IDE](https://docs.aws.amazon.com/amazonq/latest/qdeveloper-ug/mcp-ide.html) `amazon-q` | `~/.aws/amazonq` | — | — | `default.json` |
| [LM Studio](https://lmstudio.ai/blog/lmstudio-v0.3.17) `lmstudio` | `~/.lmstudio` | — | — | `mcp.json` |
| [Warp](https://docs.warp.dev/agents/capabilities/mcp/) `warp` | `~/.warp` | — | ✓ | `.mcp.json` |
| [Crush](https://github.com/charmbracelet/crush/blob/main/schema.json) `crush` | `~/.config/crush` | `CRUSH.md` | ✓ | `crush.json` → `mcp` |
| [Mistral Vibe](https://docs.mistral.ai/vibe/code/cli/mcp-servers) `mistral-vibe` | `~/.vibe` | `AGENTS.md` | ✓ | `config.toml` → `[[mcp_servers]]` with `name = "pcontext"` |
| [Deep Agents Code](https://docs.langchain.com/oss/deepagents/code/mcp-tools) `deepagents` | `~/.deepagents` | `agent/AGENTS.md` | `agent/skills` | `.mcp.json` |
| [Devin CLI](https://docs.devin.ai/cli/reference/configuration/global-vs-local) `devin` | `~/.config/devin` (Windows `D/devin`) | `AGENTS.md` | ✓ | `mcp_config.json` |
| [Snowflake Cortex Code](https://docs.snowflake.com/en/user-guide/cortex-code/extensibility) `cortex` | `~/.snowflake/cortex` | `AGENTS.md` | ✓ | `mcp.json` |
| [IBM Bob](https://bob.ibm.com/docs/shell/configuration/mcp/mcp-bobshell) `bob` | `~/.bob` | `rules/pcontext.md` | ✓ | `settings/mcp.json` |
| [Huawei CodeArts](https://support.huaweicloud.com/usermanual-cli/codeartsagent_cli_0035.html) `codearts` | `~/.codeartsdoer` | `AGENTS.md` | ✓ | `codearts_cli.jsonc` or existing `codearts_cli.json` → `mcp` |
| [Tongyi Lingma](https://help.aliyun.com/zh/lingma/guide-for-using-skills) `lingma` | `~/.lingma` | bundle | ✓ | — |

Cline selects `D/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json` when only that older file exists. MCP-only clients use `pcontext_search` and the skill tools on demand. They receive no static prompt. A skill bundle is also loaded on demand. Always check the selected scenes and whether the host reads shared files from other profiles.

### Additional session sources

The following 17 presets can read local files. Paths are relative to the profile root above. For the complete globs see [session_source](https://github.com/xliang-L/pcontext/blob/74e559ab2b9c4c0a9d8185007a8f8f1b2fbe2f91/crates/pcontext-adapters/src/builtins.rs#L361). No client databases, cloud accounts or non-default profiles are queried.

| IDs | Session files |
| --- | --- |
| `pi`, `omp` | `sessions/*/*.jsonl` |
| `stepcode` | `agent/sessions/*/*.jsonl` |
| `openclaw` | `agents/*/sessions/*.jsonl` |
| `kimi`, `kimi-cli` | `sessions/*/*/agents/main/wire.jsonl` or legacy `sessions/*/*/context.jsonl` |
| `gemini` | `tmp/*/chats/session-*.jsonl` or legacy `.json` |
| `copilot` | `session-state/*/events.jsonl` |
| `grokbuild` | `sessions/**/chat_history.jsonl` and archived sessions |
| `hermes` | `sessions/*.jsonl` |
| `codebuddy`, `workbuddy`, `workbuddy-ai`, `qoder`, `qoder-cn` | `projects/*/*.jsonl` |
| `qwen-code` | `projects/*/chats/*.jsonl` |
| `cline` | `data/sessions/*/*.messages.json` |

Legacy Gemini and Cline JSON documents are limited to 8 MiB each. Readers that reconstruct an active branch or honor rewinds reject incomplete logs and cap replay at 64 MiB or 65,536 records. Run `pcontext sync --from pi --dry-run --offline` to preview one source locally.

## File ownership and recovery

- Managed Markdown uses a single pair of `pcontext:start` and `pcontext:end` HTML comments. The `pad` attribute records added newlines so detaching can retain the original trailing whitespace. Older fences are recognized. Generated instruction bundles are entirely managed. Their headers identify them as `managed_by: pcontext`. Change its source scenes instead of editing the generated file.
- A project binding writes only one recognized instruction file under a registered workspace. It has no global MCP or vault permissions and creates no skill links. Preview the diff, especially before committing a shared project file.
- Skill imports copy files by default. Takeover requires a real directory whose basename matches the canonical skill ID. It keeps the source under `runtime/backups/skill-sources/` and replaces it with a link. Inspect same-name installations separately. A library overwrite saves the previous version in `runtime/backups/skills/`. Only import trusted scripts. Copying rejects nested symbolic links and special files.
- The editor and adapter use the same per-file snapshot bucket under `runtime/backups/agent-files-…`. The editor lists the newest 20 and recognizes older built-in instruction snapshots. MCP configuration backups are stored separately under `runtime/backups/<id>`. Anyone with access to these files may see original configuration values.
- PContext checks JSON, TOML or YAML before writing. JSON edits retain surrounding comments in supported JSONC profiles. The OpenClaw reader also accepts common JSON5 features such as unquoted keys and single quotes. TOML edits retain surrounding comments. YAML may be reformatted and lose comments. Invalid syntax, ambiguous managed markers or a server entry owned by another command or profile block replacement. Unrelated entries stay in place. Review the plan when changing a tool or profile.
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

Preview with `pcontext attach my-harness --scenes core,coding --dry-run`. The generic server format uses a string `command` and an `args` array. Keep the original ID when customizing a client with a dedicated schema such as OpenCode, Copilot CLI, Goose or Vibe.
