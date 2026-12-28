<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/wordmark-dark.svg">
    <img src="docs/media/wordmark-light.svg" width="100%" alt="PContext">
  </picture>
  <p><strong>Keep your personal context when you switch AI tools.</strong></p>
  <p>
    <a href="README.zh-CN.md">简体中文</a> &nbsp;·&nbsp;
    <a href="#quick-start">Quick start</a> &nbsp;·&nbsp;
    <a href="docs/media/connected-tools-zh.mp4">39s tool demo</a> &nbsp;·&nbsp;
    <a href="#personal-memories">Personal memories</a> &nbsp;·&nbsp;
    <a href="#tools-and-permissions">53 profiles</a> &nbsp;·&nbsp;
    <a href="docs/GUIDE.md">User guide</a>
  </p>
  <p>
    <img src="docs/media/badge-stack.svg" alt="Rust + Tauri v2">&nbsp;
    <a href="LICENSE"><img src="docs/media/badge-license.svg" alt="MIT License"></a>
  </p>
</div>

You taught Claude Code to **verify the backup and name a reviewer before every release**. Next week you open Codex. How does that rule follow you?

PContext keeps the preferences, rules and skills you approve in a local library. Connect both tools to your coding scene and sync the rule once. Your travel preferences can stay in an encrypted vault that neither tool can see.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/console-en-dark.png">
  <img src="docs/media/console-en-light.png" width="100%" alt="PContext workspace with separate scenes for software development and personal tasks.">
</picture>

## Quick start

From the repository root, with [Rust and rustup](https://rustup.rs/), a C/C++ toolchain and Bash installed, run the following commands. The first build downloads dependencies and web tooling.

```bash
./scripts/build.sh
./target/release/pcontext demo
```

Open **Review Inbox**, update the sample release checklist, sync both tools and inspect their instruction files. This walkthrough uses prepared suggestions and temporary tool directories. It needs no API key. Choose **End demo** to clean up.

**Want to try a signed-in tool?** Run `./target/release/pcontext demo --with-tools` or double-click **PContext 工具提炼体验.command** in the macOS package. The temporary inbox starts empty. A model is called only when you send a passage. [Watch Antigravity extract a rule for Codex](docs/media/connected-tools-zh.mp4) (Chinese, model wait at 8×).

Run `./target/release/pcontext web` to start your own library. Existing users can check the [upgrade notes](docs/GUIDE.md#upgrading) first.

## From conversation to personal context

> When I travel I prefer direct trains and need forty minutes between connections. For every release, verify the backup and assign a reviewer. Format today's report for me.

Here is what a local Qwen3 4B model returned. [Watch the local model walkthrough](docs/media/local-model-zh.mp4) in Chinese. It kept the connection time and the release rule and skipped today's formatting task.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/model-en-dark.png">
  <img src="docs/media/model-en-light.png" width="100%" alt="Two model suggestions with quotes from the original passage. Review a release rule or save a travel preference privately.">
</picture>

- **Save privately** sends the travel preference straight to your unlocked vault. Its default access is **Only me**.
- **Queue for review** saves the selected release rule and its quote as local plaintext. Check the evidence, edit or dismiss the suggestion, then sync approved changes.
- Add passwords and private images directly in **Personal vault**. Keep them out of model prompts.

**Already using Codex, Claude Code or Antigravity?** Choose **Distill with tool** on its connected card, check the passage and click **Send and preview**. The installed client uses its own login. You can check each suggestion against your words before keeping it.

[Try a connected tool](docs/GUIDE.md#use-an-installed-cli) · [Choose a local model or compatible API](docs/GUIDE.md#distill-with-a-model)

Your tool’s model service receives the selected material and may count it against your quota. Scheduled scans start disabled.

## Personal memories

> In April 2025, Lin and I watched the sunrise in Dali. I hope to visit Switzerland next year. Start future reports with the conclusion.

Keep **the sunrise in Dali** on your timeline. Switzerland is a plan and the report format is a work preference. A model proposes past experiences and checks them against your words. Review each quote, add photos and save what matters. Browse by place or year and turn selected memories into a recap with links to the originals.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/memories-en-dark.png">
  <img src="docs/media/memories-en.png" width="100%" alt="A personal timeline with dated experiences, places, companions, photos and access settings.">
</picture>

Run `./target/release/pcontext demo --memories` or open **PContext 个人记忆体验.command** on macOS. Browsing the examples is offline. Only a confirmed send uses your selected model client.

Open **Personal vault** and switch tools to preview the instructions each receives. The directory includes permitted categories, counts and usage directions. You choose the text to release for each Agent request. Photos and original quotes stay private.

[Watch the local model demo in Chinese](docs/media/personal-memories-zh.mp4) · [Record and extract](docs/GUIDE.md#personal-memories) · [Approve each request](docs/GUIDE.md#what-a-tool-can-see)

## When a similar task comes up

Open **Experience** and preview “Check the production release.” See which notes fit the selected tool and project, why they matched, and what the assistant would receive. This preview runs locally without a model.

- **Keep a rule in its repository.** Select the project during review. A separate repository with the same folder name stays separate.
- **Recall when needed.** Codex and Claude Code can check for relevant notes before a prompt or tool call. They receive up to three at a time, with repeats suppressed in the session.
- **Refine the results.** Rate a suggestion, adjust its trigger and exceptions, or pause it. When two projects approve the same practice, you can propose sharing it for separate review.

[Try task-aware recall and workflow learning](docs/GUIDE.md#task-aware-recall)

## Tools and permissions

The catalog has **53 tool and edition profiles**, including **21 local session sources**. Instruction files, skills and MCP support vary by tool. Search by name or ID and preview the diff before connecting. See the [adapter and path reference](docs/HARNESS-ADAPTERS.md).

| What you keep | Where it lives | Who can use it |
| --- | --- | --- |
| Lead with the decision | Shared `core` scene | Both default scenes inherit it |
| Release checks and `SKILL.md` | `coding` scene | Tools connected to that scene |
| Images, passwords and personal habits | Personal vault | Only you by default. You can allow a directory listing or requests for individual approval |

**Vault permissions require a direct scene connection.** The tool, scene and item each impose an access limit. Vault grants never pass down from a parent scene. Each item lists the tools that can currently see it.

<details>
<summary>Add a rule and preview both connections in the CLI</summary>

```bash
./target/release/pcontext methodology add --id release-check --scenes coding \
  --title "Release checks" --body "Verify the backup and assign a reviewer before each release."
./target/release/pcontext attach codex --scenes coding --dry-run
./target/release/pcontext attach claude-code --scenes coding --dry-run
```

Check the paths and remove `--dry-run` to apply. Use `pcontext reapply` after editing the library. Run `pcontext detach codex` to remove managed content for that tool.

</details>

## Move to a new computer

1. Unlock the vault if you want to include it, then open **Transfer**. Set a transfer passphrase and create a verified `.pctx.enc` archive.
2. Copy the file to the other machine. Choose **Import**, enter the passphrase and review the item counts.
3. Activate the library on a fresh profile. Existing profiles get a separate restored folder. Reconnect tools and model credentials on the new computer.

[Archive contents and CLI](docs/GUIDE.md#backup-and-migration) · [Privacy and the vault](docs/GUIDE.md#privacy-and-the-vault) · [Testing and packaging](docs/TESTING.md) · [MIT license](LICENSE)
