# PContext user guide

[Home](../README.md) · [简体中文指南](GUIDE.zh-CN.md) · [Adapter reference](HARNESS-ADAPTERS.md) · [Testing and packaging](TESTING.md)

This guide covers **0.6.0-rc.2**. If you already use PContext, read [Upgrading](#upgrading) first.

## Try before connecting your tools

The default demo uses prepared examples. To try real inference, [use a signed-in client](#use-an-installed-cli) or watch the [44-second local model recording](media/local-model-zh.mp4) in Chinese.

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

Sync skips complete rules already in your own text. Rules that exceed the budget stay in the library in full. You can preview a linked global instruction file if its target has a recognized name and is in a registered workspace or a non-hidden path under your home directory. Edit the original file to make changes.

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

## Customize scenes

Use a **Travel photography** scene for your photo tools and a **Writing** scene for your editor. Both can inherit shared preferences while keeping their own skills and private access settings.

1. Open **Scenes → New scene** and enter a name. Names can use any language. You can also create a scene from a tool card or while editing a rule, skill, vault item or personal memory. The underlying draft stays open.
2. Select parents to inherit their rules and skills. Deselect all parents for an independent scene. Private access never passes through inheritance and starts disabled. Models may receive scene names and descriptions during extraction, so keep sensitive details out.
3. Assign the scene to your content. In **Workspace**, select it on the intended tool, preview and apply. Creating a scene never mounts it or grants access automatically. [Tool, scene and item permissions](#privacy-and-the-vault) apply to private content.
4. Use **Edit** to rename a scene or adjust its parents, budget or access limit. To choose a CLI ID, open **Advanced** during creation. Renaming preserves the ID and existing mounts. Sync any affected instruction files when prompted.
5. **Delete** checks for links first. Reassign the listed content or disconnect the associated tools before confirming. Private records appear as counts only. No content is moved or deleted. You can remove the software and personal presets. The base scene `core` can be renamed and is always retained.

**Help the model route suggestions.** Describe your travel photography scene with a scope such as “shooting checklists, camera settings and editing preferences.” Only available scenes are offered. For JSON-only model APIs, long IDs get temporary short handles that map back exactly. With second review enabled, the reviewer also checks whether a suggestion fits the custom scene. This can use an extra model call. Check the scene in the inbox before approving.

The CLI can generate an ID with `pcontext scene add --name "Travel photography" --inherits core`. The example below chooses a specific ID, renames the scene, clears its parent and removes it while unused. Pass `--scenes` explicitly to commands whose original preset you removed.

```sh
pcontext scene add travel --name "Trip photos" --inherits core
pcontext scene edit travel --name "Film photography" --clear-inherits
pcontext scene list
pcontext scene delete travel
```

Removing a scene from a tool removes its vault grant as well. Select it explicitly when granting access again. The CLI accepts a subset of directly mounted scenes via `--vault-scenes`. For an existing `travel` scene, try `pcontext attach codex --scenes core,travel --vault metadata-only --vault-scenes travel --dry-run`.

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
| Review local actions | **Settings → Recent operations** or `pcontext activity --json` shows timestamps, outcomes, durations and counts for the last 200 operations on this device. The log excludes messages, paths and credentials. |
| Copy a skill | `pcontext skill adopt --source "$HOME/.claude/skills/review" --scenes coding` leaves the source independent. Sync reuses equivalent directories and links and flags differing content. Bulk takeover skips external links and differently named directories. These can still be copied. |
| Link a source back to the library | Add `--take-over` to the previous command. PContext moves the original under `runtime/backups/skill-sources/` before linking it. Existing library contents win unless you explicitly select `--overwrite`. |
| Update or release a skill | `pcontext skill edit review --body-file ./review.md` keeps extended metadata and scripts. `pcontext skill release "$HOME/.claude/skills/review"` restores the original source. Detach also attempts to restore managed sources. |
| Preview with a configured local model | `pcontext sync --offline --from codex,dsh --max-sessions 1 --dry-run` samples one session per source. Omit `--dry-run` to queue changes and advance progress. `--rescan` includes unchanged files while retaining review decisions. |
| Review new or changed rules | Use `pcontext inbox list`, then `inbox approve <candidate>` or `inbox dismiss <candidate>`. Add `--update <old-id>` to keep the original ID, or `--supersede <old-id>` to archive the original and create a successor. Similarity suggestions require a human decision. |

The default `coding` and `life-admin` scenes inherit `core`. Only put shared information in `core`. Static instructions use estimated token budgets per scene and tool. Items omitted from the static file may still be retrieved through authorized MCP tools. Check project diffs before committing any rules to a shared repository.

## Distill with a model

### Try a single passage

1. Run `pcontext web` outside the demo. You can [start directly from a connected tool](#use-an-installed-cli). For a default, choose Codex CLI, Claude Code, Antigravity, MLX, Ollama or a compatible API under **Settings**. Enter the base URL and model name for an API. For a CLI, the model name is optional. Test the connection, enable distillation and save. The test sends one short message. Actual extraction also requires JSON output.
2. To store a preference privately, unlock **Vault** first. Go to **Review Inbox → Try a passage**. Check the model, endpoint and input before selecting **Send and preview**. The model receives only your text and the scene catalog for this trial. Keep secrets out.
3. Compare each suggestion with the original quote. **Save privately** encrypts a memory's title and body in the vault, with tool access denied by default. It bypasses the inbox. Uncheck suggestions you do not want.
4. **Queue for review** writes checked suggestions and quotes to the local plaintext inbox. Review, edit, approve or dismiss each suggestion. The server keeps a single preview in memory for up to ten minutes. Generating another preview replaces it.

### Use real sessions

Codex scans filter injected AGENTS.md instructions and environment blocks while keeping user requests that follow them in the same message.

Manual distillation defaults to **All sessions**. Check both the source and the model before confirming. PContext works through the selected history in batches of 20 files, including archived Codex sessions. To try a smaller sample, select 1, 5 or 20 recent sessions or pass `--max-sessions 1`. Scheduled scans still require opt-in and process at most one changed session through a connected tool, or 20 per source in other modes.

Long sessions are processed chronologically in windows of at most 80 whole user messages and 14,000 bytes. Up to four short messages at the end of a window may serve as context for corrections or withdrawals. They become eligible evidence in the next window. Assistant replies and locally flagged messages are skipped. If a single instruction exceeds the byte budget, the scan warns and skips it and preceding unprocessed messages to avoid applying a preference that may have been withdrawn. [Reader limits](HARNESS-ADAPTERS.md) also apply.

Each successful window saves progress. Run again to resume after a stop or failure. Unchanged files are skipped and appending only assistant replies does not trigger model extraction. Only new user messages are processed on append. A full backfill rechecks legacy file-only cursors once. Rewritten, rewound or moved files may be processed again. **Reprocess existing messages** or `--rescan` explicitly revisits the selected history while retaining previous review decisions.

Suggestions need an exact quote and a concrete effect on a future task. The model should return no suggestions when it finds no reusable preference, project rule or repeatable workflow. Independent review assesses usefulness when enabled. Otherwise the first model call makes that decision. Incomplete validation leaves the window available for retry. Check suggestions before approving them because a matching quote does not guarantee correct interpretation.

Session scans save suggestions and quotes in the local **plaintext inbox**. Longer histories may require many model calls. CLI `--dry-run` still sends messages to the model but saves no proposals or progress.

<details>
<summary>Reproduce the local model demo on an Apple silicon Mac</summary>

The recording used MLX LM and `mlx-community/Qwen3-4B-Instruct-2507-4bit`. In an isolated Python environment with MLX LM installed, start the server below. The first download requires network access and about 2.3 GB of storage.

```bash
mlx_lm.server --model mlx-community/Qwen3-4B-Instruct-2507-4bit   --host 127.0.0.1 --port 8080
```

Choose the MLX preset with `http://127.0.0.1:8080/v1` and `default_model`. Adapt the port and model to your running server. To preview recent sessions from an initialized profile, you can also use another terminal.

```bash
PCONTEXT_LLM_BASE_URL=http://127.0.0.1:8080/v1 PCONTEXT_LLM_MODEL=default_model pcontext sync --use-env --offline --from codex --max-sessions 1 --dry-run
```

`--use-env` reads the provider environment for this invocation. `--offline` requires a loopback URL. Redirects are disabled. Check that the local service itself does not forward data elsewhere. Use `Ctrl+C` to stop the model server.

</details>

### Use an installed CLI

[Watch a 39-second trial](media/connected-tools-zh.mp4) in Chinese. Antigravity extracted and independently checked a sample release rule in about 55 seconds. The recording speeds up the wait by 8× and shows the rule in a temporary Codex instruction file.

**Try without connecting your own library.** Double-click **PContext 工具提炼体验.command** in the extracted macOS package or run `pcontext demo --with-tools`. Choose a client you have signed into. Only sending a passage calls a real model. The trial uses disposable connections and instruction files. Session scans, project paths and API settings stay disabled. End the demo or press Ctrl+C for cleanup. Your client or its provider may retain its own records.

**Try it once.** Open **Workspace** and choose **Distill with tool** on a connected card. Check the destination, scenes and sample. Only **Send and preview** starts a model call. Your default API, scheduled scans and session history stay untouched. Use **Queue for review → Review now** and expand **View evidence** on each suggestion.

> Try “For every release of this project, verify the database backup can be restored and assign a reviewer. Format today’s report for me.”
>
> Check whether the model kept just the lasting rule. The `coding` scene defaults to project scope for suggestions from a connected tool. When the project is unknown, enter its absolute directory in your regular library. Leave it blank and choose **Save locally** to keep it out of tool context until you assign a project under **Experience**. Choose **Share across projects** explicitly before approving and syncing a rule for all projects in the selected scenes.

**Connect your client.** PContext starts a separate request in a temporary directory and reads the final structured result. It leaves the chat you have open alone. Install and sign in to the corresponding client first. A detected executable does not confirm account access. Use the connection test in **Settings**.

| Destination | Executable | Test after connecting |
| --- | --- | --- |
| [Codex](https://developers.openai.com/codex/noninteractive/) | `codex` | `pcontext distill --via codex --test` |
| [Claude Code](https://code.claude.com/docs/en/cli-reference) | `claude` | `pcontext distill --via claude-code --test` |
| [Antigravity](https://antigravity.google/docs/cli/headless/) | `agy` or T3’s active installation | `pcontext distill --via antigravity --test` |

**Set a default.** Select the tool and **Use this connection** in Settings. Available scenes include inherited ones. Review scheduling after changing the destination. You can see elapsed time and the current step. Choose **Stop**, leave the inbox or reload the page to cancel a running tool request. Disconnecting stops work through that connection and invalidates its pending preview. Stopping cannot retract material already sent or remove suggestions from earlier completed sessions. Antigravity may retain a task history.

**From a terminal.** `--via` requires an active connection. `--provider` runs a standalone client independently of connection scope. Both affect only the current command. The first example sends sample text. The second sends the most recent changed Codex session to a connected Claude Code client. Check the destination before sending real material. A connected tool accepts one source at a time, defaulting to its own sessions.

```bash
printf '%s\n' 'For project reports, always lead with the result and give the evidence.' | pcontext distill --via codex
pcontext sync --from codex --via claude-code --max-sessions 1 --dry-run
```

- The CLI receives material on stdin in a temporary directory. PContext does not read or copy the CLI’s login files. The client uses its own authentication environment or login, may send content to its provider and may consume quota. Codex ignores user configuration during extraction. Claude Code uses safe mode. Test custom aliases and provider routing before use. `--offline` accepts a loopback model endpoint only.
- Independent review starts enabled when selecting a CLI. Upgrading an existing API profile does not enable additional requests. Toggle this in Settings or pass `--review true`. When a call produces suggestions, a second request gives the same model the original filtered material and proposed entries to check against each other. If the verdicts are incomplete, nothing from that response is saved. Verify the source, scope, exceptions and any changed commands before approving.
- A failed call never falls back to another provider. Check the CLI version, login, model name and quota. `--dry-run` still invokes the provider. It leaves the inbox and scan progress alone.

## Task-aware recall

Run `pcontext demo`, open **Experience** and preview the prefilled production release request. It matches the sample release checklist. The demo uses temporary tools and a disposable profile.

[See the matching release checklist in the Chinese demo](media/recall-demo-zh.png).

1. In your regular library open **Workspace → Configure** for Codex or Claude Code, select the scenes, enable **Task-aware recall**, save and restart the host. In Codex, inspect new or modified handlers with `/hooks` and trust the ones you intend to run. PContext does not approve hooks. Configured hooks still need to be loaded by the host.
2. Check new entries in **Review Inbox**. Coding lessons from known repositories default to that project. Assign a local absolute directory when a repository has moved, is unavailable, or the conversation spans multiple repositories. Explicitly remove the project restriction to share a lesson in the selected scenes.
3. In **Experience**, pick a connected tool and project, then preview a real task. Check the match reason and the text that would be delivered. A preview stays local and does not affect counters. Adjust the trigger, exceptions and up to six alternative phrases. Reapply to refresh files and skill links. Open sessions may retain previously provided context.
4. At prompt submission and before supported actions, the host can receive up to three relevant entries within about 900 tokens. A long entry is a reference. Use the indicated `--detail` command in the original project to read the current revision. Scope, permissions and version are checked again. Session records expire after a day and reset on context compaction. High-priority shared constraints still use the static budget. Project-only content stays out of global instructions, mounted skill links and global MCP search.

```bash
pcontext attach codex --scenes coding --recall true --dry-run
pcontext attach codex --scenes coding --recall true
pcontext learning list
pcontext learning tune methodology:release-check --project-dir "$PWD" --trigger 'Before release' --except 'local demo only' --cue 'go live'
pcontext recall --binding codex --cwd "$PWD" 'Can we go live?'
pcontext reapply
```

Replace `methodology:release-check` with the key from your list. The project key uses the resolved local repository directory. Linked Git worktrees share an identity. Separate repositories with the same basename have distinct identities. Reassign after a move or migration. Scope controls delivery. The same OS account can access ordinary files directly.

### Learn from completed work

Enable this separately for each tool. The binding needs a coding scene, session harvesting and permission to propose changes. Enabling recall alone does not start collecting commands.

- The workflow journal accepts allowlisted command labels with confirmed outcomes. If `npm test` failed and `pnpm test` succeeded, the review shows both events and the suggested action uses only the successful step. Raw output, arbitrary arguments, environment variables and command paths stay out of the workflow record. Unknown outcomes are skipped. Completed Codex session events can supply missing exit statuses during sync.
- The next manual or scheduled distillation sends these labels and outcomes to the selected provider. A process exit code cannot establish user satisfaction. These suggestions are marked **From activity** and require approval. PContext never replays the commands. When two projects have approved the same rule or procedure with identical scenes, conditions and exceptions, the user can propose sharing it. That proposal has its own inbox decision.
- **Shown** counts returned hints. Judge usefulness from actual results. Feedback affects the ranking of that exact revision with a 60-day half-life. Negative feedback or 90 days of inactivity after delivery can flag a lesson for review. Pause, resume, edit or reset it at any time. Knowledge is never deleted automatically.
- `runtime/learning.sqlite` stores local usage and up to 100 queued sequences. Only sequences from the last seven days are processed. Unfinished steps expire after an hour. Cleanup runs during later writes. Disabling workflow learning drops that binding’s queued steps. `pcontext learning clear --confirm` clears usage, feedback and queued steps, preserving the library, inbox and host-owned transcripts.

```bash
pcontext attach claude-code --scenes coding --recall true --learn-workflows true
pcontext attach claude-code --scenes coding --learn-workflows false
pcontext attach claude-code --scenes coding --recall false
```

The last command removes the managed handlers while keeping the tool attached. Run `pcontext detach claude-code` to disconnect it. Other handlers are preserved.

## Personal memories

“I learned to make dumplings with my grandmother in Yangzhou” belongs in a private timeline. “Give ingredient quantities in grams” can become a reusable instruction in the review inbox. The two have separate search, review and save flows.

**Take a tour.** Open **PContext 个人记忆体验.command** in the extracted macOS folder or run `pcontext demo --memories`. The disposable profile has five fictional experiences, four places, three AI-generated photos and one pending example. Open **Places → 上海**, select a year, browse the album with the arrow keys and open the related memory. Inspect a suggestion under **Review**. Switch tools in **Personal vault** to see how each permission level changes the directory.

The trial uses temporary scenes and instruction files. It does not import your profile or sessions. Confirming a send uses the selected client's real account and may consume quota. Use only fictional material in the trial. Choose **End demo** and confirm to remove the temporary profile.

For a running local model, choose a keyless loopback endpoint for this trial. Use the server’s actual model name and address. This mode does not load API keys or invoke other model clients.

```bash
pcontext demo --memories --local-model default_model --local-endpoint http://127.0.0.1:8080/v1
```

### Record, extract and revisit

1. **Record an experience.** In your regular profile, open **Personal memories** and create or unlock the vault. Choose **New memory**. Add a place, companions, a story and tags. A year or month is enough if the day is unknown. You can leave the date blank. The default is **Only me**.
2. **Add photos.** Attach up to eight JPEG, PNG or WebP photos per memory, 12 MiB per photo and 24 MiB of new photos per save. A copy from the vault is independent of the source. A valid original EXIF capture date is an optional suggestion. PContext does not scan photo libraries, infer locations or send pictures to a model. Originals can contain camera metadata including location. Thumbnails omit it.
3. **Extract experiences.** Paste a passage or open **Choose messages from a connected tool**. Read a supported, enabled source locally, up to eight recent sessions and up to 24 eligible user messages per session. This leaves the ordinary sync cursor unchanged. Select messages, replace the input and edit before sending. Keep credentials out.
4. **Review the recipient and text.** Choose a connected Codex, Claude Code or Antigravity client, or configure a compatible model API. A passage is limited to 24,000 bytes. A model proposes up to six events and a second call checks them. Plans, secondhand stories, retractions and work instructions should be excluded. Models can miss or misinterpret facts. Compare the original quote, edit or add photos and save each suggestion individually. Manual entry works without a model. There is no keyword extraction fallback.
5. **Create a recap.** Optionally filter by place or year. Select 1–20 saved experiences and check exactly which titles, dates, places, companions and stories will be sent. Split large sets to stay within the 24,000-byte structured input limit. The model names themes and picks source sentences. The app quotes one sentence per selected memory and links each numbered reference. Missing, duplicated, invalid or rejected references stop generation. Saved recaps are independent snapshots. Later edits and deletions of their sources leave their text unchanged.

A recap requires a one-time confirmation even when the owner selects private entries. This leaves future Agent permissions unchanged. A client handling saved text must have a direct connection and requests enabled for every selected scene. Photos, tags, evidence quotes and record IDs stay out of the recap payload. The receiving client or provider may retain the submitted text.

Personal extraction runs only on request. Unsaved previews expire after ten minutes, on a new successful generation or on lock. Locking closes the private views, stops a native extraction and prevents further verification. Use **Stop** to discard the current operation. Previously sent text cannot be recalled. **Ordinary session collection has a separate switch.** If enabled on the same source, it can still transmit filtered user messages from that session to its configured model. Disable ordinary collection for sensitive sources.

### What a tool can see

Open **Personal vault → What a tool can see**, select a tool and expand **Preview tool instructions**. PContext puts the permitted categories, counts, requestable counts and usage directions in managed instructions and MCP initialization. The directory omits labels, field values, locations, dates, stories, quotes and photographs. Each host controls how it loads instructions. Sync in **Workspace** after changes and restart the client if needed. Static instructions reflect the last sync and may be shortened for a small token budget. MCP checks current grants.

| Agent task | Operation and boundary |
| --- | --- |
| Discover capabilities | `pcontext_scenes` returns current grants and category totals. Private, pending and out-of-scope records do not count. |
| Use a general vault item | `pcontext_vault_list` returns permitted metadata only. `pcontext_vault_request` needs an item ID, reason and requested fields or attachment flag. Each release requires owner approval. |
| Recall a life event | `pcontext_moments_request` supplies a directly connected scene, literal query such as “Dali” and reason. The owner can select up to three results for that request. It expires in 90 seconds. Only the selected titles, dates, places, companions and stories are returned. |
| Propose an experience | `pcontext_moments_propose` supplies a scene, title and story. It requires proposal rights and permission to ask. The encrypted suggestion is private by default and awaits review before appearing on the timeline. |

A personal memory can be private, counted only or available by request. To request text, the tool, the directly connected scene and the entry must all permit requests. Keep the regular console open and the vault unlocked. Denial, timeout, lock, editing a requested entry or revoking access prevents release. Queries match titles, dates, places, people, tags and stories locally. Keep any returned private facts out of persistent instructions.

## Privacy and the vault

- The default home is `~/.pcontext`. Work preferences, rules, skills, ordinary candidates and projected instructions are local plaintext. Personal memory titles, dates, places, people, stories, tags, evidence, originals and thumbnails are encrypted. Record IDs, revisions, scenes, grants and review status are local metadata. Vault fields and attachments are encrypted. Labels, field names, scenes and local audit details can be stored as plaintext metadata. Keep secrets out of names.
- Models and background scans are disabled by default. When enabled, the provider receives user messages and scene descriptions. Local filtering can miss private data. Remote APIs may charge for requests. Store a key using the OS credential service or name an environment variable. Set the scheduled scan interval to zero to turn it off.
- **Vault → Add item** handles passwords, images and PDFs, personal preferences and custom fields. The UI accepts PNG, JPEG, WebP and PDF attachments up to 16 MiB each. New items are private by default. Legacy identity records remain readable. Labels, field names, scene names and legacy filenames may be visible to tools allowed to list the catalog.
- Set a scene limit in **Scenes**, choose direct scenes and vault grants in **Workspace → Configure**, and set each item's policy. All three limits apply to each access path. If an item belongs to multiple scenes, any authorized direct path may grant access. Check the tool list on the item. Inherited scenes never grant vault access. Catalog-only tools cannot read fields. An approved request is checked again before data is delivered.
- `pcontext vault init` uses a hidden interactive prompt. Alternatively, `pcontext vault init --keychain` requires an available native credential service. `pcontext vault add-record demo --label Demo --field account` and `pcontext vault edit demo --field account` prompt without echoing values. Avoid putting credentials in command arguments or logs.
- `pcontext vault reveal demo --field account` displays plaintext on your terminal. Piping also requires `--allow-non-tty`. Tool bindings default to deny. Set `--vault metadata-only` or `--vault ask-each-time` explicitly. Individual approvals require a running service and cover only requested fields or attachments. Expiry cannot retract copies or guarantee physical erasure.
- The console binds to loopback. Reserve `daemon --show-token` for trusted local integrations. Programs running under your OS account can launch the console and read local files. Treat those programs as trusted. Local audit history is editable by the account owner.

## Backup and migration

Select **Include the vault, personal memories and photos** to move them. Verify the separate memory and photo counts. The memory total includes pending suggestions and saved recaps.

1. On the old computer, unlock the vault if you want to include it, then open **Transfer**. Set a separate passphrase of at least eight characters. Choose **Create transfer file**. PContext verifies the result and shows the path, usually in Downloads.
2. Copy the `.pctx.enc` file to the new machine. Keep the passphrase separate. Choose **Import from old computer** or **Transfer → New computer · Import**, select the file, enter the passphrase and inspect the counts.
3. Choose **Import and activate** on an untouched profile. The application and CLI read the imported content from `library/` under that profile. If the profile has data, modified starter scenes or bindings, restore to a separate directory and use the command shown on the results screen. The destination is checked again before activation.
4. Unlock the imported vault with the **transfer passphrase**, review scenes and reconnect tools. The source stays in place. This is a one-time copy. It does not keep computers in sync.

For explicit file and destination paths, expand Advanced or use the CLI. The directory requirement below applies to CLI restores.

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
