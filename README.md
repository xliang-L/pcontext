<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/wordmark-dark.svg">
    <img src="docs/media/wordmark-light.svg" width="100%" alt="PContext">
  </picture>
  <p><strong>Keep your personal context when you switch AI tools.</strong></p>
  <p>
    <a href="README.zh-CN.md">简体中文</a> &nbsp;·&nbsp;
    <a href="#quick-start">Quick start</a> &nbsp;·&nbsp;
    <a href="docs/media/local-model-zh.mp4">44s demo</a> &nbsp;·&nbsp;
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

Run `./target/release/pcontext web` to start your own library. Existing users can check the [upgrade notes](docs/GUIDE.md#upgrading) first.

## From conversation to personal context

> When I travel I prefer direct trains and need forty minutes between connections. For every release, verify the backup and assign a reviewer. Format today's report for me.

Here is what a local Qwen3 4B model returned for this passage. It kept the connection time and the release rule and skipped today's formatting task.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/model-en-dark.png">
  <img src="docs/media/model-en-light.png" width="100%" alt="Two model suggestions with quotes from the original passage. Review a release rule or save a travel preference privately.">
</picture>

- **Save privately** sends the travel preference straight to your unlocked vault. Its default access is **Only me**.
- **Queue for review** saves the selected release rule and its quote as local plaintext. Check the evidence, edit or dismiss the suggestion, then sync approved changes.
- Add passwords and private images directly in **Personal vault**. Keep them out of model prompts.

Model calls and background scans are off by default. To generate suggestions, configure a local model or a compatible API. A remote provider receives selected user messages and scene descriptions. Local filtering can miss private details. [Try a single passage first](docs/GUIDE.md#distill-with-a-model).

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
