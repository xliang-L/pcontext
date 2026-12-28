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
- **Agent Files Radar & Visual Auto-Editor (Zero Cold-Start)**
  - Automatically discovers global harness instruction files (`CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, `dsh`) AND project-level agent files (`AGENTS.md`, `CLAUDE.md`, `.cursorrules`, `.cursor/rules/*.mdc`, `copilot-instructions.md`) across configured workspaces.
  - Visual Split-Section Editor separates your hand-written rules from PContext's managed scene block, with live **Unified Diff preview**, **Auto-Deduplicate**, **Starter Template generator**, **1-Click Backup Time Machine restore**, and **Reverse Absorb** (import existing `CLAUDE.md`/`AGENTS.md` rules into PContext with automatic secret scrubbing so all harnesses share them).
  - **External Skills Radar** discovers and deduplicates pre-existing skills across all local harnesses for 1-click adoption into scene-scoped PContext skills.
  - **Token Budget Bars, Context Route Diagnostic & Background Auto-Sync** keep every harness lean and continuously updated without manual effort.
- **Unified Rust, Multi-Surface UX (Magpie-Inspired)**
  - **Single local Rust daemon** (`127.0.0.1:4720`) with a strict loopback Origin/CSRF guard (blocking cross-site browser requests), REST + SSE real-time approval stream, and embedded Web UI.
  - **Native Desktop App** (Tauri v2, lightweight system WebView + Menu Bar tray + race-free daemon bootstrap + native OS notifications & automatic focus on JIT vault approval requests).
  - **7-Tab Bilingual Web Control Center (`中文 / EN`)** (`crates/pcontext-ui`, pure Rust Leptos 0.7 WASM): per-harness interactive Scene Toggle Chips, Live Compiled Prompt Dry-Run Preview, `+ Add New Harness` wizard, Inline-Editable Review Inbox with 1-click Promote to L3 Skill, FTS5 Search, Skills Studio, Multi-Field Vault Templates with click-to-reveal secrets & zero-disk in-memory encrypted ID photo preview, Distiller presets (DeepSeek / OpenAI / Magpie Local Gateway / Ollama), and immutable Audit Trail.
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

## Quick Start (V0.1 – V0.3)

```bash
git clone https://github.com/xliang-L/pcontext.git
cd pcontext

# Optional: build the pure-Rust Leptos WASM Web UI (embedded into pcontext-daemon)
rustup target add wasm32-unknown-unknown
(cd crates/pcontext-ui && trunk build --release)

# Install the single Rust CLI binary (`pcontext`)
cargo install --path crates/pcontext-cli

# 1. Initialize ~/.pcontext + L0 encrypted vault (Keychain or passphrase)
pcontext init
pcontext vault init --keychain   # or: --passphrase "<your-passphrase>"
pcontext doctor

# 2. Store encrypted identity fields & ID document photos (never injected into prompts)
pcontext vault add-record cn-identity --kind identity --label "Legal Identity" --scenes life-admin --field full_name="..." --field phone="..."
pcontext vault add-asset  cn-id-front ./id_front.jpg --label "ID Card Front" --scenes life-admin

# 3. Harvest & distill recent sessions across harnesses (scrubs secrets first)
pcontext sync --offline          # zero-API local extractor (or set DEEPSEEK_API_KEY / OPENAI_API_KEY)
pcontext inbox list

# 4. Selectively attach to harnesses by scene (with --dry-run preview & clean detach)
pcontext attach claude-code --scenes core,coding --dry-run
pcontext attach claude-code --scenes core,coding --vault deny
pcontext attach codex       --scenes core,coding --vault deny
pcontext attach antigravity --scenes core,coding --vault deny
pcontext attach dsh         --scenes core,life-admin --vault ask-each-time

# 5. Launch Magpie-style Web Control Center or Native Desktop / Menu Bar App
pcontext web                                                   # Browser Web UI at http://127.0.0.1:4720
cargo run --manifest-path apps/pcontext-desktop/Cargo.toml     # Tauri v2 Desktop & Menu Bar App
```

## Architecture & Docs

- **[RFC-0001: System Architecture](./docs/RFC-0001-architecture.md)** — Full design covering the four-layer storage model, Scene compiler, L0 Vault cryptography & JIT approval flow, cross-harness distillation pipeline, and unified Rust Cargo workspace layout.
- **[Harness Adapters Specification](./docs/HARNESS-ADAPTERS.md)** — Exact wiring, surgical edit rules, session harvesting paths, and rollback guarantees for Claude Code, Codex, Antigravity, DeepSeek Harness (`dsh`), and custom `adapter.toml` definitions.

## Roadmap

- [x] **V0.0 · Design & RFC** — Core architecture RFC, security model, and 4-harness adapter specification.
- [x] **V0.1 · Rust Core + Static Mounting + Scoped MCP** — Cargo workspace (`pcontext-core`, `pcontext-adapters`, `pcontext-mcp`, `pcontext-cli`), `~/.pcontext` store, Scene DAG compiler, surgical `attach`/`detach` + `--dry-run` for Claude Code, Codex, Antigravity, DeepSeek Harness (`dsh`), declarative `adapter.toml`, SQLite FTS5 search, and scoped stdio MCP server.
- [x] **V0.2 · Encrypted Vault + Daemon + Magpie-Style Web & Desktop App** — `pcontext-vault` (XChaCha20-Poly1305 + Argon2id / OS Keychain + encrypted binary ID assets + TTL auto-zeroize + SQLite audit log), `pcontext-daemon` (`127.0.0.1:4720` Axum REST + SSE JIT Approval Broker), pure-Rust Leptos 0.7 WASM Web UI (`pcontext-ui`), Tauri v2 Menu Bar Desktop App (`apps/pcontext-desktop`), and MCP JIT vault tools (`pcontext_vault_list`, `pcontext_vault_request`).
- [x] **V0.3 · Cross-Harness Session Distiller + Review Inbox** — `pcontext-distill` incremental SQLite-checkpointed harvesters for Claude Code, Codex, Antigravity (incl. T3 Code brain roots), and DeepSeek Harness (`dsh` native Rust `zstd` decoder), deterministic secret & PII scrubber, dual offline-heuristic + OpenAI/DeepSeek/Magpie/Ollama-compatible LLM distillation (Memory / Methodology / Skill candidates), auto scene tagging, deduplication, and inline-editable Review Inbox.
- [x] **V0.4 · Agent Files Workbench, External Skills Radar & Auto-Sync** — Automatic global + workspace radar for `AGENTS.md` / `CLAUDE.md` / `GEMINI.md` / `.cursorrules`, visual split-section editor with live Unified Diff, auto-deduplicate, 1-click Backup Time Machine rollback, secret-scrubbed Reverse Absorb (`pcontext scan` / `pcontext absorb`), deduplicated External Skills Radar (1-click adoption), Token Budget Progress Bars, Context Route Check diagnostic, background scheduled auto-sync, and Desktop Menu Bar inbox badge.
- [ ] **V0.5 · Distribution & Sync** — macOS TouchID biometric unlock/approval, encrypted single-file migration bundle (`.pctx.enc`), external vault bridges (1Password / Bitwarden), hybrid semantic + FTS retrieval, and automated GitHub Releases (`.dmg` + prebuilt CLI binaries).

## Status

🚀 **v0.4.0 Implemented & Verified** — Full Rust workspace, L0 encrypted vault with JIT approvals & loopback CSRF guard, cross-harness session distiller, Agent Files Radar & Visual Diff Editor, External Skills Radar, 8-tab bilingual Leptos WASM Web UI, and Tauri v2 Desktop & Menu Bar app are all live. Contributions and harness adapter proposals are welcome!

## License

[MIT](./LICENSE) © 2026 xliang-L
