# PContext

<p align="center">
  <strong>Personal Context, Owned by You.</strong><br/>
  A local-first, Rust-powered personal context hub that unifies your encrypted identity vault, long-term memories, personal methodologies, and skills — and selectively mounts them into any AI harness by scene.
</p>

<p align="center">
  <strong>English</strong> | <a href="./README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="./docs/RFC-0001-architecture.md">Architecture RFC</a> ·
  <a href="./docs/HARNESS-ADAPTERS.md">Harness Adapters Spec</a> ·
  <a href="#roadmap">Roadmap</a>
</p>

---

## Why PContext?

Today, every AI coding agent and personal harness — **Claude Code**, **Codex**, **Antigravity**, **DeepSeek Harness (`dsh`)**, and every new tool launched tomorrow — operates in its own isolated silo:

- **Fragmented context**: Each harness maintains its own `CLAUDE.md`, `AGENTS.md`, `skills/`, MCP registry, and session logs. Onboarding a new harness means repeating who you are and rewiring everything from scratch.
- **Stranded experience**: Your best workflows, recurring corrections, personal methodologies, and hard-won lessons stay trapped inside past session transcripts.
- **All-or-nothing injection is broken**: Dumping personal accounts, ID photos, or life details into a coding harness is a security disaster; dumping unrelated hobbies into a backend debugging session bloats context and degrades model quality.

**PContext** is a **sovereign, local-first Personal Context Hub** built end-to-end in **Rust**, with a **Magpie-style multi-surface experience** (local daemon + native Menu Bar Desktop App + embedded Web UI + CLI + MCP Server).

```text
  Claude Code / Codex / Antigravity / DeepSeek Harness (dsh) / Any New Harness
       │                                                              ▲
       │  (1) Harvest & scrub sessions                                │  (4) Selective mount by Scene
       ▼                                                              │      • Static projection (compact rules + skills)
  ┌───────────────────────────────────────────────────────────────────┴──┐
  │                        PContext Local Daemon                         │
  │               (127.0.0.1 · Web UI · Desktop App · CLI · MCP)         │
  │                                                                      │
  │   [L0 Vault · Encrypted]     Accounts, identity fields, ID photos    │
  │                              → NEVER in prompts · JIT approval only  │
  │   [L1 Profile & Memory]      Scene-tagged facts & project context    │
  │   [L2 Methodology & Rules]   How you think, code, write, decide      │
  │   [L3 Skills & Tools]        Portable SKILL.md bundles & MCP defs    │
  │                                                                      │
  │   [Distiller + Review Inbox] Auto-extract candidates → human review  │
  └──────────────────────────────────────────────────────────────────────┘
```

## Core Capabilities

- **Four-Layer Context Model**
  - **L0 · Encrypted Vault**: Accounts, credentials, identity records, and sensitive binary assets (ID cards, passports, signatures). Encrypted at rest with OS Keychain integration; **never** injected into system prompts. Exposed only via on-demand MCP calls with **Just-in-Time (JIT) human approval**, TTL ephemeral file handles, and an immutable audit log.
  - **L1 · Profile & Long-Term Memory**: Durable personal facts, preferences, and active project states stored as human-readable, Git-versioned Markdown + YAML frontmatter.
  - **L2 · Personal Methodology & Rules**: Your engineering taste, checklists, writing voice, and "never do X again" lessons distilled over time.
  - **L3 · Portable Skills & Tools**: Reusable `SKILL.md` bundles, scripts, and MCP definitions mapped cleanly to scenes.
- **Scene-Based Isolation & Selective Mounting**
  - Organize every memory, rule, skill, and vault permission into composable **Scenes** (e.g. `core`, `coding`, `indie-dev`, `life-admin`, `writing`, `private`).
  - Bind each harness with least-privilege scope: e.g. mount `[core, coding]` with `vault: deny` into Claude Code, and `[core, life-admin]` with `vault: ask` into a personal automation harness.
- **Cross-Harness Session Distillation (with Review Inbox)**
  - Incrementally harvests session logs across harnesses (including native Rust `zstd` decoding for DeepSeek Harness), deterministically scrubs secrets first, extracts candidate memories/methodologies/skills, classifies them into scenes, and queues them in a **Review Inbox** so nothing pollutes your memory without your approval.
- **One-Command Harness Onboarding & Surgical Config Wiring**
  - Non-destructively projects compact context summaries, skills symlinks, and scoped MCP registrations into each harness with automatic backups and clean `detach` rollback.
  - First-class built-in adapters for **Claude Code**, **Codex**, **Antigravity**, and **DeepSeek Harness (`dsh`)**, plus a declarative `adapter.toml` spec to plug in any new harness in minutes.
- **Unified Rust, Multi-Surface UX (Magpie-Inspired)**
  - **Single local Rust daemon** (`127.0.0.1`) serving REST/SSE + embedded Web UI + MCP.
  - **Native Desktop App** (Tauri v2, lightweight system WebView + Menu Bar tray + native JIT vault approval popups / TouchID).
  - **Local Web UI** (`pcontext web`) sharing the exact same Rust-compiled UI as the desktop app.
  - **CLI & MCP** (`pcontext` single binary) for terminal workflows and headless/remote setups.

## Envisioned Workflow

```bash
# Initialize your local personal context hub (~/.pcontext)
pcontext init

# Store encrypted identity data & sensitive assets scoped to a scene
pcontext vault add identity --file ./identity.toml --scene life-admin
pcontext vault add asset id-front ./id_front.jpg --scene life-admin --policy ask

# Harvest & distill recent sessions across harnesses into the Review Inbox
pcontext sync --from claude-code,codex,antigravity,dsh

# Open the Review Inbox & Scene Manager (Web UI or Desktop App)
pcontext web

# Selectively attach PContext to any harness with strict scene & vault boundaries
pcontext attach claude-code --scenes core,coding --vault deny
pcontext attach codex       --scenes core,coding --vault deny
pcontext attach antigravity --scenes core,coding,indie-dev --vault metadata-only
pcontext attach dsh         --scenes core,life-admin --vault ask
```

## Quick Start (V0.1)

```bash
git clone https://github.com/xliang-L/pcontext.git
cd pcontext
cargo install --path crates/pcontext-cli

# Initialize ~/.pcontext with starter scenes (core, coding, life-admin)
pcontext init
pcontext doctor

# Add a methodology, a memory, and a scene-scoped skill
pcontext methodology add --title "Keep diffs surgical" --body "Only touch files required by the task." --scenes coding --priority high
pcontext memory add --title "Workstation" --body "Apple Silicon Mac with Rust, Claude Code, Codex, Antigravity, and dsh." --scenes core
pcontext skill add rust-ship --description "Check clippy and tests before shipping" --scenes coding --body "# Rust Ship\nRun cargo clippy and cargo test."

# Preview exact mutations first, then attach selectively by scene
pcontext attach claude-code --scenes core,coding --dry-run
pcontext attach claude-code --scenes core,coding --vault deny
pcontext attach codex       --scenes core,coding --vault deny
pcontext attach antigravity --scenes core,coding --vault deny
pcontext attach dsh         --scenes core,life-admin --vault ask-each-time

# Cleanly roll back any harness anytime
pcontext detach claude-code
```

## Architecture & Docs

- **[RFC-0001: System Architecture](./docs/RFC-0001-architecture.md)** — Full design covering the four-layer storage model, Scene compiler, L0 Vault cryptography & JIT approval flow, cross-harness distillation pipeline, and unified Rust Cargo workspace layout.
- **[Harness Adapters Specification](./docs/HARNESS-ADAPTERS.md)** — Exact wiring, surgical edit rules, session harvesting paths, and rollback guarantees for Claude Code, Codex, Antigravity, DeepSeek Harness (`dsh`), and custom `adapter.toml` definitions.

## Roadmap

- [x] **V0.0 · Design & RFC** — Core architecture RFC, security model, and 4-harness adapter specification.
- [x] **V0.1 · Rust Core + Static Mounting + Scoped MCP** — Cargo workspace (`pcontext-core`, `pcontext-adapters`, `pcontext-mcp`, `pcontext-cli`), `~/.pcontext` store, Scene DAG compiler, surgical `attach`/`detach` + `--dry-run` for Claude Code, Codex, Antigravity, DeepSeek Harness (`dsh`), declarative `adapter.toml`, SQLite FTS5 search, and scoped stdio MCP server.
- [ ] **V0.2 · Encrypted Vault + Daemon + Magpie-Style Web & Desktop App** — L0 encrypted vault (Keychain + XChaCha20-Poly1305 + encrypted binary blobs), local loopback daemon, shared Rust Web UI, Tauri v2 Desktop/Menu Bar app, and real-time JIT approval dialogs with audit logs.
- [ ] **V0.3 · Cross-Harness Session Distiller + Review Inbox** — Incremental harvesters (JSONL & zstd-JSONL), deterministic secret scrubber, typed LLM distillation (Memory / Methodology / Skill / Vault Hint), auto scene tagging, and visual Review Inbox.
- [ ] **V0.4 · Ecosystem & Extensibility** — Declarative `adapter.toml` registry, hybrid semantic + FTS retrieval, external vault bridges (1Password / Bitwarden), and optional end-to-end encrypted multi-device sync.

## Status

🚧 **Active Development** — V0.1 (Rust Core, 4-Harness Surgical Adapters, Declarative `adapter.toml`, SQLite FTS5 Search & Scoped MCP) is live. V0.2 (Encrypted L0 Vault, Local Daemon, and Magpie-style Rust Web + Tauri v2 Desktop App) is up next. Contributions and harness adapter proposals are welcome!

## License

[MIT](./LICENSE) © 2026 xliang-L
