<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/wordmark-dark.svg">
    <img src="docs/media/wordmark-light.svg" width="100%" alt="PContext">
  </picture>
  <p><strong>个人 Context 留在本地，换个 AI 也能接着用。</strong></p>
  <p>
    <a href="README.md">English</a> &nbsp;·&nbsp;
    <a href="#快速试用">快速试用</a> &nbsp;·&nbsp;
    <a href="docs/media/connected-tools-zh.mp4">39 秒工具实录</a> &nbsp;·&nbsp;
    <a href="#个人记忆">个人记忆</a> &nbsp;·&nbsp;
    <a href="#工具与权限">工具目录</a> &nbsp;·&nbsp;
    <a href="docs/GUIDE.zh-CN.md">使用指南</a>
  </p>
  <p>
    <img src="docs/media/badge-stack.svg" alt="Rust + Tauri v2">&nbsp;
    <a href="LICENSE"><img src="docs/media/badge-license.svg" alt="MIT 许可证"></a>
  </p>
</div>

你在 Claude Code 里纠正过一次发版流程。下周换到 Codex，怎样让它也记得 **先验证备份，再请同事复核**？

PContext 把你确认的偏好、规则和技能保存在本地。给两个工具挂载同一个研发场景，发版要求就能一起更新。去过的地方、拍过的照片和人生节点则留在加密的个人记忆里。你决定什么可以共享，逐渐积累自己的 **Context 壁垒**。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/console-zh-dark.png">
  <img src="docs/media/console-zh-light.png" width="100%" alt="工具与挂载。编程工具共享 coding 场景，个人事务单独授权。">
</picture>

## 快速试用

用 [Rust 与 rustup](https://rustup.rs/)、系统 C/C++ 编译工具和 Bash，在仓库根目录执行下列命令。首次构建会联网准备前端工具和依赖。

```bash
./scripts/build.sh
./target/release/pcontext demo
```

打开 **提炼收件箱**，审核示例「发布检查」，回到 **工具与挂载** 同步，再查看两份指令文件。这个体验使用预置建议和临时工具目录，无需 API 密钥。点击「结束体验」清理示例。

**想用已登录的工具实际试一次？** 运行 `./target/release/pcontext demo --with-tools`，或双击 macOS 包里的 **PContext 工具提炼体验.command**。临时资料库从零条建议开始。只有点击发送才会调用模型。[看 Antigravity 提炼，Codex 接收](docs/media/connected-tools-zh.mp4)（等待段 8 倍速）。

要接入自己的资料，运行 `./target/release/pcontext web`。已有资料库的用户请先看[升级说明](docs/GUIDE.zh-CN.md#从旧版升级)。

## 从对话到个人 Context

> 我出差订车票时一向选直达，换乘的话至少留四十分钟。团队以后每次发布前都要验证备份，并指定复核人。今天先帮我把周报排个版。

下面是[本机 Qwen3 4B 实录](docs/media/local-model-zh.mp4)中的一组建议。它保留了换乘时间和发版要求，跳过了今天的临时任务。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/model-zh-dark.png">
  <img src="docs/media/model-zh-light.png" width="100%" alt="模型给出一条出行偏好和一条研发规则。每条都能对照原话，分别选择是否保存。">
</picture>

- **私人偏好**可以直接存入已解锁的保险库，默认仅自己可见。
- **发版要求**勾选后进入收件箱。核对原话、修改或忽略，批准后再同步给工具。
- **普通建议及引文**以明文保存在本地。密码和私密图片请从保险库直接添加。

**已经在用 Codex、Claude Code 或 Antigravity？** 在「工具与挂载」上点 **用它提炼**。看清将要发送的文字，再点「发送并预览」。工具沿用自己的登录状态，PContext 无需另填 API 密钥。每条建议都可以核对原话。

[用已挂载的工具试一段话](docs/GUIDE.zh-CN.md#用已有的命令行工具提炼) · [改用本地模型或兼容 API](docs/GUIDE.zh-CN.md#用大模型提炼)

工具的模型服务会收到所选材料，可能消耗额度。定时提炼默认关闭。

## 个人记忆

> 2025 年 4 月，我和小林在大理看了日出。明年我想去瑞士。以后汇报先写结论。

个人记忆要留下的是**那次大理日出**。瑞士是计划，汇报格式属于工作偏好。模型提炼经历、核对原话，你再决定是否配图和保存。按地点或年份找回往事，勾选几条就能生成带出处的回顾。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/memories-zh-dark.png">
  <img src="docs/media/memories-zh-light.png" width="100%" alt="个人记忆时间线，按年排列的经历、地点、同行人和照片，右侧可查看授权状态。">
</picture>

**直接试用** `./target/release/pcontext demo --memories`，或双击 **PContext 个人记忆体验.command**。浏览示例不调用模型，确认发送后才使用所选客户端。

打开「个人保险库」，切换工具预览它收到的指令。常驻目录只列授权类别、数量和用法。即使 Agent 可以申请个人记忆，仍须由你勾选本次可发的文字。照片和原话不会随记忆申请交付。

[看本机模型实录](docs/media/personal-memories-zh.mp4) · [记录与提炼](docs/GUIDE.zh-CN.md#个人记忆) · [逐次授权](docs/GUIDE.zh-CN.md#工具能看到什么)

## 下次做同类任务时

在「经验与调用」输入“准备上线，帮我核对一下”。PContext 会列出当前工具和项目能用的经验，解释匹配原因，展示助手会看到的内容。这一步只在本机运行，不调用模型。

- **只对这个项目生效**。在收件箱指定仓库。其他仓库即使同名也读不到这条经验。
- **按需提醒**。Codex 和 Claude Code 可分别开启提问前、操作前的匹配。每次最多 3 条，同一会话去重。
- **根据结果调整**。标记有用或不合适，修正触发词、例外和适用范围。相同做法在两个项目都得到批准后，可以单独提议共享。

[试用动态调用和流程学习](docs/GUIDE.zh-CN.md#按任务调用经验)

## 工具与权限

内置 **53 个工具及版本配置**，其中 **21 个支持读取本地会话**。各工具的指令、技能和 MCP 接入方式不同。按名称或 ID 搜索，写入前预览差异。详见[完整工具目录和路径](docs/HARNESS-ADAPTERS.md)。

| 你想共享的内容 | 放在哪里 | 谁能使用 |
| --- | --- | --- |
| 回答问题先给结论 | 通用场景 `core` | 默认继承它的研发与个人事务场景 |
| 发版检查与 `SKILL.md` | 研发场景 `coding` | 接入该场景的工具 |
| 图片、密码、生活偏好 | 个人保险库 | 默认仅自己可见。可按场景开放目录或允许逐次申请 |

**保险库权限单独授予。** 工具须直接挂载相关场景。工具、场景和单条资料共同限制访问，父场景的保险库授权不会自动继承。更改后可在资料下方查看实际可见的工具。

<details>
<summary>用命令行添加规则并预览接入</summary>

```bash
./target/release/pcontext methodology add --id release-check --scenes coding \
  --title "发布前检查" --body "每次发布前验证备份，并指定复核人。"
./target/release/pcontext attach codex --scenes coding --dry-run
./target/release/pcontext attach claude-code --scenes coding --dry-run
```

确认路径后去掉 `--dry-run` 才会写入。更改资料后用 `pcontext reapply` 重新同步。执行 `pcontext detach codex` 可移除该工具的托管内容。

</details>

## 换一台电脑

1. 旧电脑打开 **备份与换机**，需要携带保险库时先解锁。设置换机口令，生成并自动校验一个 `.pctx.enc` 文件。
2. 把文件复制到新电脑。在 PContext 里选择 **从文件迁入**，输入口令，核对资料数量。
3. 空资料库可以直接启用。已有数据时会恢复到独立目录。工具授权和模型密钥留在原电脑，新电脑按需重新接入。

[迁移范围与命令行用法](docs/GUIDE.zh-CN.md#备份校验和迁移) · [隐私与安全边界](docs/GUIDE.zh-CN.md#隐私模型和保险库) · [测试与打包](docs/TESTING.md) · [MIT 许可证](LICENSE)
