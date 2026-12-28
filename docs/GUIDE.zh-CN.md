# PContext 使用指南

[返回首页](../README.zh-CN.md) · [English guide](GUIDE.md) · [工具接入说明](HARNESS-ADAPTERS.md) · [测试与打包](TESTING.md)

本指南适用于 **0.6.0-rc.1 候选版**。如果已经在使用旧版，请先阅读[升级说明](#从旧版升级)。

## 先体验，不接入自己的工具

拿到 macOS 压缩包后，先完整解压，再双击同目录的 **PContext 体验.command**。已安装 CLI 时可直接运行 `pcontext demo`，源码构建后运行 `./target/release/pcontext demo`。浏览器会打开一份临时资料库。

1. 进入「提炼收件箱」，展开「发布检查」的相似规则，选择「保留原 ID 更新」。
2. 回到「工具与挂载」，点击「一键全部同步」。
3. 进入「指令文件」，对照示例 Codex 与 Claude Code 文件。两边都会出现新增的复核要求，私人出行偏好仍在另一个场景中。
4. 点击「结束体验」并确认，或在启动终端按 `Ctrl+C`。关闭浏览器标签页不会停止本地服务。

上面的离线体验使用预置建议，不会调用模型。想看模型实际输出，可以看 [本地模型实录](media/local-model-zh.mp4)，或直接[用已登录的工具试一段话](#用已有的命令行工具提炼)。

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
| 用已启用的本机模型预览 | `pcontext sync --offline --from codex,dsh --dry-run` 只预览。去掉 `--dry-run` 才入收件箱并推进进度。`--rescan` 会重新读取最近会话，保留已做的审核决定。 |
| 审核新旧规则 | `pcontext inbox list` 后使用 `inbox approve <候选ID>` 或 `inbox dismiss <候选ID>`。批准时加 `--update <旧ID>` 保留原 ID，或 `--supersede <旧ID>` 归档旧条目并创建新条目。相似建议供人工判断。 |

场景支持继承。默认的 `coding` 和 `life-admin` 都继承 `core`。不要把私人内容放在共享的 `core` 中。静态指令同时受场景预算与工具预算限制，Token 数为估算值。未写入静态文件的内容仍可能通过已授权的 MCP 检索到。项目里的规则文件可能随 Git 提交给同事，请在提交前检查实际差异。

## 用大模型提炼

### 只发送一段文字

1. 已有工具挂载时，可直接[用它提炼](#用已有的命令行工具提炼)。如需配置默认方式，在正式资料库的「设置」选择 Codex CLI、Claude Code、Antigravity 或模型 API。本地 MLX、Ollama 和远端 API 都需填入服务地址与模型名。若选择 CLI，模型名可以留空。点击「测试连通性」，再启用并保存。测试只发一条测试消息，实际提炼还要求模型能输出 JSON。
2. 如果想把生活偏好直接加密保存，请先解锁「个人保险库」。进入「提炼收件箱 → 试提炼」。检查模型、地址和文本，再点「发送并预览」。这一步只发送下方文字与场景定义，模型服务会收到这些内容。请勿粘贴秘密。
3. 逐条核对模型建议和原话。点「仅存入保险库」可把一条记忆的正文和标题加密保存，默认仅自己可见，收件箱里没有它的副本。预览里剩余的条目可以取消勾选。
4. 点「加入待审」会把勾选的建议和各自的原话明文写入本地收件箱，再由你修改、批准或忽略。预览只在服务端内存暂存一份，十分钟内有效，重新提炼会替换上一次预览。

### 接入真实会话

选择一个来源，查看即将发送的范围，确认后再提炼。跟随挂载时默认处理最近 1 个有变动的会话，可在界面选择 5 或 20 个。其他方式每个来源默认最多处理 20 个变动会话，每个会话最多发送最近 80 条合计 14,000 字节的完整用户消息。助手回复和命中敏感信息过滤的消息会跳过。会话提炼会把有效建议直接写入**明文待审区**。仅想预览时用命令行的 `--dry-run`，它仍会调用模型。

是否值得保留、写成什么内容、属于记忆、规则还是技能、放入哪个场景，均由模型判断。程序检查建议格式、已有场景以及引用是否逐字出现在发送的原话里。无法核实的条目会被丢弃。没有模型、连接失败或返回无效 JSON 时不会改用关键词提取。失败的会话保留重试机会。原话相符也不能保证理解正确，尤其要核对临时要求、转述和已撤回的偏好。

<details>
<summary>在 Apple 芯片的 Mac 上复现本地模型实录</summary>

示例使用 `mlx-lm` 和 `mlx-community/Qwen3-4B-Instruct-2507-4bit`。在已安装 MLX LM 的独立 Python 环境运行下面的命令。首次获取模型需要联网和约 2.3 GB 下载空间。本机模型进程需保持运行。

```bash
mlx_lm.server --model mlx-community/Qwen3-4B-Instruct-2507-4bit   --host 127.0.0.1 --port 8080
```

在 PContext 中选 MLX，使用 `http://127.0.0.1:8080/v1` 和 `default_model`。地址、端口和模型名要与实际服务一致。也可以在另一个终端对已初始化的资料库做一次试跑。

```bash
PCONTEXT_LLM_BASE_URL=http://127.0.0.1:8080/v1 PCONTEXT_LLM_MODEL=default_model pcontext sync --use-env --offline --from codex --dry-run
```

`--use-env` 只为本次命令读取模型环境变量。`--offline` 要求使用本机回环地址，并禁止跟随重定向。请自行确认该服务是否会把请求转发到别处。结束试用后按 `Ctrl+C` 停止模型进程。

</details>

### 用已有的命令行工具提炼

[39 秒实录 · 从 Antigravity 提炼到 Codex 指令文件](media/connected-tools-zh.mp4)　这次用示例文字调用了两次模型，包括独立复核，合计约 55 秒。视频的等待段为 8 倍速。

**不用接入自己的资料库也能试。** 完整解压 macOS 包后双击 **PContext 工具提炼体验.command**，或运行 `pcontext demo --with-tools`。选一个已经登录的客户端。只在点「发送并预览」时调用真实模型。工具挂载和指令文件都在临时目录，不能扫描历史会话、填写项目路径或设置 API。点「结束体验」或在终端按 Ctrl+C 退出并清理。工具服务可能另有记录保留政策。

**先试一次。** 打开「工具与挂载」，在已经接入的工具上点 **用它提炼**。查看接收方、可用场景和示例。只有点 **发送并预览** 才会调用模型。一次试用不改变默认 API 或定时计划，也不会读取历史会话。选择「加入待审 → 去审核」，可逐条展开「核对原话」。

> 输入“我们项目每次发布之前，必须先验证数据库备份能够恢复，并指定一位复核人。今天先帮我把周报排一下版。”
>
> 核对它是否只保留长期要求。通过挂载工具提炼的 `coding` 规则默认保留在项目内。没有项目路径时，正式资料库可填写项目目录的绝对路径。留空时「仅收藏」不提供给工具，之后还能到「经验与调用」编辑。明确勾选「允许跨项目共享」，再批准并同步，所选场景的其他项目才可使用这条规则。

**接入自己的工具。** PContext 会在临时目录里向本机命令行客户端发起一次独立请求，接收结构化结果。已打开的聊天不受影响。请先安装并登录对应客户端。界面“已检测到命令”只说明找到了程序。可在「设置 → 选择默认提炼方式」里测试连通性。

| 接收方 | 本机命令 | 挂载后试用 |
| --- | --- | --- |
| [Codex](https://developers.openai.com/codex/noninteractive/) | `codex` | `pcontext distill --via codex --test` |
| [Claude Code](https://code.claude.com/docs/en/cli-reference) | `claude` | `pcontext distill --via claude-code --test` |
| [Antigravity](https://antigravity.google/docs/cli/headless/) | `agy` 或 T3 当前安装版本 | `pcontext distill --via antigravity --test` |

**长期使用。** 在设置里选择工具，勾选「跟随工具挂载」，保存为默认。可用场景包括挂载的场景及其继承的场景。切换接收方后请重新决定是否启用定时扫描。调用时可看到已用时间和当前步骤。点「停止提炼」、切换出收件箱或刷新页面，都会请求终止本次工具调用。断开工具会中止对应的挂载提炼，失效的预览需要重新生成。取消不会撤回已发出的内容，之前完成的会话仍可能已有待审建议。Antigravity 可能保留任务记录。

**命令行。** `--via` 要求已挂载，`--provider` 则独立使用命令，不继承挂载的场景限制。两者都只影响本次运行。以下第一条只发示例，第二条把最近一个有变动的 Codex 会话交给已接入的 Claude Code。请先确认愿意跨工具发送。跟随挂载时仅选择一个会话来源，默认是工具自身。

```bash
printf '%s\n' '以后做项目汇报时，先给结论再列依据。' | pcontext distill --via codex
pcontext sync --from codex --via claude-code --max-sessions 1 --dry-run
```

- CLI 通过标准输入接收材料，工作目录为临时空目录。PContext 不读取或复制其登录凭据。CLI 可以使用自身的认证环境或登录状态，调用可能计入账户用量。Codex 提炼忽略用户配置，Claude Code 使用安全模式。依赖自定义转发、模型别名或外部工具的登录环境请先测试。`--offline` 只接受回环模型接口，不能与原生 CLI 一起使用。
- 新选 CLI 时默认打开独立复核。已有 API 配置不会因升级自动增加请求。界面可勾选复核，命令行可用 `--review true`。有候选时，会把已筛选的原始材料和建议一同交给同一模型再判断一次。复核可能漏判或误判，建议逐条查看原话、适用范围、例外和命令。复核缺项时整组不保存，保留重试机会。
- 正常提炼失败不会切换到其他模型。检查工具的登录状态、版本、额度和模型 ID。`--dry-run` 会调用模型，不会提交建议或更新扫描进度。

## 按任务调用经验

先在 `pcontext demo` 的「经验与调用」点击「预览匹配」。试用数据里的“准备上线”会找到“发布检查”。再输入“准备上线，仅做本地演示”检查例外。试用环境只改临时样例。

![体验模式中，准备上线匹配到发布前检查，显示适用条件和例外](media/recall-demo-zh.png)

1. 在正式资料库的「工具与挂载」为 Codex 或 Claude Code 选择场景，打开「按任务调用经验」并保存。重启对应工具。Codex 需在 `/hooks` 逐条检查并信任新增或更改过的事件。PContext 不代替你批准。界面显示已配置，仍需宿主实际加载。
2. 在「提炼收件箱」核对每项建议。已知仓库中的开发经验默认只在该项目使用。项目路径缺失、已搬家或会话涉及多个仓库时，请在「编辑」中填入现有目录的绝对路径。要对所选场景内的所有项目生效，显式解除项目限制。
3. 在「经验与调用」选择目标工具和项目，输入实际问题。预览展示匹配原因和提示内容，不发给模型，不计入次数。可手动填写条件、例外和最多六条同义说法。旧指令文件和技能链接需要重新同步，已打开的会话可能还保有旧上下文。
4. 动态提示只在提问和受支持的操作前匹配。每次最多 3 条、估算 900 个 token。长内容只显示引用，进入原项目后可用提示里的 `--detail` 命令查看对应版本。项目、场景或版本不符时拒绝读取。压缩上下文后可重新提醒，普通会话去重记录有效一天。高优先级通用约束仍按静态预算写入。项目专属条目不会写入通用指令、全局技能链接或通用 MCP 检索。

```bash
pcontext attach codex --scenes coding --recall true --dry-run
pcontext attach codex --scenes coding --recall true
pcontext learning list
pcontext learning tune methodology:release-check --project-dir "$PWD" --trigger '发布前' --except '仅做本地演示' --cue '准备上线'
pcontext recall --binding codex --cwd "$PWD" '准备上线'
pcontext reapply
```

把 `methodology:release-check` 替换为列表里的实际条目。适用范围按本机真实仓库目录计算，关联的 Git worktree 共用身份。不同目录下的同名仓库互相隔离。迁移或移动仓库后需要重新指定。它是筛选规则，同一操作系统用户仍可直接读取自己的普通资料。

### 从操作中发现流程

「从成功操作中学习」有独立开关。只在允许提出建议、允许会话扫描且包含开发场景的绑定上使用。仅打开动态提示不会开始记录命令。

- 只保留允许的命令标签和明确的成败状态。例如 `npm test` 失败后 `pnpm test` 成功，两个结果都可核对，建议正文只含成功的步骤。命令输出、任意参数、路径和环境变量不进入操作记录。缺少完成状态时跳过。Codex 会话中已完成的操作也可在扫描时补足。
- 在下次手动或定时提炼时才会送给所选模型。退出成功不代表用户满意，收件箱会标记“根据操作推断”。只有人工批准后才可用于提醒，PContext 不会重跑这些命令。两个不同项目已批准同一条规则或同一套流程，场景、条件和例外也相同时，才会出现共享建议。提议后还要在收件箱批准。
- “送达”统计发出的提示，不代表模型执行或任务成功。点「有用」或「不合适」调整同一版本的排序。反馈权重每 60 天减半。明显负反馈或上次送达与反馈都超过 90 天会提示复查。可暂停、恢复、调整或重置，系统不会自动删除知识。
- 本地运行记录位于 `runtime/learning.sqlite`。操作队列最多 100 组，仅处理近 7 天的待提炼记录。正在收集的步骤限 1 小时，清理发生在后续写入时。关闭流程学习会清理该绑定未处理的步骤。`pcontext learning clear --confirm` 清空本地送达、反馈及待处理记录，保留知识、收件箱和宿主自己的会话文件。

```bash
pcontext attach claude-code --scenes coding --recall true --learn-workflows true
pcontext attach claude-code --scenes coding --learn-workflows false
pcontext attach claude-code --scenes coding --recall false
```

最后一条关闭事件并保留静态挂载。要完全解除挂载，使用 `pcontext detach claude-code`。其他客户端已有的处理器会保留。

## 隐私、模型和保险库

- 资料默认在 `~/.pcontext`。记忆、规则、Skills、候选和工具指令是普通本地文件。保险库加密字段值和附件。标签、字段名、场景和本地审计记录等元数据可能以明文保存，请使用不含秘密的名称。
- 模型和后台采集默认关闭。启用后，用户消息与场景说明会发往指定服务。过滤可能遗漏隐私。远端 API 可能计费，密钥可以保存在系统凭据存储中或指定环境变量名。定时采集会处理符合条件的来源，间隔为 0 时关闭。
- 「个人保险库 → 添加资料」统一管理账号密码、图片资料（PNG、JPEG、WebP 或 PDF）、生活偏好和自定义字段。界面单个附件限 16 MiB。新资料默认仅自己可见。旧版个人资料仍可读取。名称、字段名、场景和旧附件的文件名可能对获准查看目录的工具可见。
- 「知识与技能 → 场景隔离」为场景设上限。「工具与挂载 → 配置」选择直接挂载的场景、保险库权限和允许访问的场景。每条资料再设一次权限。对同一场景按三处最严格的权限执行。多场景资料的任一直接授权路径都可能提供访问，请逐条检查下方列出的工具。父场景授权不继承。仅目录不能读取字段，逐次申请需在本机批准，交付前会重新检查权限。
- `pcontext vault init` 交互式创建保险库，输入不回显。也可选择 `pcontext vault init --keychain`，需要操作系统凭据服务可用。`pcontext vault add-record demo --label Demo --field account` 和 `pcontext vault edit demo --field account` 同样可以隐藏输入。请勿将真实口令或字段值写进命令或日志。
- `pcontext vault reveal demo --field account` 会在当前终端显示明文。输出到管道还需显式允许 `--allow-non-tty`。默认挂载禁止保险库访问。需要时可用 `--vault metadata-only` 或 `--vault ask-each-time`，后者要求服务运行并逐次批准。授权仅限已请求的字段或附件。过期清理不能收回接收方已复制的数据，也无法保证底层存储的物理擦除。
- 控制台只监听本机。`daemon --show-token` 仅供可信的本地程序使用。能以同一系统账户运行命令的程序也能启动控制台、读写本地文件。请只给可信工具运行权限。审计记录用于追溯，不提供防篡改保证。

## 备份、校验和迁移

1. 旧电脑进入「备份与换机」。如需包含保险库，先在本机解锁，再设置至少 8 个字符的独立换机口令。点击「生成加密换机包」，PContext 会重新打开并校验文件。保存路径显示在完成页，优先用用户的 Downloads 文件夹。
2. 将 `.pctx.enc` 文件复制到新电脑。单独保管口令。在新电脑点击「从旧电脑迁入」或「备份与换机 → 从文件迁入」，选择文件并输入口令。核对记忆、规则、技能、场景、收件箱和保险库数量。
3. 首次使用且没有资料的目标可以「导入并启用」。内容放在当前资料库下的 `library/`，界面与 CLI 自动使用它。已有资料、改动过默认场景或已绑定工具时，恢复到独立目录，用完成页命令打开。导入前会再次检查目标，不自动合并。
4. 迁入的保险库使用**换机口令**解锁。重新检查场景并按需接入工具。旧电脑的资料仍然保留，之后的变更不会在两台电脑之间自动同步。

也可展开高级选项，或用终端指定恢复位置。以下目录要求适用于命令行导入。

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
