# PContext

<p align="center">
  <strong>Personal Context, Owned by You.</strong><br/>
  A local-first, Rust-powered personal context hub that unifies your encrypted JIT identity gateway (L0), long-term memories (L1), personal methodologies (L2), and skills (L3) — and selectively projects them into any AI harness by scene.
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

Today, every AI coding agent and personal harness — **Claude Code**, **Codex**, **Antigravity**, **DeepSeek Harness (`dsh`)**, Cursor, and every new tool launched tomorrow — operates in its own isolated silo:

- **Fragmented context**: Each harness maintains its own `CLAUDE.md`, `AGENTS.md`, `skills/`, MCP registry, and session logs. Onboarding a new harness means repeating who you are and rewiring everything from scratch.
- **Stranded experience**: Your best workflows, recurring corrections, personal methodologies, and hard-won lessons stay trapped inside past session transcripts.
- **All-or-nothing injection is broken**: Dumping personal accounts, ID photos, or life details into a coding harness is a security disaster; dumping unrelated hobbies into a backend debugging session bloats context and degrades model quality.

**PContext** is a **sovereign, local-first Personal Context Hub** built end-to-end in **Rust**, with a **Magpie-style multi-surface experience** (session-authenticated local daemon + native Menu Bar Desktop App + embedded 6-tab bilingual Web UI + CLI + hot-reloading scoped MCP Server).

```text
  Claude Code / Codex / Antigravity / DeepSeek Harness (dsh) / Any New Harness
       │                                                              ▲
       │  (1) Harvest & scrub sessions locally                        │  (4) Selective scene mount & 1-click sync
       ▼                                                              │      • Static projection (CJK-aware budget + skills)
  ┌───────────────────────────────────────────────────────────────────┴──┐
  │                        PContext Local Daemon                         │
  │   (127.0.0.1 · Session Auth · Web UI · Desktop · CLI · Hot MCP)      │
  │                                                                      │
  │   [L0 Vault · JIT Gateway]   Legal identity, ID photos & form fields │
  │                              → NEVER in prompts · JIT + Auto-Lock    │
  │   [L1 Profile & Memory]      Scene-tagged facts (editable & archivable)
  │   [L2 Methodology & Rules]   How you think, code, write, decide      │
  │   [L3 Skills & Tools]        Portable SKILL.md bundles (editable)    │
  │                                                                      │
  │   [Distiller + Batch Inbox]  Offline/LLM extract → batch review      │
  └──────────────────────────────────────────────────────────────────────┘
```

## Core Capabilities

- **Four-Layer Context Model (Hard Isolation + Full CRUD)**
  - **L0 · Encrypted Vault (Agent JIT Gateway)**: Purpose-built for legal identity fields, ID documents, and recurring form credentials. Encrypted individually with XChaCha20-Poly1305 + OS Keychain / Argon2id; **never** injected into system prompts. Hardened with **per-boot 256-bit session token auth** (blocking unauthenticated local `curl` bypasses and foreign localhost origins), **idle auto-lock**, real-time **JIT human approval** (plus locked-vault wake notifications), 1-click copy, zero-disk in-memory `no-store` image preview, and an immutable audit log.
  - **L1 · Profile & Long-Term Memory**: Git-versioned Markdown + YAML with full Create/Edit/Archive/Delete and dirty-aware SQLite FTS5 search.
  - **L2 · Personal Methodology & Rules**: Engineering taste, decision frameworks, and checklists compiled with **CJK-aware multilingual token budgeting**.
  - **L3 · Portable Skills & Batch Radar**: Auto-discovers and deduplicates existing skills across all local harnesses with **checkbox batch adoption & re-sync**, plus an inline `SKILL.md` + scene editor.
- **Scene Isolation, Out-of-Sync Syncing & Hot-Reloading MCP**
  - Organize assets into composable **Scenes** (`core`, `coding`, `life-admin`, custom) with **reference-integrity protection** on scene deletion.
  - Automatically detects **Out-of-Sync** bound harnesses whenever context/skills change, offering **1-click Reproject All** (`pcontext reapply`) or optional **Auto-Reproject**.
  - Patch-merges harness updates so `max_static_tokens`, `write_policy`, `allowed_scenes`, and `ephemeral_ttl_seconds` are never clobbered; running **MCP servers hot-reload binding updates** with zero harness restarts.
- **Agent Files Radar & Visual Workbench**
  - Automatically discovers global harness instruction files (`CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, `dsh`) and workspace project files (`AGENTS.md`, `CLAUDE.md`, `.cursorrules`, `.cursor/rules/*.mdc`, `copilot-instructions.md`).
  - Split-section editor cleanly separates hand-written rules from PContext's managed scene block with **Unified Diff preview**, **Auto-Deduplicate**, **Starter Templates**, **1-Click Backup Time Machine restore**, and **secret-scrubbed Reverse Absorb**.
- **Cross-Harness Distillation & Batch Review Inbox**
  - Incrementally harvests session logs across harnesses (including native Rust `zstd` decoding for `dsh`), deterministically scrubs secrets first, supports offline heuristic + OpenAI/DeepSeek/Magpie/Ollama LLM distillation with **connection self-test** and explicit fallback warnings.
  - Inline-editable title/body/scenes/kind/priority, **batch approve/dismiss**, history view, 1-click Promote to L3 Skill, and dedicated **Vault Hint** routing so scrubbed secrets go straight to L0 Vault instead of plaintext memories.
- **Streamlined 6-Tab Bilingual Console (`中文 / EN`) + 1-Click Harness Presets**
  - Focused 6-tab IA: `Workspace`, `Review Inbox`, `Context & Skills (Memories / Skills / Scenes)`, `Agent Files`, `L0 Vault (Catalog / Audit Log)`, and `Settings`.
  - Includes a **3-step Zero-Friction Onboarding Guide**, clickable stat cards, 2-step confirmation on all destructive actions, and 1-click adapter presets for **Cursor, Windsurf, OpenCode, Cline, and GitHub Copilot**.

## Quick Start (v0.5.0)

```bash
git clone https://github.com/xliang-L/pcontext.git
cd pcontext

# Optional: rebuild the pure-Rust Leptos WASM Web UI (embedded into pcontext-daemon)
rustup target add wasm32-unknown-unknown
(cd crates/pcontext-ui && trunk build --release)

# Install the single Rust CLI binary (`pcontext`)
cargo install --path crates/pcontext-cli

# 1. Initialize ~/.pcontext + L0 encrypted vault (OS Keychain or passphrase)
pcontext init
pcontext vault init --keychain   # or: --passphrase "<your-passphrase>"
pcontext doctor

# 2. Zero cold start: scan existing instruction files & batch-adopt local skills
pcontext scan --workspace ~/Projects
pcontext absorb ~/.claude/CLAUDE.md --scenes coding
pcontext skill adopt --all --scenes coding

# 3. Manage rules, memories, and encrypted identity records
pcontext methodology add --title "Rust Error Handling" --body "Use thiserror in library crates and anyhow in binaries." --scenes coding --priority high
pcontext methodology edit rust-error-handling --priority critical
pcontext vault add-record cn-identity --kind identity --label "Legal Identity" --scenes life-admin --policy ask-each-time --field full_name="..." --field phone="..."
pcontext vault add-asset  cn-id-front ./id_front.jpg --label "ID Card Front" --scenes life-admin --policy ask-each-time

# 4. Harvest & distill recent sessions across harnesses (scrubs secrets locally first)
pcontext sync --offline          # zero-API offline mode (or configure DeepSeek/OpenAI/Magpie/Ollama in Settings)
pcontext inbox list

# 5. Selectively attach to harnesses by scene (with --dry-run, reapply, and clean detach)
pcontext attach claude-code --scenes core,coding --vault deny --dry-run
pcontext attach claude-code --scenes core,coding --vault deny
pcontext attach codex       --scenes core,coding --vault deny
pcontext attach antigravity --scenes core,coding --vault deny
pcontext attach dsh         --scenes core,life-admin --vault ask-each-time
pcontext reapply            # re-project all bound harnesses after editing context or skills

# 6. Launch authenticated Web Control Center or Tauri v2 Desktop & Menu Bar App
pcontext web                                                   # opens http://127.0.0.1:4720 with one-click session auth
cargo run --manifest-path apps/pcontext-desktop/Cargo.toml     # native Tauri v2 Desktop & Menu Bar App
```

## Architecture & Docs

- **[RFC-0001: System Architecture](./docs/RFC-0001-architecture.md)** — Four-layer storage model, Scene compiler, L0 Vault cryptography & JIT approval protocol, cross-harness distillation pipeline, and unified Rust Cargo workspace layout.
- **[Harness Adapters Specification](./docs/HARNESS-ADAPTERS.md)** — Exact wiring, surgical edit rules, session harvesting paths, and rollback guarantees for Claude Code, Codex, Antigravity, DeepSeek Harness (`dsh`), and custom `adapter.toml` definitions.

## Roadmap

- [x] **V0.0 · Design & RFC** — Core architecture RFC, security model, and 4-harness adapter specification.
- [x] **V0.1 · Rust Core + Static Mounting + Scoped MCP** — Cargo workspace, Scene DAG compiler, surgical `attach`/`detach` + `--dry-run`, declarative `adapter.toml`, SQLite FTS5 search, and scoped stdio MCP server.
- [x] **V0.2 · Encrypted Vault + Daemon + Web & Desktop App** — `pcontext-vault` (XChaCha20-Poly1305 + Argon2id / OS Keychain + encrypted ID assets + TTL auto-zeroize + audit log), `pcontext-daemon`, Leptos 0.7 WASM Web UI, and Tauri v2 Menu Bar Desktop App.
- [x] **V0.3 · Cross-Harness Session Distiller + Review Inbox** — Incremental harvesters (incl. `dsh` native Rust `zstd` decoder and T3 Code Antigravity paths), local secret scrubber, dual offline + LLM distillation.
- [x] **V0.4 · Agent Files Workbench, External Skills Radar & Auto-Sync** — Global + workspace radar, split-section Diff editor, auto-deduplicate, Backup Time Machine restore, secret-scrubbed Reverse Absorb, and Route Check diagnostic.
- [x] **V0.5 · Security Hardening, Full CRUD & Streamlined IA** — Per-boot 256-bit session token auth (blocking unauthenticated local shell bypass & foreign localhost origins), Vault idle auto-lock & locked-vault wake notifications, Out-of-Sync detection + 1-click Reproject All (`pcontext reapply`) & auto-reproject, MCP binding hot-reload, CJK-aware token estimation, full CRUD + Archive + reference-protected scene delete + 2-step destructive confirmations, batch Inbox & Skills Radar actions, 1-click Cursor/Windsurf/OpenCode/Cline/Copilot presets, and redesigned 6-tab bilingual Console with 3-step onboarding.
- [ ] **V0.6 · Biometrics & Multi-Device Ecosystem** — macOS TouchID biometric unlock/approval, encrypted single-file migration bundle (`.pctx.enc`), external vault bridges (1Password / Bitwarden CLI), hybrid semantic + FTS retrieval, and automated GitHub Releases (`.dmg` + prebuilt CLI binaries).

## Status

🚀 **v0.5.0 Implemented & Verified** — Session-hardened daemon, L0 JIT Vault with auto-lock, hot-reloading MCP, full CRUD across all layers, Out-of-Sync reprojection, Agent Files Workbench, 6-tab bilingual Leptos WASM UI, and Tauri v2 Desktop & Menu Bar App are live and verified.

## License

[MIT](./LICENSE) © 2026 xliang-L
