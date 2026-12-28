# RFC-0001: PContext System Architecture

> Historical design proposal. Some feature descriptions and security assumptions are aspirational. See the [current guide](GUIDE.md), [adapter contracts](HARNESS-ADAPTERS.md) and [verification guide](TESTING.md) for the release candidate.
>
> **Current behavior differs from the original vault proposal below.** [Personal memories](GUIDE.md#personal-memories) are encrypted separately from working preferences. [Managed instructions and MCP initialization](GUIDE.md#what-a-tool-can-see) contain an authorized category summary, counts and usage directions. Item IDs, names, values, photos, quotes and personal stories stay out of that directory. Requesting a memory requires a live owner decision.

- **Status**: Draft / Accepted for V0.1 Implementation
- **Author**: xliang-L
- **Date**: 2026-12-28
- **Target Stack**: Unified Rust (Cargo Workspace + Embedded Web UI + Tauri v2 Desktop App + Single-Binary CLI/MCP)
- **Tier-1 Harnesses**: Claude Code, Codex, Antigravity, DeepSeek Harness (`dsh`)

---

## 1. Motivation & Vision

Modern AI power users operate across multiple agent harnesses simultaneously — e.g. **Claude Code**, **Codex**, **Antigravity**, and **DeepSeek Harness (`dsh`)** — and regularly adopt newly released harnesses. Every harness currently traps four critical classes of personal state inside incompatible local silos:

1. **Sensitive Personal Identity & Credentials** (accounts, passwords, legal identity fields, ID card / passport / signature images) needed when delegating real-world registration, verification, or automation workflows.
2. **Long-Term Personal Memory & Profile** (who you are, preferences, active projects, personal context).
3. **Personal Methodology & Rules** (coding taste, decision heuristics, writing voice, recurring corrections).
4. **Portable Skills & Tool Definitions** (`SKILL.md` bundles, reusable scripts, MCP server specs).

**PContext** solves this by acting as a **local-first, sovereign Personal Context Hub** — doing for *personal context* what **Magpie** does for *model routing*:

- A single local Rust daemon (`127.0.0.1`) owns the canonical personal context store.
- Users interact through **whichever surface fits the moment**: a lightweight **native Desktop / Menu Bar App**, a **local Web UI**, a **CLI**, or **MCP**.
- PContext **harvests & distills** candidate memories, methodologies, and skills from past sessions across harnesses into a human-reviewed **Inbox**, classified by **Scene**.
- PContext **selectively mounts** chosen Scenes into any existing or brand-new harness via **surgical, non-destructive config edits + scoped MCP servers**, enforcing strict least-privilege boundaries around sensitive vault data.

---

## 2. Core Design Principles

1. **Local-First & Sovereign**: All data lives under `~/.pcontext/` (configurable via `PCONTEXT_HOME`). No cloud dependency, no vendor lock-in. Plaintext layers (L1–L3) are human-readable Markdown/TOML suitable for Git version control.
2. **Hard Security Boundary (L0 vs. L1–L3)**: Sensitive credentials, identity fields, and binary ID documents live in an encrypted **L0 Vault**, strictly separated from plaintext L1–L3 context files and **never** injected into system prompts.
3. **Scene-Scoped Isolation & Progressive Disclosure**: Every context artifact is tagged with one or more **Scenes**. Static prompt projections stay compact (token-budgeted); detailed memories, full skills, and approved vault fields are fetched lazily via MCP.
4. **Human-in-the-Loop Anti-Pollution**: Automatically distilled memories and rules land in a **Review Inbox** before entering canonical storage, preventing silent hallucination drift and context rot.
5. **Surgical, Reversible Harness Wiring**: Harness configuration files (`settings.json`, `config.toml`, `cordis.patch.yml`, `CLAUDE.md`, `AGENTS.md`, etc.) are edited surgically with managed block markers and pre-write backups. `pcontext detach <harness>` cleanly restores prior state.
6. **Unified Rust Engineering**: Core domain logic, cryptography, SQLite indexing, session decompression (`zstd`), HTTP/MCP server, CLI, desktop shell, and Web UI all live in a unified Rust workspace.

---

## 3. Four-Layer Context Model & Storage Layout

### 3.1 Conceptual Layers

| Layer | Name | Data Types | Storage & Security | Harness Exposure |
| :--- | :--- | :--- | :--- | :--- |
| **L0** | **Vault** | Accounts/passwords, API keys, legal identity records, binary assets (ID card/passport/signature images) | Encrypted SQLite/envelope + encrypted blob files (XChaCha20-Poly1305, master key in OS Keychain / Argon2id). Excluded from Git. | **Never in prompts.** Scoped metadata catalog only; retrieval requires MCP `vault_request` + JIT approval + audit log. |
| **L1** | **Profile & Memory** | Personal bio/facts, preferences, active projects, life/work constraints | Markdown + YAML frontmatter (`memories/`). Git-tracked. Indexed in SQLite FTS5. | Compact scene summary in static projection; full retrieval via MCP `context_search`. |
| **L2** | **Methodology & Rules** | Coding standards, architectural taste, writing voice, checklists, anti-patterns | Markdown + YAML frontmatter (`methodologies/`). Git-tracked. | High-priority rules compiled into static projection; detailed playbooks via MCP. |
| **L3** | **Capabilities** | `SKILL.md` bundles, reusable CLI scripts, MCP server templates | Directory bundles (`skills/`) + TOML manifests (`tools/`). Git-tracked. | Symlinked/projected into harness skills dirs + lazy loading via MCP `skill_load`. |

### 3.2 Canonical On-Disk Directory Structure (`~/.pcontext/`)

```text
~/.pcontext/
├── pcontext.toml                 # Global hub config, daemon port, LLM distiller provider config
├── scenes/                       # Scene definitions (1 TOML per scene)
│   ├── core.toml
│   ├── coding.toml
│   ├── indie-dev.toml
│   └── life-admin.toml
├── bindings/                     # Per-harness mount policies (1 TOML per harness binding)
│   ├── claude-code.toml
│   ├── codex.toml
│   ├── antigravity.toml
│   └── dsh.toml
├── adapters/                     # User/community custom declarative adapter.toml files
├── memories/                     # L1: Human-readable Markdown + YAML frontmatter
│   └── <scene-or-slug>.md
├── methodologies/                # L2: Reusable personal principles & rules
│   └── <slug>.md
├── skills/                       # L3: Canonical SKILL.md bundles
│   └── <skill-name>/
│       ├── SKILL.md
│       └── assets/...
├── inbox/                        # Unreviewed candidates distilled from harness sessions
│   └── <candidate-id>.toml
├── vault/                        # L0: Strictly encrypted, NEVER git-committed (.gitignore enforced)
│   ├── vault.enc.db              # Encrypted vault metadata & structured records
│   └── blobs/                    # Encrypted binary assets (<uuid>.age / .enc)
├── runtime/                      # Ephemeral state, rebuildable caches & logs (git-ignored)
│   ├── index.sqlite              # FTS5 + metadata search index & harvester cursors
│   ├── audit.sqlite              # Append-only vault access & config mutation audit log
│   ├── ephemeral/                # Mode 0700 dir for TTL-scoped decrypted temp files (auto-wiped)
│   └── backups/                  # Automatic pre-edit backups of external harness configs
└── .gitignore                    # Automatically ignores vault/ and runtime/
```

### 3.3 Core Schemas

#### Scene Definition (`scenes/coding.toml`)

```toml
id = "coding"
name = "Software Engineering"
description = "Engineering standards, Rust/TS conventions, debugging heuristics, and dev skills."
inherits = ["core"]
token_budget = 1800

[defaults]
vault_access = "deny" # deny | metadata-only | ask-each-time
```

#### Memory / Methodology Document (`methodologies/rust-error-handling.md`)

```markdown
---
id: meth_01j9x7k2
kind: methodology
title: Prefer typed domain errors over anyhow in library crates
scenes: [coding]
priority: high
confidence: 1.0
status: active
source:
  harness: claude-code
  session_id: "sess_abc123"
  extracted_at: "2026-12-28T07:30:00Z"
updated_at: "2026-12-28T07:35:00Z"
---

Use `thiserror` with explicit domain error enums in library crates (`pcontext-core`, `pcontext-vault`), and reserve `anyhow` for top-level binary entrypoints (`pcontext-cli`, `pcontext-daemon`).
```

#### Harness Binding (`bindings/dsh.toml`)

```toml
harness = "dsh"
profile = "default"
enabled = true
scenes = ["core", "life-admin"]

[projection]
static_instructions = true
skills = true
mcp = true
max_static_tokens = 2400

[vault]
policy = "ask-each-time" # deny | metadata-only | ask-each-time
allowed_scenes = ["life-admin"]
ephemeral_ttl_seconds = 60

[harvest]
enabled = true
auto_scrub_secrets = true
```

---

## 4. Scene Compiler & Progressive Disclosure

Mounting multiple scenes (`["core", "coding", "indie-dev"]`) must **not** dump 30k tokens into every prompt. The **Scene Compiler** (`pcontext-core::compiler`) resolves a Harness Binding into two outputs:

1. **Static Projection Payload** (bounded by `max_static_tokens`):
   - Resolves scene inheritance graph (DAG, deduplicated).
   - Includes `priority: critical | high` methodologies and concise L1 profile highlights.
   - Emits a compact **Capability & Vault Metadata Index** (only names & 1-line descriptions of deeper memories, skills, and permitted vault item IDs).
   - Includes clear instructions telling the harness to use `pcontext` MCP tools for deeper context or approved vault retrieval.
2. **Dynamic Scoped MCP View**:
   - The MCP server bound to that harness is initialized with `--binding <harness-id>` (or HTTP bearer token scoped to that binding).
   - All queries (`context_search`, `skill_load`, `vault_list`, `vault_request`) are **hard-enforced server-side** against that binding's `scenes` and `vault` policy — even if the LLM is prompt-injected into asking for a forbidden scene or vault item, the daemon rejects it before any data is touched.

---

## 5. Security & L0 Vault Architecture

Because PContext manages **accounts, passwords, legal identity records, and ID card/passport images**, security is an architectural invariant, not an afterthought.

### 5.1 Cryptography at Rest
- **Master Key Protection**:
  - Primary mode: 256-bit random Data Encryption Key (DEK) sealed in the OS native secure enclave/keychain via the Rust `keyring` crate (macOS Keychain, Windows Credential Manager, Linux Secret Service).
  - Fallback / portable mode: Argon2id KDF from user master passphrase.
- **Record & Blob Encryption**:
  - Every vault record and binary blob (e.g., ID photo JPG/PNG) is encrypted individually with **XChaCha20-Poly1305** using a unique random nonce and associated data (`item_id || version`).
  - Raw binary images never exist unencrypted on disk except inside `runtime/ephemeral/` during an explicitly approved, TTL-bounded handoff.

### 5.2 Just-in-Time (JIT) Approval Protocol

When a harness needs a sensitive field or document image (e.g., filling a developer registration form):

```text
Harness (MCP Client)             pcontext-daemon (127.0.0.1)         Desktop App / Web UI
       │                                      │                                │
       │  vault_request(item="id-front",      │                                │
       │    fields=["file_path"],             │                                │
       │    reason="Upload ID for KYC")       │                                │
       │─────────────────────────────────────►│                                │
       │                                      │  1. Verify binding policy &    │
       │                                      │     scene ownership            │
       │                                      │  2. Push SSE approval event ──►│
       │                                      │                                │  [Native Notification /
       │                                      │                                │   Menu Bar Modal /
       │                                      │                                │   TouchID Prompt]
       │                                      │◄── User clicks Approve (60s) ──│
       │                                      │                                │
       │                                      │  3. Decrypt blob to mode 0600  │
       │                                      │     runtime/ephemeral/<tok>.jpg│
       │                                      │  4. Schedule zeroize+unlink    │
       │                                      │  5. Append entry to audit.db   │
       │◄─── { path, expires_at, lease_id } ──│                                │
```

- **Timeout-safe**: If the user ignores or denies the request (default timeout: 60s), `vault_request` returns an explicit `PermissionDenied` error.
- **Zero-leak fields**: For text fields (e.g., phone number, address, password), the approval dialog displays *exact* requested field names and the requesting harness/scene before revealing anything.
- **Immutable Audit Trail**: Every request (approved, denied, or expired) is written to `runtime/audit.sqlite` with timestamp, harness ID, scene, item ID, fields, reason, and outcome.
- **Optional External Vault Bridges (V0.4)**: Pluggable `VaultBackend` trait allowing users to keep passwords in 1Password (`op`) or Bitwarden while still using PContext's scene scoping and JIT approval layer.

---

## 6. Cross-Harness Harvesting & Distillation Pipeline

To automatically summarize long-term memories, personal methodologies, and reusable skills from past sessions without leaking secrets or polluting storage:

1. **Incremental Harvesters (`pcontext-distill::harvest`)**:
   - Each harness adapter implements `SessionHarvester`, tracking per-file byte offsets / mtimes in `runtime/index.sqlite`.
   - Reads native session formats read-only:
     - Claude Code: `~/.claude/projects/**/*.jsonl` & `~/.claude/sessions/`
     - Codex: `~/.codex/sessions/` & `~/.codex/archived_sessions/`
     - Antigravity: configured brain `transcript.jsonl` directories
     - DeepSeek Harness (`dsh`): `~/.dsh/sessions/*/*` (native Rust `zstd` streaming decompression)
2. **Deterministic Secret & PII Scrubber (`pcontext-vault::scrubber`)**:
   - Runs **locally before any LLM call**.
   - Detects and redacts API keys, bearer tokens, private keys, high-entropy secrets, password assignments, and sensitive national ID / card patterns, replacing them with `<REDACTED:TYPE>`.
   - Emits a local-only `VaultHint` if a reusable credential/service reference is noticed, prompting the user to add it safely to L0 Vault instead of plaintext memory.
3. **Structured Distiller (`pcontext-distill::extract`)**:
   - Calls a user-configured LLM endpoint (OpenAI-compatible / Anthropic / DeepSeek / local Ollama via `reqwest`).
   - Produces strictly typed JSON candidates:
     - `MemoryCandidate` (durable fact / preference / project state)
     - `MethodologyCandidate` (reusable rule / lesson / workflow heuristic)
     - `SkillCandidate` (recurring multi-step procedure drafted as `SKILL.md`)
   - Performs duplicate & contradiction matching against existing SQLite FTS5 records (`Action::Create | Action::Update(target_id) | Action::Supersede(target_id)`), and assigns suggested `scenes[]`.
4. **Review Inbox (`inbox/`)**:
   - Candidates appear in both the **Web UI / Desktop App Inbox** and `pcontext review` CLI with side-by-side diff against existing entries.
   - User actions: **Approve**, **Edit & Approve**, **Re-tag Scene**, **Merge**, or **Dismiss**.
   - Approved items are committed atomically to `memories/`, `methodologies/`, or `skills/` and re-indexed.

---

## 7. Unified Rust Architecture & Magpie-Style Multi-Surface UX

Following the **Magpie** interaction paradigm — **one local loopback daemon powering a native lightweight Desktop/Menu Bar app, a browser Web UI, and a CLI** — all unified in a single Rust Cargo workspace:

### 7.1 Cargo Workspace Layout

```text
pcontext/
├── Cargo.toml                        # Workspace manifest
├── crates/
│   ├── pcontext-core/                # Domain models, TOML/MD store, SQLite FTS5 index, Scene compiler
│   ├── pcontext-vault/               # Keychain, XChaCha20-Poly1305 crypto, blob store, scrubber, audit
│   ├── pcontext-adapters/            # HarnessAdapter trait, Claude/Codex/Antigravity/DSH + adapter.toml
│   ├── pcontext-distill/             # Incremental harvesters (incl. zstd), LLM distiller, Inbox engine
│   ├── pcontext-mcp/                 # Scoped MCP Server (stdio + Streamable HTTP)
│   ├── pcontext-daemon/              # Axum 127.0.0.1 server, REST/SSE API, embedded Web UI, scheduler
│   ├── pcontext-ui/                  # Pure Rust WASM frontend (Leptos / Dioxus) shared by Web & Desktop
│   └── pcontext-cli/                 # Single binary `pcontext` (clap CLI + embedded daemon/mcp runner)
└── apps/
    └── pcontext-desktop/             # Tauri v2 lightweight native Desktop & Menu Bar app (system WebView)
```

### 7.2 Why This Multi-Surface Model Works So Well

| Surface | Binary / Entry | Role |
| :--- | :--- | :--- |
| **Local Daemon** | `pcontext daemon` (`127.0.0.1:4720`) | Single source of truth at runtime: holds unlocked vault session state, serves REST/SSE API + embedded Web UI + Streamable HTTP MCP, runs background session harvesting, brokers JIT approval requests. |
| **Desktop App** | `PContext.app` (Tauri v2, ~10–15 MB) | Menu bar tray status (active harnesses, pending Inbox count), full management window, **real-time native OS notifications & JIT vault approval popups** (with optional macOS TouchID), auto-launch daemon on login. |
| **Web UI** | `pcontext web` → `http://127.0.0.1:4720` | Exact same compiled UI bundle as the Desktop App, embedded directly in the Rust binary via `rust-embed` — works cleanly in any browser, headless server, or remote SSH tunnel. |
| **CLI** | `pcontext <cmd>` | Fast terminal control (`init`, `attach`, `detach`, `sync`, `review`, `vault`, `doctor`), scripting, and CI. |
| **MCP Bridge** | `pcontext mcp --binding <id>` | Lightweight stdio bridge (or direct HTTP MCP) attached to each harness, forwarding scoped calls to the local daemon. |

> **Frontend Technology Decision Note**: Keeping `pcontext-ui` in pure Rust (**Leptos** or **Dioxus** compiled to WASM via `trunk` / `dx`) keeps the entire repository 100% Rust with shared strongly-typed DTOs directly imported from `pcontext-core` — zero TypeScript/JSON schema drift between backend and frontend.

---

## 8. MCP Tool Surface (Exposed to Bound Harnesses)

Every tool is strictly filtered by the calling harness's active `Binding`:

| MCP Tool | Scope Policy | Behavior |
| :--- | :--- | :--- |
| `pcontext_scenes` | Always allowed (scoped) | Lists mounted scenes and active vault permission level for this harness. |
| `pcontext_search` | Scoped to `binding.scenes` | Full-text / hybrid search across L1 memories and L2 methodologies within mounted scenes. |
| `pcontext_skill_list` | Scoped to `binding.scenes` | Lists available L3 skills in mounted scenes with short descriptions. |
| `pcontext_skill_load` | Scoped to `binding.scenes` | Loads the full `SKILL.md` instructions and asset paths for a permitted skill. |
| `pcontext_memory_propose` | Allowed if `write != read-only` | Lets an agent proactively propose a new memory/methodology candidate into the human Review Inbox. |
| `pcontext_vault_list` | Hidden if `vault == deny` | Returns non-sensitive metadata catalog (`id`, `kind`, `label`, `fields[]`) for allowed scenes only. |
| `pcontext_vault_request` | Hidden unless `vault == ask-each-time` | Initiates a JIT human approval request with explicit `reason` and requested `fields`; returns approved field values or TTL ephemeral file path. |

---

## 9. Phased Implementation Roadmap

### V0.1 — Rust Core, Static Mounting & Scoped Read-Only MCP
- Workspace scaffolding (`pcontext-core`, `pcontext-adapters`, `pcontext-mcp`, `pcontext-cli`).
- `~/.pcontext` initialization, Scene & Binding TOML schemas, Markdown+YAML store, SQLite FTS5 index.
- Scene Compiler with token-budgeted static projection.
- Surgical `attach` / `detach` / `status` / `doctor` for **Claude Code**, **Codex**, **Antigravity**, and **DeepSeek Harness (`dsh`)** (with automatic pre-edit backups).
- Scoped stdio MCP server (`pcontext_scenes`, `pcontext_search`, `pcontext_skill_list`, `pcontext_skill_load`, `pcontext_memory_propose`).

### V0.2 — Encrypted L0 Vault, Local Daemon & Magpie-Style Web + Desktop App
- `pcontext-vault`: OS Keychain master key, XChaCha20-Poly1305 record & binary blob encryption, `ephemeral/` TTL auto-wipe, `audit.sqlite`.
- `pcontext-daemon`: Axum `127.0.0.1` server, REST/SSE API, embedded Web UI, JIT approval broker.
- `pcontext-ui` + `apps/pcontext-desktop` (Tauri v2): Scene & Harness Binding dashboard, Vault Manager (including encrypted ID photo upload/preview), and live JIT Vault Approval popup + Menu Bar tray.

### V0.3 — Cross-Harness Session Distillation & Review Inbox
- `pcontext-distill`: Incremental harvesters for Claude Code, Codex, Antigravity, and DeepSeek Harness (`dsh` zstd JSONL).
- Deterministic secret/PII scrubber prior to LLM calls.
- Pluggable LLM extraction (Memory / Methodology / Skill / VaultHint), dedup/conflict detection, auto Scene classification.
- Visual Review Inbox in Web UI / Desktop App + interactive CLI `pcontext review`.

### V0.4 — Extensibility & Ecosystem
- Declarative `adapter.toml` loader & community adapter directory.
- Optional local vector embeddings for hybrid semantic + FTS5 recall.
- External vault backends (1Password CLI / Bitwarden).
- Optional end-to-end encrypted multi-device sync.
