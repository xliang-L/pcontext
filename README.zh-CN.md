# PContext

<p align="center">
  <strong>Personal Context, Owned by You.</strong><br/>
  一个本地优先、全 Rust 构建的个人上下文中枢：统一管理加密身份保险库、长期记忆、个人方法论与 Skills，并按「场景」安全、选择性地接入任意 AI Harness。
</p>

<p align="center">
  <a href="./README.md">English</a> | <strong>简体中文</strong>
</p>

<p align="center">
  <a href="./docs/RFC-0001-architecture.md">架构设计 RFC</a> ·
  <a href="./docs/HARNESS-ADAPTERS.md">Harness 适配器规范</a> ·
  <a href="#演进路线">演进路线</a>
</p>

---

## 为什么做 PContext？

今天我们每天都在同时使用多个 AI Harness——**Claude Code**、**Codex**、**Antigravity**、**DeepSeek Harness (`dsh`)**，以及未来不断涌现的新工具——但它们彼此完全割裂：

- **上下文孤岛**：每个 Harness 都有自己的 `CLAUDE.md`、`AGENTS.md`、`skills/`、MCP 配置和会话日志；每接入一个新工具，都要重新教一遍「我是谁、我的规范是什么、我有哪些技能」。
- **经验流失**：日常在各个 Session 里沉淀下来的个人方法论、踩坑教训、高频工作流，全散落在各自的聊天记录里，无法跨工具复用。
- **全量注入既危险又污染上下文**：把账号密码、身份信息、证件照片塞进写代码的 Harness 是严重的安全隐患；把生活、内容创作等无关记忆塞进后端调试里，则会稀释注意力、拖垮效果。

**PContext** 致力于成为 AI 原生个人的 **本地上下文底座（Local-First Personal Context Hub）**：统一采用 **Rust** 构建，采用类似 **Magpie** 的多端协同体验（本地守护进程 + 原生轻量桌面/菜单栏应用 + 内嵌 Web 控制台 + CLI + MCP Server）。

```text
  Claude Code / Codex / Antigravity / DeepSeek Harness (dsh) / 任意新 Harness
       │                                                              ▲
       │  (1) 增量采集会话日志 + 先脱敏                                  │  (4) 按「场景」选择性挂载
       ▼                                                              │      • 静态投影（精简规则 + Skills）
  ┌───────────────────────────────────────────────────────────────────┴──┐
  │                        PContext Local Daemon                         │
  │             (127.0.0.1 · Web 控制台 · 桌面应用 · CLI · MCP)           │
  │                                                                      │
  │   [L0 Vault · 加密保险库]    账号密码、实名身份、关键证件照片            │
  │                              → 永不直注 Prompt · 仅按次授权访问         │
  │   [L1 画像与长期记忆]        按场景归类的事实、偏好与项目背景            │
  │   [L2 方法论与行为准则]      个人工程品味、决策框架、踩坑清单            │
  │   [L3 Skills 与工具]         可跨平台挂载的 SKILL.md 与 MCP 清单        │
  │                                                                      │
  │   [提炼引擎 + 审阅收件箱]    自动总结候选项 → 人工确认后入库             │
  └──────────────────────────────────────────────────────────────────────┘
```

## 核心能力

- **四层个人上下文模型（按形态与敏感度严格隔离）**
  - **L0 · 加密保险库（Vault）**：主动管理各类账号密码、实名身份字段、关键证件照片与签名等二进制文件。本地强加密并结合系统钥匙串保护，**绝不写入系统提示词**；仅通过 MCP 按需请求，触发**即时人工授权（JIT Approval）**、临时文件自动销毁与不可篡改审计日志。
  - **L1 · 个人画像与长期记忆**：面向人的明文 Markdown + YAML 元数据存储，支持 Git 版本回溯与溯源。
  - **L2 · 个人方法论与准则**：沉淀跨会话提炼的编码规范、思考框架、写作风格与「绝不再犯」清单。
  - **L3 · 可迁移 Skills 与工具**：统一维护 `SKILL.md` 技能包、脚本与 MCP 模板，按场景精准分发。
- **场景化分类与选择性挂载（Scene Isolation）**
  - 将记忆、方法论、Skills 和保险库权限统一归入可组合的 **Scene（场景）**（如 `core`、`coding`、`indie-dev`、`life-admin`、`writing`、`private`）。
  - 为每个 Harness 单独配置最小权限挂载：例如给 Claude Code 仅挂载 `[core, coding]`（`vault: deny`），给生活自动化 Harness 挂载 `[core, life-admin]`（`vault: ask`）。
- **跨 Harness 自动提炼闭环（带人工审阅收件箱）**
  - 增量扫描各 Harness 会话日志（原生 Rust `zstd` 解码支持 DeepSeek Harness 日志），**先确定性脱敏再提炼**，自动抽取「长期记忆 / 个人方法论 / Skill 草案 / 凭证登记提示」并归类场景；所有结果先进入 **Review Inbox**，经你确认/编辑/合并后再正式入库，彻底杜绝记忆污染。
- **新 Harness 一键接入与外科手术式配置管理**
  - 自动备份原配置，无损投影精简规则块、Skills 软链与带作用域的 MCP 配置，支持一键干净卸载回滚（`detach`）。
  - 首批内置支持 **Claude Code**、**Codex**、**Antigravity**、**DeepSeek Harness (`dsh`)**，同时提供声明式 `adapter.toml` 规范，几分钟即可接入任意全新 Harness。
- **Agent Files 指令文件自动雷达与可视化编辑（彻底消灭冷启动）**
  - 自动发现全部全局 Harness 指令文件（`CLAUDE.md`、`AGENTS.md`、`GEMINI.md`、`dsh`）与自定义工作区下的项目级指令文件（`AGENTS.md`、`CLAUDE.md`、`.cursorrules`、`.cursor/rules/*.mdc`、`copilot-instructions.md`）。
  - 可视化分区编辑器自动隔离「你的手写规则」与「PContext 托管场景块」，支持保存前 **实时 Unified Diff 预览**、**一键去重整理**、**缺失模板自动生成**、**时光机历史快照一键回滚**，以及 **反向一键吸收**（脱敏提取已有 `CLAUDE.md`/`AGENTS.md` 规则进 PContext，全 Harness 共享）。
  - **本机 Skills 雷达**：自动扫描并去重汇总你所有 Harness 目录下已有的 Skills，选择场景一键纳管。
  - **Token 预算进度条 + 上下文路由诊断器 + 后台定时增量采集**：随时诊断每条任务命中的场景/规则/Skills，杜绝上下文膨胀。
- **全 Rust 统一技术栈 + Magpie 式多端体验**
  - **单一本地 Rust 守护进程**（`127.0.0.1:4720`），内置严格 Loopback Origin / CSRF 安全守卫（拦截一切恶意网页跨站访问），统一承载 REST API、SSE 实时审批推送与内嵌 Web UI。
  - **轻量原生桌面应用**（Tauri v2 系统 WebView + 菜单栏常驻 + 无竞态预绑定启动 + 收到 JIT 敏感授权请求时系统原生通知并自动置顶窗口）。
  - **7 页签中英双语控制台（`中文 / EN`）**（`crates/pcontext-ui`，纯 Rust Leptos 0.7 WASM）：每个 Harness 独立交互式**场景切换胶囊**、挂载前**编译结果与 Token 实时预览**、`+ 接入新 Harness` 向导、支持行内编辑与**一键沉淀为 L3 Skill** 的审阅收件箱、FTS5 全文检索、Skills 技能库、多字段模板化保险库（点击揭秘 + 内存直出 `no-store` 加密证件照预览）、DeepSeek / OpenAI / Magpie 本地网关 / Ollama 提炼模型一键预设与不可篡改审计日志。
  - **单二进制 CLI & MCP**（`pcontext`），命令行与自动化脚本零门槛调用。

## 预期使用体验

```bash
# 初始化本地个人上下文中枢（~/.pcontext）
pcontext init

# 主动录入加密身份信息与关键证件照（归入 life-admin 场景）
pcontext vault add identity --file ./identity.toml --scene life-admin
pcontext vault add asset id-front ./id_front.jpg --scene life-admin --policy ask

# 从多个 Harness 近期会话中自动提炼记忆、方法论与 Skill 草案
pcontext sync --from claude-code,codex,antigravity,dsh

# 打开本地 Web 控制台或桌面应用，在 Review Inbox 中审阅入库并管理场景
pcontext web

# 一键接入任意 Harness，按需选择挂载场景与保险库权限
pcontext attach claude-code --scenes core,coding --vault deny
pcontext attach codex       --scenes core,coding --vault deny
pcontext attach antigravity --scenes core,coding,indie-dev --vault metadata-only
pcontext attach dsh         --scenes core,life-admin --vault ask
```

## 快速开始（V0.1 – V0.3 全部可用）

```bash
git clone https://github.com/xliang-L/pcontext.git
cd pcontext

# 可选：编译纯 Rust Leptos WASM 前端界面（自动嵌进 pcontext-daemon）
rustup target add wasm32-unknown-unknown
(cd crates/pcontext-ui && trunk build --release)

# 安装单二进制 Rust CLI（pcontext）
cargo install --path crates/pcontext-cli

# 1. 初始化 ~/.pcontext 与 L0 加密保险库（系统钥匙串或口令）
pcontext init
pcontext vault init --keychain   # 或：--passphrase "<你的口令>"
pcontext doctor

# 2. 加密录入身份字段与证件照（永不直接写进 Prompt）
pcontext vault add-record cn-identity --kind identity --label "个人实名资料" --scenes life-admin --field full_name="..." --field phone="..."
pcontext vault add-asset  cn-id-front ./id_front.jpg --label "身份证正面" --scenes life-admin

# 3. 跨 Harness 自动采集脱敏并提炼候选记忆/方法论进入审阅收件箱
pcontext sync --offline          # 零 API 离线模式（配置 DEEPSEEK_API_KEY / OPENAI_API_KEY 自动启用 LLM 提炼）
pcontext inbox list

# 4. 按场景选择性挂载到任意 Harness（支持 --dry-run 预览与 detach 干净回滚）
pcontext attach claude-code --scenes core,coding --dry-run
pcontext attach claude-code --scenes core,coding --vault deny
pcontext attach codex       --scenes core,coding --vault deny
pcontext attach antigravity --scenes core,coding --vault deny
pcontext attach dsh         --scenes core,life-admin --vault ask-each-time

# 5. 启动 Magpie 式本地 Web 控制台或 Tauri v2 原生菜单栏桌面应用
pcontext web                                                   # 浏览器访问 http://127.0.0.1:4720
cargo run --manifest-path apps/pcontext-desktop/Cargo.toml     # 原生菜单栏桌面应用
```

## 设计文档

- **[RFC-0001：系统架构设计](./docs/RFC-0001-architecture.md)** — 完整说明四层存储模型、场景编译器、L0 加密保险库与 JIT 授权协议、跨 Harness 提炼管道、全 Rust Cargo Workspace 结构及多端交互设计。
- **[Harness 适配器规范](./docs/HARNESS-ADAPTERS.md)** — 详细定义 Claude Code、Codex、Antigravity、DeepSeek Harness (`dsh`) 四大 Harness 的接入路径、外科手术式配置编辑规则、日志采集格式与自定义 `adapter.toml` 扩展标准。

## 演进路线

- [x] **V0.0 · 架构与规范** — 完成架构 RFC、安全模型与四大 Harness 适配器规范。
- [x] **V0.1 · Rust 核心 + 单向挂载 + 作用域 MCP** — 完成 Cargo Workspace（`pcontext-core` / `pcontext-adapters` / `pcontext-mcp` / `pcontext-cli`）、`~/.pcontext` 存储、Scene DAG 编译器、四大 Harness `attach`/`detach`/`--dry-run`、声明式 `adapter.toml`、SQLite FTS5 检索与场景隔离 MCP Server。
- [x] **V0.2 · 加密保险库 + 本地 Daemon + Magpie 式 Web/桌面应用** — 完成 `pcontext-vault`（XChaCha20-Poly1305 + Argon2id / OS Keychain + 加密证件二进制库 + TTL 自动擦除 + SQLite 审计日志）、`pcontext-daemon`（`127.0.0.1:4720` Axum REST + SSE 实时 JIT 授权调度）、纯 Rust Leptos 0.7 WASM Web 控制台（`pcontext-ui`）、Tauri v2 菜单栏桌面应用（`apps/pcontext-desktop`）以及 MCP JIT 授权工具（`pcontext_vault_list` / `pcontext_vault_request`）。
- [x] **V0.3 · 跨 Harness 自动提炼闭环 + Review Inbox** — 完成 `pcontext-distill`（四大 Harness 增量游标日志采集含 `dsh` 原生 `zstd` 解码与 T3 Code Antigravity 路径、确定性敏感信息脱敏、离线启发式 + DeepSeek/OpenAI/Magpie/Ollama 双模式提炼记忆/方法论/Skill、去重与行内可编辑审阅收件箱）。
- [x] **V0.4 · 指令文件雷达工作台 + 现有 Skills 一键纳管 + 后台自动采集** — 完成全局与项目级 `AGENTS.md`/`CLAUDE.md`/`GEMINI.md`/`.cursorrules` 自动扫描、分区可视化编辑器 + Unified Diff 预览 + 一键去重 + 时光机快照回滚 + 脱敏反向吸收（`pcontext scan` / `pcontext absorb`）、本机 Skills 去重雷达一键纳管、Token 预算条、任务路由诊断器、后台定时采集与桌面菜单栏角标。
- [ ] **V0.5 · 原生分发与跨设备迁移** — macOS TouchID 生物识别解锁/审批、端到端加密迁移包（`.pctx.enc`）、1Password/Bitwarden 桥接、语义+全文混合检索、GitHub Release 自动构建 `.dmg` 与预编译 CLI。

## 项目状态

🚀 **v0.4.0 已全面实现并通过验证** — 全 Rust 核心、L0 加密保险库与 JIT 按次审批、Loopback 跨站安全守卫、Agent Files 可视化 Diff 工作台、本机 Skills 雷达、8 页签双语 Leptos WASM Web 控制台与 Tauri v2 菜单栏桌面端均已跑通。欢迎交流想法与提交新 Harness 适配提案。

## 开源协议

[MIT](./LICENSE) © 2026 xliang-L
