# PContext 使用指南

[返回首页](../README.zh-CN.md) · [English guide](GUIDE.md) · [工具接入说明](HARNESS-ADAPTERS.md) · [测试与打包](TESTING.md)

本指南适用于 **0.6.0-rc.1 候选版**。如果已经在使用旧版，请先阅读[升级说明](#从旧版升级)。

## 先体验，不接入自己的工具

拿到 macOS 压缩包后，先完整解压，再双击同目录的 **PContext 体验.command**。已安装 CLI 时可直接运行 `pcontext demo`，源码构建后运行 `./target/release/pcontext demo`。浏览器会打开一份临时资料库。

1. 进入「提炼收件箱」，展开「发布检查」的相似规则，选择「保留原 ID 更新」。
2. 回到「工具与挂载」，点击「一键全部同步」。
3. 进入「指令文件」，对照示例 Codex 与 Claude Code 文件。两边都会出现新增的复核要求，私人出行偏好仍在另一个场景中。
4. 点击「结束体验」并确认，或在启动终端按 `Ctrl+C`。关闭浏览器标签页不会停止本地服务。

示例资料库和工具目录都是临时创建的。体验模式关闭外部目录、真实凭据、模型配置与备份。请勿输入真实资料。正常结束时会删除本次示例数据。

## 第一次打开

- **拿到 macOS 本地包**，先把 `PContext.app` 放到固定目录，再打开应用。关掉窗口后可以从菜单栏或程序坞重新打开。要结束应用，请在菜单栏右键选择退出。包内的 `pcontext` 可单独运行，自带 Web 界面。本地测试包只做了临时签名，未经 Apple 公证。
- **已有 CLI**，运行 `pcontext web` 即可初始化并打开控制台。第一次启动的终端需要保持运行。再运行一次会复用同一数据目录的服务。
- **从源码开始**，需要 [Rust 与 rustup](https://rustup.rs/)、系统 C/C++ 构建工具和 Bash。在仓库根目录执行下列命令。脚本会检查 WASM 目标和 Trunk，缺少时自动安装，然后编译并嵌入前端。首次构建需要联网获取依赖，Trunk 会准备 wasm-bindgen 和 wasm-opt。

```bash
./scripts/build.sh
./target/release/pcontext web
```

如需安装到 Cargo 的可执行目录，使用 `./scripts/build.sh --install`。只构建桌面可执行文件用 `./scripts/build.sh --desktop`。在 macOS 上运行 `./scripts/package-macos.sh` 会在 `artifacts/` 生成应用包、CLI、ZIP、DMG 和校验文件。打包需要 Xcode 命令行工具以及 Tauri CLI 2，未安装后者时脚本通过 npx 调用指定版本。重新打包可设置 `PCONTEXT_OUTPUT` 指向新目录。

单独运行 `cargo install --path crates/pcontext-cli` 前必须先在 `crates/pcontext-ui` 运行 `trunk build --release --locked`。只有明确需要无界面版本时才使用 `PCONTEXT_CLI_ONLY=1`。

## 先试一条规则

1. 在「工具与挂载」点「试填」或「写一条规则」。保存只会添加到本地知识库。已开启自动同步的账户会更新已有挂载。
2. 打开「预览」，检查将写入的文件、技能链接、场景、规则和预算。尚未安装工具时也能先预览。确认接入后再重启目标工具或重载其配置。
3. 按 `⌘K` 或 `Ctrl+K`，搜索「备份」。支持中文短词、句中词和中英混排。「路由诊断」能查看某个工具的可见范围。
4. 如已有 `CLAUDE.md`、`AGENTS.md`、`GEMINI.md` 或 `.mdc`，直接进入「指令文件」。登记工作区后可以查看手写部分、托管区块、修改差异和历史快照。切换文件时草稿在当前页面会话内保留。刷新或关闭页面前请保存。

**查找其他工具**　「工具与挂载」下方可搜索全部 53 个工具和版本入口，包括本机未检测到的工具。用名称或 ID 搜索即可，例如 `gemini`、`kimi`、`pi` 或 `qoder-cn`。卡片列出指令文件、按需指令包、技能、MCP 和会话提炼等能力。「添加其他工具」可以自定义路径。完整清单见[接入说明](HARNESS-ADAPTERS.md#optional-presets)。

**同时使用 Gemini CLI 和 Antigravity**　两个宿主可能都读取 `~/.gemini/GEMINI.md`。若场景需要隔离，在 Gemini CLI 卡片的「配置」里取消「写入指令文件」，或运行 `pcontext attach gemini --scenes coding --instructions false`。这会保留技能和 MCP。旧版用户先预览并重新同步 Antigravity，再挂载 Gemini CLI。

**想完全隔离试用**，先在新终端创建临时用户目录。示例适用于 macOS 和 Linux。仅设置 `--home` 更换的是资料库，仍然会读取当前用户的工具路径。下列示例同时隔离这两处。

```bash
BIN="$PWD/target/release/pcontext"
DEMO="$(mktemp -d)"
mkdir -p "$DEMO/.codex" "$DEMO/work/demo"
demo_pc() { HOME="$DEMO" PCONTEXT_HOME="$DEMO/.pcontext" "$BIN" "$@"; }
demo_pc init
demo_pc methodology add --id db-migration --title '数据库迁移' \
  --body '任何生产环境迁移前都要验证备份，并演练回滚。' --scenes coding
demo_pc memory search '备份' --scenes coding
demo_pc attach codex --scenes coding --dry-run
demo_pc attach codex --scenes coding
demo_pc mcp test --binding codex
demo_pc scan --workspace "$DEMO/work"
demo_pc project attach "$DEMO/work/demo/AGENTS.md" --scenes coding --dry-run
demo_pc web --port 0 --no-open
```

最后一条命令会在终端打印只可使用一次、90 秒内有效的登录链接。请勿分享链接。按 `Ctrl+C` 结束本次临时服务。

## 从旧版升级

旧版保险库如果无法解锁，请保留原目录。若旧应用仍处于解锁状态，请先确认有可用备份再退出。新版会拒绝在已有保险库上重新初始化，无法恢复原本未持久化的密钥。

安装新版本后，先退出旧的本地服务，再运行 `pcontext doctor`。如需升级 Antigravity 或 dsh，先用 `pcontext attach <工具ID> --scenes <原场景> --dry-run` 查看变更。`pcontext reapply` 会沿用原有绑定的场景和授权。Antigravity 迁移到新的全局配置目录。dsh 改用列表格式的 Cordis 补丁。只自动迁移可确认属于当前资料库的条目，详细路径和限制见[工具接入说明](HARNESS-ADAPTERS.md)。

## 日常使用

以下示例使用已安装的 `pcontext`。实际写入前先检查目标目录和场景。

| 想完成的事 | 操作 |
| --- | --- |
| 找到已有指令文件与技能 | `pcontext scan --workspace "$HOME/work"` 会记住这个工作区。`pcontext absorb "$HOME/work/demo/AGENTS.md" --scenes coding` 将手写规则放到收件箱。 |
| 只给一个仓库添加规则 | `pcontext project attach "$HOME/work/demo/AGENTS.md" --scenes coding --dry-run`。检查差异后去掉 `--dry-run`。只更新这个文件的托管区块，不开启全局 MCP、保险库或技能链接。用 `project list` 查看，`project detach <文件>` 解除。 |
| 接入或断开工具 | `pcontext attach codex --scenes coding --dry-run`，确认后去掉 `--dry-run`。`pcontext doctor` 检查配置，`pcontext reapply` 更新已有挂载，`pcontext detach codex` 清理托管内容。 |
| 判断工具能读什么 | `pcontext mcp test --binding codex` 拉起当前 CLI 的真实 stdio 子进程，检查工具列表、场景和磁盘配置，并列出实际与配置的程序路径。第三方客户端是否成功重载还需在其内部确认。 |
| 仅复制外部技能 | `pcontext skill adopt --source "$HOME/.claude/skills/review" --scenes coding`。源目录保持独立，同名冲突会显示在工具卡片上。 |
| 让源工具跟随资料库更新 | 给上一条命令加 `--take-over`。源目录先移入 `runtime/backups/skill-sources/`，再创建链接。已有资料库版本优先。仅当要用源文件替换它时才加 `--overwrite`。 |
| 修改技能或恢复原目录 | `pcontext skill edit review --body-file ./review.md` 修改正文并保留扩展字段与附属文件。`pcontext skill release "$HOME/.claude/skills/review"` 恢复接管前的原件。断开时也会尝试恢复原件。 |
| 离线提炼 | `pcontext sync --offline --from codex,dsh --dry-run` 只预览。去掉 `--dry-run` 才入收件箱并推进进度。`--rescan` 会重新读取最近会话，保留已做的审核决定。 |
| 审核新旧规则 | `pcontext inbox list` 后使用 `inbox approve <候选ID>` 或 `inbox dismiss <候选ID>`。批准时加 `--update <旧ID>` 保留原 ID，或 `--supersede <旧ID>` 归档旧条目并创建新条目。相似建议供人工判断。 |

场景支持继承。默认的 `coding` 和 `life-admin` 都继承 `core`。不要把私人内容放在共享的 `core` 中。静态指令同时受场景预算与工具预算限制，Token 数为估算值。未写入静态文件的内容仍可能通过已授权的 MCP 检索到。项目里的规则文件可能随 Git 提交给同事，请在提交前检查实际差异。

## 隐私、模型和保险库

- 资料默认在 `~/.pcontext`。记忆、规则、Skills、候选和工具指令是普通本地文件。保险库加密字段值和附件。标签、字段名、场景和本地审计记录等元数据可能以明文保存，请使用不含秘密的名称。
- 默认关闭模型和后台采集。离线模式只在本机处理。开启模型后，选定的会话片段会先通过本地过滤，再传给配置的兼容端点。过滤可能遗漏隐私信息。设置里可以直接保存密钥到系统凭据存储，或指定环境变量名。连接测试会向所选端点发送测试消息。`sync --use-env` 只为本次运行读取提供方环境变量。启用定时采集后会处理所有检测到且允许采集的来源，间隔为 0 时关闭。
- `pcontext vault init` 交互式创建保险库，输入不回显。也可选择 `pcontext vault init --keychain`，需要操作系统凭据服务可用。`pcontext vault add-record demo --label Demo --field account` 和 `pcontext vault edit demo --field account` 同样可以隐藏输入。请勿将真实口令或字段值写进命令或日志。
- `pcontext vault reveal demo --field account` 会在当前终端显示明文。输出到管道还需显式允许 `--allow-non-tty`。默认挂载禁止保险库访问。需要时可用 `--vault metadata-only` 或 `--vault ask-each-time`，后者要求服务运行并逐次批准。授权仅限已请求的字段或附件。过期清理不能收回接收方已复制的数据，也无法保证底层存储的物理擦除。
- 控制台只监听本机。`daemon --show-token` 仅供可信的本地程序使用。能以同一系统账户运行命令的程序也能启动控制台、读写本地文件。请只给可信工具运行权限。审计记录用于追溯，不提供防篡改保证。

## 备份、校验和迁移

在「设置」里导出加密包，或在终端使用以下命令。导出时会要求设置备份口令，请单独妥善保管。

```bash
pcontext export "$HOME/context.pctx.enc"
pcontext import "$HOME/context.pctx.enc" --verify
pcontext --home "$HOME/.pcontext-restored" import "$HOME/context.pctx.enc"
pcontext --home "$HOME/.pcontext-restored" status
```

恢复目标必须是**尚不存在的新目录**，父目录需已存在。`--verify` 会在临时目录解包校验，不切换当前资料库。默认包含场景、记忆、准则、技能、收件箱和已初始化且可解锁的保险库。使用 `--without-vault` 可排除保险库。恢复后的保险库用**备份口令**解锁，包括原先使用系统钥匙串的保险库。

单包上限为 512 MiB 原始文件和 50,000 个文件，不能打包符号链接或特殊文件。工具绑定、适配器、工程路径、系统密钥、运行状态和历史快照留在原设备。确认恢复成功后，手动检查并重新接入工具。同一工具切换到新资料库前，请先在旧资料库中断开它。

## 验证与范围

见 [测试与打包](TESTING.md)。当前未包含 Touch ID 逐次审批、第三方密码管理器桥接或向量检索。内置工具和可选预设的支持面见[适配器文档](HARNESS-ADAPTERS.md)。

[MIT](../LICENSE) © 2026 xliang-L
