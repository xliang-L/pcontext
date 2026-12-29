<div align="center">
  <img src="docs/media/icon.svg" width="64" height="64" alt="PContext">
  <h1>PContext</h1>
  <p><strong>Local-first personal context hub for AI tools</strong></p>
  <p>
    <img src="docs/media/badge-release.svg" alt="Release v0.6.0-rc.1">&nbsp;
    <img src="docs/media/badge-stack.svg" alt="Rust + Tauri v2">&nbsp;
    <img src="docs/media/badge-profiles.svg" alt="53 Tool Profiles">&nbsp;
    <img src="docs/media/badge-vault.svg" alt="XChaCha20-Poly1305">&nbsp;
    <a href="LICENSE"><img src="docs/media/badge-license.svg" alt="MIT License"></a>
  </p>
  <p>
    <a href="README.zh-CN.md">简体中文</a> &nbsp;·&nbsp;
    <a href="#how-it-works">How It Works</a> &nbsp;·&nbsp;
    <a href="#storage-layout">Storage Layout</a> &nbsp;·&nbsp;
    <a href="#quick-start">Quick Start</a> &nbsp;·&nbsp;
    <a href="#supported-tools">53 Tool Profiles</a> &nbsp;·&nbsp;
    <a href="docs/GUIDE.md">User Guide</a>
  </p>
</div>

When you work across Claude Code, Codex, Antigravity, Cursor, Kimi Code, and other AI clients, your personal context quickly fragments. Release checks learned from past incidents, coding conventions, communication preferences, and reusable `SKILL.md` bundles get trapped inside separate dotfile directories — or re-explained from scratch whenever you switch tools. Meanwhile, passwords, personal documents, private habits, and dated life memories with photos do not belong in plaintext system prompts.

**PContext** gives you a single local library (`~/.pcontext`) to accumulate your **Personal Context** over time. It distills durable rules and preferences from real conversations with exact quote verification, separates everyday plaintext knowledge from an encrypted personal vault and photo timeline, and delivers the right context to each AI tool by **scene** and **task**. Models and clients change; the context you build stays on your machine under your control.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/console-en-light.png">
  <img src="docs/media/console-en-dark.png" width="100%" alt="PContext local console managing 53 tool profiles, scene-scoped rules and skills, personal memories, and vault isolation">
</picture>

## How It Works

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/arch-en-light.png">
  <img src="docs/media/arch-en-dark.png" width="100%" alt="PContext workflow: quote-grounded distillation across 21 session sources, ~/.pcontext layered store, and sync/recall across 53 tool profiles">
</picture>

- **[Custom scenes](docs/GUIDE.md#customize-scenes)** let you separate writing, development or travel photography. Name a scene in your own language and choose its rules, skills and private access. Renaming keeps mounts intact. Check linked items before deleting.
- **Quote-grounded distillation via signed-in CLIs or local models**: Distill passages or local session logs using your already signed-in **Codex, Claude Code, or Antigravity** CLI (no separate API key required), or connect local `MLX`, `Ollama`, or OpenAI-compatible endpoints. Secrets are scrubbed locally first, and every proposed item is verified verbatim against your words (with optional 2-pass review). Work rules go to the plaintext **Review Inbox** for diffing, while private habits can be saved straight into the encrypted vault (demos in Chinese: [39s cross-tool CLI distillation](docs/media/connected-tools-zh.mp4) · [local Qwen3 4B walkthrough](docs/media/local-model-zh.mp4)).
- **Task-aware recall & opt-in workflow learning**: Coding lessons distilled from a repository default to **that specific Git repository** (even folders sharing the same basename stay isolated). With task-aware recall enabled for **Codex** or **Claude Code**, PContext matches up to three relevant notes (~900 tokens) before prompt submission or tool execution, and can optionally learn repeatable workflows from allowlisted command outcomes.
- **Encrypted Personal Memories & Personal Vault**: Keeps reusable work instructions separate from lived experiences. Your **Personal Memories** timeline stores dated stories, places, companions, up to eight encrypted photos per entry, and source-linked recaps inside the `XChaCha20-Poly1305` encrypted vault alongside credentials, images/PDFs, and private habits — never inside static prompts ([Chinese local model demo](docs/media/personal-memories-zh.mp4)).
- **Three-way vault boundaries & non-destructive sync**: External `CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, and JSON/JSONC/TOML/YAML configs are updated only within bounded managed blocks with automatic backups. Vault and personal memory access requires a **three-way match (`Tool × Directly Connected Scene × Item Policy`)** — parent scene grants never inherit downward. Static instructions expose only permitted category counts; releasing any field or memory text requires explicit per-request owner approval.

<details>
<summary>View UI screenshots: Quote-Grounded Distillation, Encrypted Personal Memories & Task-Aware Recall</summary>

<br>

**1. Quote-Grounded Distillation (Save private preferences directly to Vault, or queue rules for review)**

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/model-en-light.png">
  <img src="docs/media/model-en-dark.png" width="100%" alt="Model preview checking proposed items against exact user quotes with separate private-vault and inbox actions">
</picture>

**2. Encrypted Personal Memories Timeline (Dated experiences, places, companions, photos & access grants)**

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/memories-en.png">
  <img src="docs/media/memories-en-dark.png" width="100%" alt="Personal timeline with dated experiences, places, companions, encrypted photos, and per-item access controls">
</picture>

**3. Task-Aware Recall Preview (Local matching of repo/scene notes, triggers, and exceptions without calling a model)**

![Task-aware recall matching preview](docs/media/recall-demo-zh.png)

</details>

## Storage Layout

All data lives under `~/.pcontext` by default (override via `--home` or `PCONTEXT_HOME`). One local loopback Rust daemon (`127.0.0.1`) serves the native macOS desktop/menu-bar app, embedded Web UI, single-binary CLI, and scoped stdio MCP servers:

```text
~/.pcontext/
├── pcontext.toml      # Daemon port, registered project roots & default model/CLI
├── scenes/            # Scene definitions, inheritance, budgets & vault ceilings
├── bindings/          # Per-tool scene mounts, recall hooks & vault policies
├── adapters/          # Custom declarative TOML adapters
├── memories/          # L1 communication prefs & working profile (Markdown + YAML)
├── methodologies/     # L2 engineering rules & repo-scoped lessons (Markdown + YAML)
├── skills/            # L3 portable SKILL.md bundles and companion scripts
├── inbox/             # Quote-verified candidates awaiting human review
├── vault/             # L0 encrypted vault: passwords, files, habits & photo timeline
└── runtime/           # SQLite FTS5 index, learning journal, backups & audit log
```

## Quick Start

### 1. Zero-risk sandbox trials (touches zero real configs)

With [Rust (`rustup`)](https://rustup.rs/), a C/C++ toolchain, and Bash installed, build from the repository root and choose any disposable trial mode (all temporary files clean up on exit):

```bash
./scripts/build.sh

# Mode A: Offline inbox diff review & multi-tool sync tour (no model or API key needed)
./target/release/pcontext demo

# Mode B: Try real quote-grounded distillation using a signed-in Codex / Claude Code / Antigravity CLI
./target/release/pcontext demo --with-tools

# Mode C: Explore the encrypted Personal Memories timeline, place filters, photo album & recaps
./target/release/pcontext demo --memories
```

### 2. Build your own library & enable task-aware recall

```bash
# Initialize ~/.pcontext and open the local Web Console
./target/release/pcontext web

# Add a preference and an engineering rule
./target/release/pcontext memory add --id direct-style --scenes core \
  --title "Communication Style" --body "Lead with verified conclusions and reproducible commands."
./target/release/pcontext methodology add --id release-check --scenes coding \
  --title "Release Checklist" --body "Verify database backups and assign a reviewer before each release."

# Preview file mutations (--dry-run), then attach tools with task-aware recall enabled
./target/release/pcontext attach codex --scenes coding --recall true --dry-run
./target/release/pcontext attach codex --scenes coding --recall true
./target/release/pcontext attach claude-code --scenes coding --recall true

# Distill a single note through a connected CLI, or preview task-aware recall locally
printf '%s\n' 'Start project updates with the decision.' | ./target/release/pcontext distill --via codex
./target/release/pcontext recall --binding codex --cwd "$PWD" 'Ready to ship the production release'
```

### 3. Absorb existing files & transfer to a new computer

Open **Transfer** in the console (or run the commands below) to create and verify a single encrypted `.pctx.enc` archive — optionally bundling your vault, personal memories, and photos:

```bash
# Scan workspace CLAUDE.md / AGENTS.md files and import handwritten rules into the review inbox
./target/release/pcontext scan --workspace "$HOME/Projects"
./target/release/pcontext absorb "$HOME/Projects/my-app/AGENTS.md" --scenes coding

# Create an auto-verified encrypted transfer archive, then verify and import on another machine
./target/release/pcontext export "$HOME/context.pctx.enc"
./target/release/pcontext import "$HOME/context.pctx.enc" --verify
./target/release/pcontext --home "$HOME/.pcontext" import "$HOME/context.pctx.enc"
```

Use `./scripts/build.sh --install` to install `pcontext` into `~/.cargo/bin`, or `./scripts/package-macos.sh` on macOS to package `PContext.app`, the DMG/ZIP archives, and one-click `.command` trial launchers. See the [User Guide](docs/GUIDE.md) for full workflows and upgrade notes.

## Supported Tools

PContext ships with **53 built-in tool and edition profiles** — covering all 20 application types in [CC Switch](docs/HARNESS-ADAPTERS.md#cc-switch-coverage) plus major AI editors and CLIs — including **21 local session sources**. Search any tool by name or ID in **Workspace** and preview diffs even before installing the client:

| Category | Included Tools &amp; IDs | Capabilities |
| :--- | :--- | :--- |
| <nobr>**Core Full-Lifecycle**</nobr> | `claude-code` · `codex` · `antigravity` · `dsh` | Managed instruction blocks/bundles, `skills/` linking, scoped MCP, and local session harvesting; **Codex &amp; Claude Code** add task-aware recall hooks &amp; workflow learning; the first three also serve as zero-key CLI distillation providers |
| <nobr>**CLI Agents &amp; CC Switch**</nobr> | `gemini` · `kimi` / `kimi-cli` · `opencode` · `openclaw` · `pi` / `omp` · `copilot` · `claude-desktop` · `grokbuild` · `mcode` · `hermes` · `codebuddy` · `workbuddy` · `qoder` · `zcode` · `stepcode` | Native projection for `AGENTS.md` / `GEMINI.md` / `SOUL.md` / context bundles, `skills/` directories, and JSON/JSONC/TOML/YAML MCP configs; 17 presets include local session readers |
| <nobr>**AI IDEs &amp; Editors**</nobr> | `cursor` · `windsurf` · `cline` · `vscode` · `zed` · `roo` · `kilo` · `kiro` · `qwen-code` · `trae` · `augment` · `goose` · `continue` · `droid` · `amp` · `junie` · `jetbrains-air` · `amazon-q` · `warp` · `lmstudio` · `crush` · `mistral-vibe` · `deepagents` · `devin` · `cortex` · `bob` · `codearts` · `lingma` | Global or repo-scoped instruction blocks, shared `skills/` linking, and scene-scoped local MCP entries while preserving surrounding comments and unrelated settings |
| <nobr>**Custom TOML Adapters**</nobr> | `~/.pcontext/adapters/<id>.toml` | Zero-code declarative paths for detection, managed instruction fences, skills folders, MCP key paths, and optional session globs |

See the complete 53-profile path table, hook contracts, and recovery rules in the **[Adapter Reference](docs/HARNESS-ADAPTERS.md)**.

## Privacy & Security Boundaries

- **Default-off network & explicit consent**: Model requests, scheduled session scans, and workflow command journaling are all disabled by default. When distilling through a signed-in CLI or model API, PContext shows the exact recipient and text scope beforehand (requests use your client/provider account and may consume quota; local secret scrubbing is best-effort).
- **Three-way vault enforcement & zero prompt leakage**: Personal vault fields, attachments, and personal memory stories, dates, places, companions, and photos are encrypted at rest. Access requires a direct scene mount (never inherited from parent scenes) permitted simultaneously by the tool, scene, and individual item, and is re-checked right before each approved delivery.
- **Clean machine boundaries & detachment**: Transfer archives move your library and optional encrypted vault/memories while leaving machine-specific tool grants and API keys on the original computer. Run `pcontext detach <tool-id>` to cleanly remove managed blocks, hooks, and MCP entries and restore backups. See [Privacy and the vault](docs/GUIDE.md#privacy-and-the-vault).

---

[User Guide](docs/GUIDE.md) · [中文使用指南](docs/GUIDE.zh-CN.md) · [53-Profile Adapter Reference](docs/HARNESS-ADAPTERS.md) · [Testing & Packaging](docs/TESTING.md) · [RFC-0001 Architecture](docs/RFC-0001-architecture.md) · [MIT License](LICENSE)
