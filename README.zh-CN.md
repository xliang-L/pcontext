<div align="center">
  <img src="docs/media/icon.svg" width="64" height="64" alt="PContext">
  <h1>PContext</h1>
  <p><strong>面向多 AI 工具的本地个人 Context 仓库</strong></p>
  <p>
    <img src="docs/media/badge-release.svg" alt="Release v0.6.0-rc.1">&nbsp;
    <img src="docs/media/badge-stack.svg" alt="Rust + Tauri v2">&nbsp;
    <img src="docs/media/badge-protocol.svg" alt="Scoped MCP">&nbsp;
    <img src="docs/media/badge-vault.svg" alt="XChaCha20-Poly1305">&nbsp;
    <a href="LICENSE"><img src="docs/media/badge-license.svg" alt="MIT License"></a>
  </p>
  <p>
    <a href="README.md">English</a> &nbsp;·&nbsp;
    <a href="#核心机制">核心机制</a> &nbsp;·&nbsp;
    <a href="#目录结构">目录结构</a> &nbsp;·&nbsp;
    <a href="#快速开始">快速开始</a> &nbsp;·&nbsp;
    <a href="#支持的工具">支持的工具</a> &nbsp;·&nbsp;
    <a href="docs/GUIDE.zh-CN.md">使用指南</a>
  </p>
</div>

同时使用 Claude Code、Codex、Antigravity、Cursor 等多个 AI 工具时，个人上下文往往是割裂的：你在某次对话里反复强调的沟通方式、踩过坑才补上的发布检查、常用的 `SKILL.md`，换一个工具或新开仓库又要重头交代；而账号密码、常用图片资料与个人生活习惯，又不适合直接写进明文提示词。

**PContext** 用来在本地（`~/.pcontext`）持续积累这些属于你个人的 Context——从日常对话中提炼值得长期保留的偏好与规则，将日常知识与加密个人资料分层管理，再按**场景**（如 `coding`、`life-admin`）同步给不同的 AI 工具。模型和工具随时可以更换，积累下来的经验始终留在本地自己手里。

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/console-zh-light.png">
  <img src="docs/media/console-zh-dark.png" width="100%" alt="PContext 本地控制台：管理多工具场景挂载、规则与技能同步及保险库隔离状态">
</picture>

## 核心机制

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/arch-zh-light.png">
  <img src="docs/media/arch-zh-dark.png" width="100%" alt="PContext 工作流：会话脱敏提炼、~/.pcontext 分层存储与按场景同步">
</picture>

- **基于原话的会话提炼与人工审阅**：只读扫描本地工具的历史会话，在调用模型前先于本机过滤密钥与敏感信息，再由你配置的模型结合用户原话提炼长期偏好、规则与技能建议。候选内容先进入「提炼收件箱」，可对照已有条目合并更新或忽略，避免临时对话污染长期资料库。
- **明文知识与加密保险库分层**：长期记忆（`memories/`）、行为准则（`methodologies/`）与便携技能（`skills/`）保存为可读的 Markdown 文件，便于直接查看或使用 Git 版本控制；密码凭据、图片资料与个人生活偏好统一存入 `XChaCha20-Poly1305` 加密保险库（`vault/`），绝不写入系统提示词。
- **场景级权限边界**：场景（如通用的 `core`、研发的 `coding`、个人事务的 `life-admin`）同时控制知识可见性与保险库权限。只挂载 `coding` 场景的编程工具既读不到 `life-admin` 的私人习惯，也无法列出或申请访问该场景下的保险库资料；授权访问需经本地服务逐次批准并记入审计日志。
- **保留手写配置的受控同步**：仅更新 `CLAUDE.md`、`AGENTS.md`、`GEMINI.md` 等文件中的 `pcontext` 托管区块，修改前自动保存快照，不覆盖原有手写规则。高优先级规则按 Token 预算静态写入，其余记忆与完整技能通过本地 MCP 服务按需检索。

## 目录结构

所有资料默认存放在 `~/.pcontext`（可通过 `--home` 或 `PCONTEXT_HOME` 指定），由同一个本地环回守护进程（`127.0.0.1`）向 macOS 桌面应用、Web 控制台、CLI 与 MCP 提供服务：

```text
~/.pcontext/
├── pcontext.toml          # 服务配置与提炼模型端点设置
├── scenes/                # 场景定义、继承关系、Token 预算与保险库默认策略 (core, coding, life-admin...)
├── bindings/              # 各 AI 工具的场景挂载配置与权限记录
├── memories/              # L1 长期记忆与个人背景 (Markdown + YAML Frontmatter)
├── methodologies/         # L2 工程规范、检查清单与经验准则 (Markdown + YAML Frontmatter)
├── skills/                # L3 跨工具复用的 SKILL.md 目录包与脚本
├── inbox/                 # 待人工审核的会话提炼候选条目
├── vault/                 # L0 加密个人保险库：密码、图片资料与生活偏好 (默认排除于 Git 外)
└── runtime/               # 本地 FTS5 检索索引、外部配置快照备份与访问审计日志
```

## 快速开始

### 1. 沙盒试用（不修改现有配置）

如果你只想先看效果，可以运行内置的隔离示例。它会在临时目录创建示例规则和两个模拟工具，不需要配置模型密钥，退出后自动清理：

```bash
./scripts/build.sh
./target/release/pcontext demo
```

> 首次从源码构建需要 [Rust (`rustup`)](https://rustup.rs/)、系统 C/C++ 编译工具和 Bash。构建脚本会自动准备 WASM 目标与前端构建工具并内嵌 Web 界面。

### 2. 建立自己的个人 Context 库

```bash
# 初始化 ~/.pcontext 并打开本地控制台
./target/release/pcontext web

# 添加长期偏好与工程规则
./target/release/pcontext memory add --id direct-style --scenes core \
  --title "沟通偏好" --body "先给已验证结论与复现命令，省略客套。"
./target/release/pcontext methodology add --id release-check --scenes coding \
  --title "发布前检查" --body "生产环境迁移前先核验数据库备份，并记录回滚步骤。"

# 先预览将写入的文件差异（--dry-run），确认后挂载到工具
./target/release/pcontext attach claude-code --scenes coding --dry-run
./target/release/pcontext attach claude-code --scenes coding
./target/release/pcontext attach codex --scenes coding
```

### 3. 吸收既有配置与换机迁移

```bash
# 扫描工作区已有的 CLAUDE.md / AGENTS.md 并将手写规则收入待审收件箱
./target/release/pcontext scan --workspace "$HOME/Projects"
./target/release/pcontext absorb "$HOME/Projects/my-app/AGENTS.md" --scenes coding

# 导出单文件加密迁移包，在新电脑校验并恢复资料库
./target/release/pcontext export "$HOME/context.pctx.enc"
./target/release/pcontext import "$HOME/context.pctx.enc" --verify
./target/release/pcontext --home "$HOME/.pcontext" import "$HOME/context.pctx.enc"
```

如需将 CLI 安装到 `~/.cargo/bin` 可执行 `./scripts/build.sh --install`；在 macOS 上打包原生 `.app` 与 `.dmg` 可执行 `./scripts/package-macos.sh`。详细用法见 [中文使用指南](docs/GUIDE.zh-CN.md)。

## 支持的工具

| 工具 | <nobr>类型</nobr> | 指令与 Skills 路径 | MCP 配置 | <nobr>会话提炼</nobr> |
| :--- | :---: | :--- | :--- | :---: |
| <nobr>**Claude Code**</nobr> | <nobr>内置</nobr> | `~/.claude/CLAUDE.md` · `~/.claude/skills` | `~/.claude.json` | <nobr>JSONL</nobr> |
| <nobr>**Codex**</nobr> | <nobr>内置</nobr> | `~/.codex/AGENTS.md` · `~/.codex/skills` | `~/.codex/config.toml` | <nobr>JSONL</nobr> |
| <nobr>**Antigravity**</nobr> | <nobr>内置</nobr> | `~/.gemini/GEMINI.md` · `~/.gemini/config/skills` | `mcp_config.json` | <nobr>Transcript</nobr> |
| <nobr>**DeepSeek (`dsh`)**</nobr> | <nobr>内置</nobr> | `~/.dsh/skills/pcontext-core/SKILL.md` · `skills/` | `cordis.patch.yml` | <nobr>Zstd</nobr> |
| <nobr>**Cursor**</nobr> | <nobr>预设</nobr> | 项目级 `AGENTS.md` 受控区块 · `~/.cursor/skills` | `~/.cursor/mcp.json` | — |
| <nobr>**Windsurf**</nobr> | <nobr>预设</nobr> | `.../windsurf/memories/global_rules.md` · `skills/` | `mcp_config.json` | — |
| <nobr>**OpenCode**</nobr> | <nobr>预设</nobr> | `~/.config/opencode/AGENTS.md` · `skills/` | `opencode.json` | — |
| <nobr>**Cline**</nobr> | <nobr>预设</nobr> | `~/.cline/rules/pcontext.md` · `~/.cline/skills` | `cline_mcp_settings.json` | — |
| <nobr>**Copilot CLI**</nobr> | <nobr>预设</nobr> | `~/.copilot/copilot-instructions.md` · `skills/` | `mcp-config.json` | — |
| <nobr>**自定义工具**</nobr> | <nobr>TOML</nobr> | `~/.pcontext/adapters/<id>.toml` 声明目标路径 | JSON / TOML / YAML | <nobr>可选 Glob</nobr> |

各工具的详细配置契约与 `pcontext detach` 恢复规则请参阅 [工具接入参考](docs/HARNESS-ADAPTERS.md)。

## 隐私与安全边界

- **默认不联网**：模型调用与后台自动采集默认关闭；未启用模型时不会向外部发送任何会话数据。开启提炼模型后，选定会话片段先经过本地过滤再发往你配置的兼容接口（本地过滤仍为尽力而为，请在设置中确认端点可信）。
- **默认隔离保险库**：新挂载的工具默认禁止访问保险库（`deny`）。保险库记录的名称与标签保存在本地元数据中，请勿在标签名中直接填写密码明文。
- **可干净卸载**：运行 `pcontext detach <工具ID>` 即可移除写入的受控区块、断开 MCP 配置并恢复接管前的外部技能目录。更多说明见 [隐私、模型和保险库](docs/GUIDE.zh-CN.md#隐私模型和保险库)。

---

[中文使用指南](docs/GUIDE.zh-CN.md) · [English Guide](docs/GUIDE.md) · [工具接入参考](docs/HARNESS-ADAPTERS.md) · [测试与打包](docs/TESTING.md) · [RFC-0001 架构草案](docs/RFC-0001-architecture.md) · [MIT 许可证](LICENSE)
