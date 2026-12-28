<h1 align="center">
  <picture>
    <source media="(max-width: 600px)" srcset="docs/media/pcontext-small-zh.svg">
    <img src="docs/media/pcontext-zh.svg" width="100%" alt="PContext — 打造你的个人 Context 壁垒">
  </picture>
</h1>

<p align="center">
  <a href="README.md">English</a> &nbsp;·&nbsp;
  <a href="#体验示例">试用</a> &nbsp;·&nbsp;
  <a href="docs/GUIDE.zh-CN.md">指南</a> &nbsp;·&nbsp;
  <a href="docs/HARNESS-ADAPTERS.md">工具接入</a>
</p>

**把你教给一个 AI 的经验，带给下一个。** 你反复强调的偏好、踩过坑才加上的检查、磨合好的工作流程，都是你的 **Personal Context**。PContext 把它们保存在本机，由你决定每个工具可以读取哪些内容。

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: light)" srcset="docs/media/workspace-small-zh-light.png">
  <source media="(max-width: 600px)" srcset="docs/media/workspace-small-zh-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/workspace-zh-light.png">
  <img src="docs/media/workspace-zh-dark.png" width="100%" alt="PContext 工作台中，Claude Code 与 Codex 均已同步 coding 场景，未选中 life-admin，保险库保持隔离。">
</picture>

<p align="center"><em>Claude Code 和 Codex 共用一份发布清单，私人出行偏好留在生活场景里。</em></p>

## 体验示例

> “每次发布前，先验证数据库备份，记录回滚路径，**再安排一名复核人**。”

发布清单里已经有了前两项。今天你在 Claude Code 里补了第三项。试着把这条新要求同步给 Codex。

运行 `pcontext demo` 即可体验 **0.6.0-rc.1 候选版**。示例数据在临时目录里，无需安装 AI 工具或配置密钥。

<details>
<summary>从源码构建并启动体验</summary>

准备好 [Rust 与 rustup](https://rustup.rs/)、C/C++ 构建工具和 Bash，在仓库根目录执行以下命令。首次构建需要联网下载依赖。

```bash
./scripts/build.sh
./target/release/pcontext demo
```

[其他安装方式](docs/GUIDE.zh-CN.md#第一次打开) · [从旧版升级](docs/GUIDE.zh-CN.md#从旧版升级)

</details>

1. **提炼收件箱** — 展开「发布检查」的相似规则，选择「保留原 ID 更新」。
2. **工具与挂载** — 点击「一键全部同步」，把新清单交给两个示例工具。
3. **指令文件** — 打开 `AGENTS.md` 和 `CLAUDE.md`，两边都能看到「复核人」，也都没有出行偏好。

<details>
<summary>展开查看审核时的新旧规则对照</summary>

![PContext 在批准前对比新建议和原有发布清单，新增了一名复核人的要求。](docs/media/inbox-zh-dark.png)

</details>

点击「结束体验」并确认，或在终端按 `Ctrl+C`，即可清理示例。

## 从一句反复说过的话开始

运行 `pcontext web` 打开自己的资料库，先存下一条值得带到下个项目的经验。

- **记忆** — 「先讲结论，再列证据。」把沟通偏好放进共享的 `core` 场景，新接入的工具也能沿用。
- **规则** — 「数据库迁移前先演练回滚。」从已有指令文件或本地对话里提炼，审核后可以交给多个工具，也可以只写入一个项目。[写入前预览差异](docs/GUIDE.zh-CN.md#先试一条规则)
- **技能** — 把评审清单和配套脚本整理成 Skill，在多个工具间复用。换电脑时也能[备份和迁移](docs/GUIDE.zh-CN.md#备份校验和迁移)。

### 工具与隐私

[内置适配器](docs/HARNESS-ADAPTERS.md#built-in-paths)支持 Claude Code、Codex、Antigravity 和 DeepSeek Harness。另有 Cursor、Windsurf、OpenCode、Cline 和 GitHub Copilot CLI 的[可选预设](docs/HARNESS-ADAPTERS.md#optional-presets)。

`coding` 和 `life-admin` 都继承 `core`，请只在 `core` 里放共用内容。模型调用和后台采集默认关闭。普通资料以明文文件保存，可选保险库加密字段值和附件。[隐私与授权说明](docs/GUIDE.zh-CN.md#隐私模型和保险库)

---

[常用操作](docs/GUIDE.zh-CN.md#日常使用) · [测试与打包](docs/TESTING.md) · [架构草案](docs/RFC-0001-architecture.md) · [MIT 许可证](LICENSE)
