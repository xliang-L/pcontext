<div align="center">
  <img src="docs/media/icon.svg" width="64" height="64" alt="PContext">
  <h1>PContext</h1>
  <p><strong>面向多 AI 工具的本地个人 Context 仓库</strong></p>
  <p>
    <img src="docs/media/badge-release.svg" alt="Release v0.6.0-rc.2">&nbsp;
    <img src="docs/media/badge-stack.svg" alt="Rust + Tauri v2">&nbsp;
    <img src="docs/media/badge-profiles.svg" alt="53 Tool Profiles">&nbsp;
    <img src="docs/media/badge-vault.svg" alt="XChaCha20-Poly1305">&nbsp;
    <a href="LICENSE"><img src="docs/media/badge-license.svg" alt="MIT License"></a>
  </p>
  <p>
    <a href="README.md">English</a> &nbsp;·&nbsp;
    <a href="#核心机制">核心机制</a> &nbsp;·&nbsp;
    <a href="#目录结构">目录结构</a> &nbsp;·&nbsp;
    <a href="#快速开始">快速开始</a> &nbsp;·&nbsp;
    <a href="#支持的工具">53 类工具目录</a> &nbsp;·&nbsp;
    <a href="docs/GUIDE.zh-CN.md">使用指南</a>
  </p>
</div>

在日常研发与生活里同时使用 Claude Code、Codex、Antigravity、Cursor、Kimi Code 等多个 AI 工具时，上下文往往散落在各自目录里：你在某个工具里刚纠正过的发版检查、代码约定和常用 `SKILL.md`，换一个客户端就要重新交代；而账号密码、图片与 PDF 资料、私人出行习惯以及带照片的人生经历，又不应该直接写进明文提示词。

**PContext** 用来在本地（`~/.pcontext`）长期积累并管理这些属于你个人的 Context——把日常对话中值得保留的工程经验提炼入库，将公开可读的研发知识与加密的个人记忆、私人资料分层存放，再按**场景**与**当前任务**精准投射给不同的 AI 工具。模型与工具随时在换，积累下来的个人 Context 始终留在本地自己手里。

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/console-zh-light.png">
  <img src="docs/media/console-zh-dark.png" width="100%" alt="PContext 本地控制台：管理 53 类工具目录、按场景同步规则与技能、个人记忆与保险库隔离">
</picture>

## 核心机制

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/arch-zh-light.png">
  <img src="docs/media/arch-zh-dark.png" width="100%" alt="PContext 工作流：21 类会话源原话提炼、~/.pcontext 公私分层存储与跨 53 类工具挂载及动态召回">
</picture>

- **[自定义场景](docs/GUIDE.zh-CN.md#自定义场景)**　给写作、开发或旅行摄影分别配置规则、技能和资料权限。用中文名称即可新建，改名保留已有挂载，删除前会列出关联。
- **原话溯源提炼与公私分流**：支持直接调用本机已登录的 **Codex、Claude Code、Antigravity** 客户端提炼（无需另填 API 密钥），或连接本地 `MLX`、`Ollama` 及兼容模型接口。发送前先在本机剥离密钥，模型输出需逐字核对用户原话并支持独立二次复核；研发规则进入明文收件箱对照合并，私人偏好可直接加密存入保险库（实录：[39 秒跨工具提炼](docs/media/connected-tools-zh.mp4) · [本地 Qwen3 4B 提炼](docs/media/local-model-zh.mp4)）。
- **按任务动态调用经验与流程学习**：从仓库会话中提炼的开发经验默认只对**当前 Git 仓库**生效（同名异处目录互相隔离）。为 Codex 与 Claude Code 开启「按任务调用经验」后，会在提问或执行操作前按当前目录与任务自动匹配最多 3 条相关规范；还可按独立开关从已确认成功的命令序列中归纳候选流程。
- **加密个人记忆时间线与个人保险库**：区分「给工具复用的工作指令」与「属于自己的生活经历」——带时间、地点、同行人与加密相册的**个人记忆**（支持按地点/年份检索及生成带出处编号的回顾，见[个人记忆模型实录](docs/media/personal-memories-zh.mp4)），同账号密码、图片/PDF 附件、生活习惯一并加密保存在个人保险库内，绝不写入系统提示词。
- **三层权限边界与无损配置同步**：外部工具的 `CLAUDE.md`、`AGENTS.md`、`GEMINI.md` 及 JSON/TOML/YAML 配置仅维护受控区块并自动留存快照，保留原有手写内容。保险库与个人记忆访问由 **「工具 × 直接挂载场景 × 单条资料」** 三层同时约束（父场景授权绝不向下继承）；常驻指令只暴露获准类别与数量统计，任何字段或记忆文字均须在本机逐次勾选放行。

<details>
<summary>展开查看「原话提炼分流」「加密个人记忆时间线」与「按任务经验匹配」界面截图</summary>

<br>

**1. 原话溯源提炼（私人偏好直存保险库，研发规则入收件箱审核）**

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/model-zh-light.png">
  <img src="docs/media/model-zh-dark.png" width="100%" alt="提炼预览：逐条对照原话，支持仅存入保险库或加入明文待审">
</picture>

**2. 加密个人记忆时间线（地点、同行人、本地加密相册与逐次授权状态）**

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/media/memories-zh-light.png">
  <img src="docs/media/memories-zh-dark.png" width="100%" alt="个人记忆时间线：按年份与地点管理经历、照片及工具可见权限">
</picture>

**3. 经验与调用（本地预览当前仓库与任务匹配到的经验及例外条件）**

![经验与调用本地匹配预览](docs/media/recall-demo-zh.png)

</details>

## 目录结构

所有数据默认存放在 `~/.pcontext`（可通过 `--home` 或 `PCONTEXT_HOME` 指定），由单一 Rust 本地环回守护进程（`127.0.0.1`）统一驱动 macOS 原生桌面/菜单栏应用、内嵌 Web 控制台、CLI 与 MCP 服务：

```text
~/.pcontext/
├── pcontext.toml      # 本地服务、已登记项目路径与默认提炼模型/CLI 配置
├── scenes/            # 场景定义、继承关系、预算与保险库权限上限 (core, coding, life-admin...)
├── bindings/          # 各 AI 工具的场景挂载、动态召回开关与保险库授权策略
├── adapters/          # 用户自定义 TOML 工具适配器（覆盖或扩展内置预设）
├── memories/          # L1 通用沟通偏好与长期工作背景 (明文 Markdown + YAML)
├── methodologies/     # L2 工程规范、发布检查清单与项目级经验 (明文 Markdown + YAML)
├── skills/            # L3 跨工具共享的 SKILL.md 目录包与配套脚本
├── inbox/             # 待人工核对原话与合并差异的提炼候选条目
├── vault/             # L0 加密保险库：密码、图片/PDF、私人偏好、个人记忆与相册原图
└── runtime/           # 本地 FTS5 索引、动态调用与流程学习记录、配置备份与审计日志
```

## 快速开始

### 1. 零风险隔离体验（不触碰现有资料与工具配置）

准备好 [Rust (`rustup`)](https://rustup.rs/)、系统 C/C++ 编译工具和 Bash，在仓库根目录构建并按需选择三种临时沙盒体验（退出后自动清理）：

```bash
./scripts/build.sh

# 方式 A：离线规则审核与多工具同步导览（使用预置建议，无需模型或密钥）
./target/release/pcontext demo

# 方式 B：使用本机已登录的 Codex / Claude Code / Antigravity 实测一段话原话提炼
./target/release/pcontext demo --with-tools

# 方式 C：体验加密个人记忆时间线、地点筛选、相册浏览与带出处的回顾
./target/release/pcontext demo --memories
```

### 2. 建立自己的个人 Context 库与动态经验召回

```bash
# 初始化 ~/.pcontext 并打开本地控制台
./target/release/pcontext web

# 添加通用偏好与工程规范，或直接调用已挂载的 CLI 从一段话提炼
./target/release/pcontext memory add --id direct-style --scenes core \
  --title "沟通偏好" --body "先给已验证结论与复现命令，省略客套。"
./target/release/pcontext methodology add --id release-check --scenes coding \
  --title "发布前检查" --body "每次发布前验证数据库备份，并指定复核人。"

# 预览写入差异（--dry-run），挂载 coding 场景并为 Codex / Claude Code 开启按任务动态召回
./target/release/pcontext attach codex --scenes coding --recall true --dry-run
./target/release/pcontext attach codex --scenes coding --recall true
./target/release/pcontext attach claude-code --scenes coding --recall true

# 在终端用已挂载的工具提炼一句话，或预览某项任务将匹配到哪些本地经验
printf '%s\n' '以后做项目汇报时，先写结论再列依据。' | ./target/release/pcontext distill --via codex
./target/release/pcontext recall --binding codex --cwd "$PWD" '准备上线，帮我核对一下'
```

### 3. 吸收既有配置与换机加密迁移

在控制台打开 **「备份与换机」**（或使用下方 CLI）即可生成并自动校验 `.pctx.enc` 加密换机包，按需一并携带保险库、个人记忆与相册照片：

```bash
# 扫描代码工作区已有的 CLAUDE.md / AGENTS.md 并将手写规则收入待审收件箱
./target/release/pcontext scan --workspace "$HOME/Projects"
./target/release/pcontext absorb "$HOME/Projects/my-app/AGENTS.md" --scenes coding

# 旧电脑导出并自动校验加密换机包；新电脑核对条目与照片数量后迁入启用
./target/release/pcontext export "$HOME/context.pctx.enc"
./target/release/pcontext import "$HOME/context.pctx.enc" --verify
./target/release/pcontext --home "$HOME/.pcontext" import "$HOME/context.pctx.enc"
```

如需将 `pcontext` 安装到 `~/.cargo/bin` 可运行 `./scripts/build.sh --install`；在 macOS 上构建原生 `.app`、`.dmg` 及一键体验脚本可运行 `./scripts/package-macos.sh`。详见 [中文完整使用指南](docs/GUIDE.zh-CN.md)。

## 支持的工具

内置 **53 个工具及版本配置**（完整覆盖 [CC Switch 全部 20 类应用](docs/HARNESS-ADAPTERS.md#cc-switch-coverage) 及主流 AI IDE / CLI），其中 **21 个支持只读扫描本地会话**。在控制台「工具与挂载」中可按名称或 ID 搜索任意未安装工具并提前预览写入差异：

| 类别 | 代表工具与 ID | 支持能力概览 |
| :--- | :--- | :--- |
| <nobr>**核心全链路内置**</nobr> | `claude-code` · `codex` · `antigravity` · `dsh` | 受控指令区块/指令包、Skills 链接、场景级 MCP、本地会话采集；其中 **Codex / Claude Code** 支持按任务动态 Hook 召回与流程学习，前 3 项支持直接复用登录态做 CLI 原话提炼 |
| <nobr>**终端 Agent 与 CC Switch**</nobr> | `gemini` · `kimi` / `kimi-cli` · `opencode` · `openclaw` · `pi` / `omp` · `copilot` · `claude-desktop` · `grokbuild` · `mcode` · `hermes` · `codebuddy` · `workbuddy` · `qoder` · `zcode` · `stepcode` | 按宿主规范同步 `AGENTS.md` / `GEMINI.md` / `SOUL.md` / 按需技能包、`skills/` 目录与 JSON/JSONC/TOML/YAML MCP 配置；其中 17 项预设支持读取本地会话 |
| <nobr>**AI IDE 与编辑器扩展**</nobr> | `cursor` · `windsurf` · `cline` · `vscode` · `zed` · `roo` · `kilo` · `kiro` · `qwen-code` · `trae` · `augment` · `goose` · `continue` · `droid` · `amp` · `junie` · `jetbrains-air` · `amazon-q` · `warp` · `lmstudio` · `crush` · `mistral-vibe` · `deepagents` · `devin` · `cortex` · `bob` · `codearts` · `lingma` | 按宿主能力投射全局或项目级规则、共享 `skills/` 与本地场景级 MCP 服务（保留原有注释与无关配置项） |
| <nobr>**自定义适配器**</nobr> | `~/.pcontext/adapters/<id>.toml` | 零代码声明检测目录、受控指令文件、Skills 目录、MCP 键路径与可选会话 Glob |

全部 53 项配置的根目录、文件名、JSONC/JSON5/Cordis 写入兼容规则与恢复契约请参阅 **[工具接入与适配器参考](docs/HARNESS-ADAPTERS.md)**。

## 隐私与安全边界

- **默认不联网，调用前明确可见**：模型调用、定时会话扫描与操作流程收集默认全部关闭。使用已登录 CLI 或模型 API 提炼时，界面会明确展示接收方与即将发送的文本范围，并可能消耗对应账户额度；本地敏感信息过滤为尽力而为，请勿把明文口令粘贴进提炼输入框。
- **保险库三层收紧且绝不进常驻提示词**：个人保险库与个人记忆的正文、时间、地点、人物及原图/缩略图均加密保存；工具须**直接挂载**目标场景（父场景权限不继承），且工具、场景、单条资料三处同时允许申请时才可发起逐次请求，批准交付前服务端会再次核验实时权限。
- **换机隔离与无损卸载**：换机包仅迁移你的知识与加密资产，原电脑的工具挂载授权与模型密钥不会自动带去新设备。运行 `pcontext detach <工具ID>` 可干净移除受控指令区块、Hooks 与 MCP 条目并还原备份。详见 [隐私、模型和保险库](docs/GUIDE.zh-CN.md#隐私模型和保险库)。

---

[中文使用指南](docs/GUIDE.zh-CN.md) · [English Guide](docs/GUIDE.md) · [53 类工具接入参考](docs/HARNESS-ADAPTERS.md) · [测试与打包](docs/TESTING.md) · [RFC-0001 架构演进背景](docs/RFC-0001-architecture.md) · [MIT 许可证](LICENSE)
