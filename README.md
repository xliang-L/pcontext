<h1 align="center">
  <picture>
    <source media="(max-width: 600px)" srcset="docs/media/pcontext-small-en.svg">
    <img src="docs/media/pcontext-en.svg" width="100%" alt="PContext — Your personal context is your moat.">
  </picture>
</h1>

<p align="center">
  <a href="README.zh-CN.md">简体中文</a> &nbsp;·&nbsp;
  <a href="#try-the-demo">Demo</a> &nbsp;·&nbsp;
  <a href="docs/GUIDE.md">Guide</a> &nbsp;·&nbsp;
  <a href="docs/HARNESS-ADAPTERS.md">Tools</a>
</p>

**Take what you teach one AI tool to the next.** Your preferences, the checks you learned the hard way, the workflows you trust — that’s your **Personal Context**. PContext keeps it in a local library. You choose what each tool gets.

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: light)" srcset="docs/media/workspace-small-en-light.png">
  <source media="(max-width: 600px)" srcset="docs/media/workspace-small-en-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/workspace-en-light.png">
  <img src="docs/media/workspace-en-dark.png" width="100%" alt="PContext workspace showing Claude Code and Codex synced to the coding scene. Neither tool has access to the life-admin scene or the vault.">
</picture>

<p align="center"><em>Claude Code and Codex share a release checklist. Travel preferences stay in a separate scene.</em></p>

## Try the demo

> “Before every release, verify the backup, document the rollback plan, and **name a reviewer**.”

The checklist already covers backups and rollback. You’ve just asked Claude Code to add a reviewer. Try carrying that change over to Codex.

Run `pcontext demo` with the **0.6.0-rc.1** CLI. The demo uses temporary files. No AI tool or API key is required.

<details>
<summary>Build and run from source</summary>

Install [Rust with rustup](https://rustup.rs/), a C/C++ toolchain and Bash. From the repository root, run the following commands. The first build downloads dependencies.

```bash
./scripts/build.sh
./target/release/pcontext demo
```

[Other installation options](docs/GUIDE.md#open-the-console) · [Upgrading](docs/GUIDE.md#upgrading)

</details>

Select **EN** for English controls. The sample text is in Chinese.

1. **Review Inbox** — Expand the related release rule and choose **Update original**.
2. **Workspace** — Click **Sync All** to update both example tools.
3. **Agent Files** — Check `AGENTS.md` and `CLAUDE.md`. Both now mention `复核人` (reviewer). The travel preference stays out of both files.

<details>
<summary>See the comparison with English sample data</summary>

![PContext compares a proposed reviewer requirement with the current release checklist before approval.](docs/media/inbox-en-dark.png)

</details>

Choose **End demo** and confirm, or press `Ctrl+C` in the terminal, to remove the sample profile.

## Build your own library

Run `pcontext web` and start with something you’ve already explained twice.

- **Memory** — “Lead with the result.” Save a communication preference in the shared `core` scene.
- **Rule** — “Rehearse rollback before migrating.” Import a rule from an existing file or review a suggestion from a local session. [Preview the change](docs/GUIDE.md#try-one-rule) for one repository or several tools.
- **Skill** — Keep your review checklist with its scripts. Link the skill to your tools and [take it to a new machine](docs/GUIDE.md#backup-and-migration).

### Tools and privacy

[Built-in adapters](docs/HARNESS-ADAPTERS.md#built-in-paths) cover Claude Code, Codex, Antigravity and DeepSeek Harness. [Optional presets](docs/HARNESS-ADAPTERS.md#optional-presets) include Cursor, Windsurf, OpenCode, Cline and GitHub Copilot CLI.

Both `coding` and `life-admin` inherit `core`. Keep shared preferences there. Model integrations and background scans are disabled by default. Ordinary context files are plaintext. The optional vault encrypts field values and attachments. [Privacy and access](docs/GUIDE.md#privacy-and-the-vault)

---

[Everyday workflows](docs/GUIDE.md#everyday-workflows) · [Testing and packaging](docs/TESTING.md) · [Architecture proposal](docs/RFC-0001-architecture.md) · [MIT license](LICENSE)
