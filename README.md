<div align="center">
  <img src="docs/media/icon.svg" width="64" height="64" alt="PContext">
  <h1>PContext</h1>
  <p><strong>Local-first personal context hub for AI coding tools</strong></p>
  <p>
    <img src="docs/media/badge-release.svg" alt="Release v0.6.0-rc.1">&nbsp;
    <img src="docs/media/badge-stack.svg" alt="Rust + Tauri v2">&nbsp;
    <img src="docs/media/badge-protocol.svg" alt="Scoped MCP">&nbsp;
    <img src="docs/media/badge-vault.svg" alt="XChaCha20-Poly1305">&nbsp;
    <a href="LICENSE"><img src="docs/media/badge-license.svg" alt="MIT License"></a>
  </p>
  <p>
    <a href="README.zh-CN.md">简体中文</a> &nbsp;·&nbsp;
    <a href="#how-it-works">How It Works</a> &nbsp;·&nbsp;
    <a href="#storage-layout">Storage Layout</a> &nbsp;·&nbsp;
    <a href="#quick-start">Quick Start</a> &nbsp;·&nbsp;
    <a href="#supported-tools">Supported Tools</a> &nbsp;·&nbsp;
    <a href="docs/GUIDE.md">User Guide</a>
  </p>
</div>

When you work across Claude Code, Codex, Antigravity, Cursor, and other AI tools, your context gets fragmented. Communication preferences, release checks learned from past incidents, and reusable `SKILL.md` workflows end up scattered across separate dotfile directories — or re-explained from scratch whenever you switch tools. Meanwhile, sensitive credentials, personal image files, and private life habits do not belong in plaintext system prompts.

**PContext** gives you a single local store (`~/.pcontext`) to accumulate your **Personal Context** over time. It distills durable preferences and rules from past sessions into a human-reviewed inbox, separates everyday plaintext knowledge from an encrypted personal vault, and syncs selected **scenes** (such as `coding` or `life-admin`) to each AI tool you use. Models and agents change; the context you build stays on your machine under your control.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/console-en-light.png">
  <img src="docs/media/console-en-dark.png" width="100%" alt="PContext local console managing scene bindings, rules, skills, and vault isolation across AI tools">
</picture>

## How It Works

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/arch-en-light.png">
  <img src="docs/media/arch-en-dark.png" width="100%" alt="PContext workflow: local session scrubbing and distillation, ~/.pcontext layered store, and scene-scoped projection">
</picture>

- **Quote-grounded session distillation with human review**: Scans local session logs read-only, redacts API keys and common secret patterns locally first, and uses your configured LLM to extract durable preferences, rules, and skill drafts backed by exact user quotes. Candidates land in the **Review Inbox**, where they can be diffed against existing rules, merged in place, or dismissed before touching canonical storage.
- **Plaintext knowledge + encrypted personal vault**: Long-term memories (`memories/`), engineering rules (`methodologies/`), and portable skills (`skills/`) live as plain Markdown files suitable for direct editing or Git tracking. Passwords, personal image assets, and private life preferences live in a separate `XChaCha20-Poly1305` encrypted vault (`vault/`) and are never written into system prompts.
- **Scene-scoped permissions**: Scenes (`core`, `coding`, `indie-dev`, `life-admin`, etc.) govern both knowledge visibility and vault access. A coding tool bound only to `coding` cannot read `life-admin` notes or list/request vault records outside its authorized scenes; permitted vault reads still require explicit Just-in-Time (JIT) approval and are recorded in a local audit log.
- **Non-destructive config sync & progressive disclosure**: Updates only bounded `pcontext` managed blocks inside `CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, and MCP config files with automatic pre-write backups, preserving your handwritten rules. High-priority rules compile within a static token budget; deeper memories and full skill contents are fetched on demand via a scene-scoped local MCP server.

## Storage Layout

Data lives under `~/.pcontext` by default (configurable via `--home` or `PCONTEXT_HOME`). A single local loopback Rust daemon (`127.0.0.1`) powers the native macOS desktop app, embedded Web UI, CLI, and stdio MCP entrypoints:

```text
~/.pcontext/
├── pcontext.toml          # Local daemon & distillation model configuration
├── scenes/                # Scene definitions, inheritance, token budgets & default vault policies
├── bindings/              # Per-tool scene assignments and permission policies
├── memories/              # L1 long-term memories & personal profile (Markdown + YAML frontmatter)
├── methodologies/         # L2 engineering rules, conventions & checklists (Markdown + YAML frontmatter)
├── skills/                # L3 portable SKILL.md bundles and companion scripts
├── inbox/                 # Pending candidates distilled from sessions awaiting review
├── vault/                 # L0 encrypted vault: passwords, images & private habits (Git-ignored)
└── runtime/               # Local SQLite FTS5 index, external dotfile backups & vault audit log
```

## Quick Start

### 1. Try the isolated sandbox demo

Preview the full workflow with sample rules and two synthetic tools in a temporary directory — no installed AI tool or API key required, and everything cleans up on exit:

```bash
./scripts/build.sh
./target/release/pcontext demo
```

> Building from source requires [Rust (`rustup`)](https://rustup.rs/), a system C/C++ toolchain, and Bash. The build script prepares the WASM target and embeds the Web UI into the `pcontext` binary.

### 2. Build your own personal context store

```bash
# Initialize ~/.pcontext and open the local Web Console
./target/release/pcontext web

# Add a durable preference and an engineering rule
./target/release/pcontext memory add --id direct-style --scenes core \
  --title "Communication Style" --body "Lead with verified conclusions and reproducible commands."
./target/release/pcontext methodology add --id release-check --scenes coding \
  --title "Release Checklist" --body "Verify database backups and document rollback steps before migrating."

# Preview file changes (--dry-run), then attach tools to the coding scene
./target/release/pcontext attach claude-code --scenes coding --dry-run
./target/release/pcontext attach claude-code --scenes coding
./target/release/pcontext attach codex --scenes coding
```

### 3. Absorb existing files & migrate across machines

```bash
# Discover existing CLAUDE.md / AGENTS.md files and import handwritten rules into the inbox
./target/release/pcontext scan --workspace "$HOME/Projects"
./target/release/pcontext absorb "$HOME/Projects/my-app/AGENTS.md" --scenes coding

# Export an encrypted single-file backup (.pctx.enc) and restore on another machine
./target/release/pcontext export "$HOME/context.pctx.enc"
./target/release/pcontext import "$HOME/context.pctx.enc" --verify
./target/release/pcontext --home "$HOME/.pcontext" import "$HOME/context.pctx.enc"
```

Run `./scripts/build.sh --install` to install `pcontext` into `~/.cargo/bin`, or `./scripts/package-macos.sh` on macOS to build the native `.app` and `.dmg` bundle. See the [User Guide](docs/GUIDE.md) for everyday workflows and upgrade notes.

## Supported Tools

| Tool | <nobr>Type</nobr> | Instructions &amp; Skills | MCP Config | <nobr>Sessions</nobr> |
| :--- | :---: | :--- | :--- | :---: |
| <nobr>**Claude Code**</nobr> | <nobr>Built-in</nobr> | `~/.claude/CLAUDE.md` · `~/.claude/skills` | `~/.claude.json` | <nobr>JSONL</nobr> |
| <nobr>**Codex**</nobr> | <nobr>Built-in</nobr> | `~/.codex/AGENTS.md` · `~/.codex/skills` | `~/.codex/config.toml` | <nobr>JSONL</nobr> |
| <nobr>**Antigravity**</nobr> | <nobr>Built-in</nobr> | `~/.gemini/GEMINI.md` · `~/.gemini/config/skills` | `mcp_config.json` | <nobr>Transcript</nobr> |
| <nobr>**DeepSeek (`dsh`)**</nobr> | <nobr>Built-in</nobr> | `~/.dsh/skills/pcontext-core/SKILL.md` · `skills/` | `cordis.patch.yml` | <nobr>Zstd</nobr> |
| <nobr>**Cursor**</nobr> | <nobr>Preset</nobr> | Repo `AGENTS.md` block · `~/.cursor/skills` | `~/.cursor/mcp.json` | — |
| <nobr>**Windsurf**</nobr> | <nobr>Preset</nobr> | `.../windsurf/memories/global_rules.md` · `skills/` | `mcp_config.json` | — |
| <nobr>**OpenCode**</nobr> | <nobr>Preset</nobr> | `~/.config/opencode/AGENTS.md` · `skills/` | `opencode.json` | — |
| <nobr>**Cline**</nobr> | <nobr>Preset</nobr> | `~/.cline/rules/pcontext.md` · `~/.cline/skills` | `cline_mcp_settings.json` | — |
| <nobr>**Copilot CLI**</nobr> | <nobr>Preset</nobr> | `~/.copilot/copilot-instructions.md` · `skills/` | `mcp-config.json` | — |
| <nobr>**Custom Tool**</nobr> | <nobr>TOML</nobr> | Declarative paths in `~/.pcontext/adapters/<id>.toml` | JSON / TOML / YAML | <nobr>Glob</nobr> |

Full path rules, managed fence formats, and `pcontext detach` behavior are documented in the [Adapter Reference](docs/HARNESS-ADAPTERS.md).

## Privacy & Security Boundaries

- **Offline by default**: Model calls and background session scans are disabled out of the box. When you configure an LLM endpoint for distillation, session excerpts pass through local secret scrubbing before leaving your machine (local filtering is best-effort; only use endpoints you trust).
- **Vault denied by default**: New tool bindings default to `vault = deny`. Record labels and field names live in local metadata, so keep secret values inside encrypted fields rather than item titles.
- **Clean detachment**: Running `pcontext detach <tool-id>` removes managed Markdown blocks, cleans up the PContext MCP entry, and restores any taken-over external skill folders from backup. See [Privacy and the vault](docs/GUIDE.md#privacy-and-the-vault).

---

[User Guide](docs/GUIDE.md) · [中文使用指南](docs/GUIDE.zh-CN.md) · [Adapter Reference](docs/HARNESS-ADAPTERS.md) · [Testing & Packaging](docs/TESTING.md) · [RFC-0001 Architecture](docs/RFC-0001-architecture.md) · [MIT License](LICENSE)
