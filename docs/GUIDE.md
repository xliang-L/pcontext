# PContext user guide

[Home](../README.md) · [简体中文指南](GUIDE.zh-CN.md) · [Adapter reference](HARNESS-ADAPTERS.md) · [Testing and packaging](TESTING.md)

This guide covers **0.6.0-rc.1**. If you already use PContext, read [Upgrading](#upgrading) first.

## Try before connecting your tools

Extract the macOS package and double-click **PContext 体验.command**, run `pcontext demo` with an installed CLI, or use `./target/release/pcontext demo` after building. The browser opens a temporary example profile.

Choose **EN** in the sidebar for English controls. The sample data stays in Chinese. Look for `发布检查` (release checklist) and the new `复核人` (reviewer) step.

1. In **Review Inbox**, compare the suggested release check with its current version and keep the original ID when updating it.
2. Return to the dashboard and sync all tools.
3. In **Agent Files**, inspect the two example Codex and Claude Code files. Both receive the new review step. The personal travel preference stays outside their scope.
4. Confirm **End demo** or press `Ctrl+C` in the launch terminal. Closing a browser tab leaves the service running.

The example library and tool directories are temporary. This mode disables external folders, credentials, model settings and backups. Use sample data only. Normal shutdown removes these files.

## Open the console

- **Local macOS package** — move `PContext.app` to a stable location before attaching tools. Closing its window keeps the service available. Reopen it from the Dock or the menu bar. Right-click the menu bar icon to quit. The standalone `pcontext` CLI also includes the console. Local builds are ad-hoc signed and have no Apple notarization.
- **Installed CLI** — run `pcontext web`. It initializes a new home automatically. Keep the first terminal running. Subsequent invocations reuse the service for that home.
- **From source** — install [Rust with rustup](https://rustup.rs/), a native C/C++ toolchain and Bash. From the repository root run the following commands. The script installs the WASM target and Trunk when missing, builds the release UI and embeds the result. The first build needs network access for dependencies, including wasm-bindgen and wasm-opt managed by Trunk.

```bash
./scripts/build.sh
./target/release/pcontext web
```

Use `./scripts/build.sh --install` to install into Cargo’s binary directory or `./scripts/build.sh --desktop` for a desktop executable. On macOS, `./scripts/package-macos.sh` builds the app, CLI, a ZIP, a DMG and checksums under `artifacts/`. This requires the Xcode command line tools and Tauri CLI 2. The script uses a pinned Tauri CLI via npx if needed. Set `PCONTEXT_OUTPUT` to a fresh directory for another build.

If installing the crate directly, first run `trunk build --release --locked` inside `crates/pcontext-ui`. The release build checks for the UI. Set `PCONTEXT_CLI_ONLY=1` only for an intentional headless build.

## Try one rule

1. Use the sample rule or write one in the dashboard. Saving adds it to your library. If auto-reapply is enabled, existing bindings also update.
2. Click **Preview** to check the exact instruction file, MCP configuration, skill links, scenes and estimated token budget. You can preview before installing a tool. Confirm before applying and reload the target tool afterwards.
3. Use `⌘K` or `Ctrl+K` to search. Chinese words can match inside a sentence. Use the route check to see what a particular tool can retrieve.
4. Open **Agent Files** to inspect `AGENTS.md`, `CLAUDE.md`, `GEMINI.md` and `.mdc` files. Register a workspace, compare the managed block with your own text, review a diff, or restore a snapshot. Drafts survive file switches within the page. Save before closing or refreshing.

**Find a tool.** Search the full [catalog of 53 tools and editions](HARNESS-ADAPTERS.md#optional-presets) by name or ID. Each card lists its capabilities. Use **Add Tool** to customize paths. When using both Gemini CLI and Antigravity, keep in mind that Antigravity may also read `GEMINI.md`. For independent scopes, disable **Write instruction file** on the Gemini card or attach with `--instructions false`.

**Try a disposable profile on macOS or Linux.** This example isolates both the hub and the external tool folders. Using just `--home` changes where the library lives while adapters still address the current user’s tool directories.

```bash
BIN="$PWD/target/release/pcontext"
DEMO="$(mktemp -d)"
mkdir -p "$DEMO/.codex" "$DEMO/work/demo"
demo_pc() { HOME="$DEMO" PCONTEXT_HOME="$DEMO/.pcontext" "$BIN" "$@"; }
demo_pc init
demo_pc methodology add --id db-migration --title 'Database migration' \
  --body 'Check the backup and rehearse rollback before migrating production.' --scenes coding
demo_pc memory search backup --scenes coding
demo_pc attach codex --scenes coding --dry-run
demo_pc attach codex --scenes coding
demo_pc mcp test --binding codex
demo_pc scan --workspace "$DEMO/work"
demo_pc project attach "$DEMO/work/demo/AGENTS.md" --scenes coding --dry-run
demo_pc web --port 0 --no-open
```

The last command prints a single-use sign-in link valid for 90 seconds. Keep it private. Stop the temporary service with `Ctrl+C`.

## Upgrading

If an earlier vault is still open, make sure you have a usable backup before quitting that process. Leave the original vault directory intact if it cannot be unlocked. Initialization refuses to replace it. A credential that was never persisted cannot be recovered by the new build.

After stopping the old service, run `pcontext doctor`. Preview existing Antigravity and dsh targets with `pcontext attach <tool> --scenes <existing-scenes> --dry-run`. Use `pcontext reapply` to retain current scene and permission choices. See the [adapter reference](HARNESS-ADAPTERS.md) for the global Antigravity path change and the migration to dsh’s Cordis list format.

## Everyday workflows

The examples below use an installed CLI. Review targets and scenes before applying changes.

| Goal | Command or action |
| --- | --- |
| Find existing files and skills | `pcontext scan --workspace "$HOME/work"` remembers the workspace. `pcontext absorb "$HOME/work/demo/AGENTS.md" --scenes coding` queues handwritten rules for review. |
| Scope rules to one repository | `pcontext project attach "$HOME/work/demo/AGENTS.md" --scenes coding --dry-run` previews the diff. Omit `--dry-run` to apply. Only that file’s managed block changes. Global MCP access, vault access and skill links stay unchanged. Use `project list` and `project detach <file>` to manage it. |
| Bind a tool | `pcontext attach codex --scenes coding --dry-run` previews the plan. Omit `--dry-run` to apply. `pcontext doctor` diagnoses drift, `pcontext reapply` updates bindings and `pcontext detach codex` removes managed changes. |
| Check MCP | `pcontext mcp test --binding codex` starts the current CLI as a real stdio subprocess, checks its tool list and scene scope, inspects the projected files and prints both executable paths. Check the actual client separately after reloading it. |
| Copy a skill | `pcontext skill adopt --source "$HOME/.claude/skills/review" --scenes coding` leaves the source independent. A matching real directory will be reported as a conflict during projection. |
| Link a source back to the library | Add `--take-over` to the previous command. PContext moves the original under `runtime/backups/skill-sources/` before linking it. Existing library contents win unless you explicitly select `--overwrite`. |
| Update or release a skill | `pcontext skill edit review --body-file ./review.md` keeps extended metadata and scripts. `pcontext skill release "$HOME/.claude/skills/review"` restores the original source. Detach also attempts to restore managed sources. |
| Harvest locally | `pcontext sync --offline --from codex,dsh --dry-run` previews suggestions. Omit `--dry-run` to queue changes and advance cursors. `--rescan` includes recent unchanged files while retaining review decisions. |
| Review new or changed rules | Use `pcontext inbox list`, then `inbox approve <candidate>` or `inbox dismiss <candidate>`. Add `--update <old-id>` to keep the original ID, or `--supersede <old-id>` to archive the original and create a successor. Similarity suggestions require a human decision. |

The default `coding` and `life-admin` scenes inherit `core`. Only put shared information in `core`. Static instructions use estimated token budgets per scene and tool. Items omitted from the static file may still be retrieved through authorized MCP tools. Check project diffs before committing any rules to a shared repository.

## Privacy and the vault

- The default home is `~/.pcontext`. Memories, rules, skills, candidates and projected instructions are ordinary local files. Vault fields and attachments are encrypted. Labels, field names, scenes and local audit details can be stored as plaintext metadata. Keep secrets out of names.
- Models and background scans are disabled by default. Offline extraction runs locally. When enabled, the model receives locally filtered excerpts. Filtering can miss private details. Settings accepts a key saved through the OS credential service or an environment variable name. A connection test sends a test message. `sync --use-env` explicitly selects environment credentials for one run. Scheduled scans include all detected and permitted sources. Set the interval to zero to disable them.
- `pcontext vault init` uses a hidden interactive prompt. Alternatively, `pcontext vault init --keychain` requires an available native credential service. `pcontext vault add-record demo --label Demo --field account` and `pcontext vault edit demo --field account` prompt without echoing values. Avoid putting credentials in command arguments or logs.
- `pcontext vault reveal demo --field account` displays plaintext on your terminal. Piping also requires `--allow-non-tty`. Tool bindings default to deny. Set `--vault metadata-only` or `--vault ask-each-time` explicitly. Individual approvals require a running service and cover only requested fields or attachments. Expiry cannot retract copies or guarantee physical erasure.
- The console binds to loopback. Reserve `daemon --show-token` for trusted local integrations. Programs running under your OS account can launch the console and read local files. Treat those programs as trusted. Local audit history is editable by the account owner.

## Backup and migration

Export from Settings or use these commands. Store the separate backup passphrase safely.

```bash
pcontext export "$HOME/context.pctx.enc"
pcontext import "$HOME/context.pctx.enc" --verify
pcontext --home "$HOME/.pcontext-restored" import "$HOME/context.pctx.enc"
pcontext --home "$HOME/.pcontext-restored" status
```

Restore into a **new, nonexistent directory** under an existing parent. Verification uses a temporary location and leaves the active profile unchanged. Archives include scenes, memories, rules, skills, inbox and any initialized vault that can be unlocked. `--without-vault` excludes it. The restored vault opens with the **backup passphrase**, including when the source used the OS keychain.

Archives accept up to 512 MiB of file data and 50,000 files. Symlinks and special files are rejected. Machine-specific settings, tool bindings, adapters, OS credentials, local runtime data and file history stay on the original machine. Review the restored library before reattaching tools. Detach a tool from its previous profile before moving it to the new one.

## Development and scope

See [Testing and packaging](TESTING.md) and the [adapter reference](HARNESS-ADAPTERS.md). Touch ID approval, third-party password manager bridges and vector search remain future work.

[MIT](../LICENSE) © 2026 xliang-L
