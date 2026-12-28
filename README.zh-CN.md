# PContext

<p align="center">
  <strong>Personal Context, Owned by You.</strong><br/>
  一个本地优先、全 Rust 构建的个人上下文中枢：统一管理加密身份授权网关（L0）、长期记忆（L1）、个人方法论（L2）与 Skills（L3），并按「场景」安全、选择性地投影到任意 AI Harness。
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

今天我们每天都在同时使用多个 AI Harness——**Claude Code**、**Codex**、**Antigravity**、**DeepSeek Harness (`dsh`)**、Cursor 等——但它们彼此完全割裂：

- **上下文孤岛**：每个 Harness 都有自己的 `CLAUDE.md`、`AGENTS.md`、`skills/`、MCP 配置和会话日志；每换一个新工具，都要重新教一遍「我是谁、我的规范是什么、我有哪些技能」。
- **经验流失**：日常在各个 Session 里沉淀下来的个人方法论、踩坑教训、高频工作流，全散落在各自的聊天记录里，无法跨工具复用。
- **全量注入既危险又污染上下文**：把实名身份、账号、证件照片塞进写代码的 Harness 是严重的安全隐患；把无关记忆塞进后端调试则会迅速吃光 Token、拉低效果。

**PContext** 致力于成为 AI 原生个人的 **本地上下文底座（Local-First Personal Context Hub）**：全栈采用 **Rust** 构建，提供类似 **Magpie** 的多端协同体验（本地守护进程 + 原生轻量桌面/菜单栏应用 + 内嵌 6 页签双语 Web 控制台 + CLI + 作用域热重载 MCP Server）。

```text
  Claude Code / Codex / Antigravity / DeepSeek Harness (dsh) / 任意新 Harness
       │                                                              ▲
       │  (1) 增量采集会话日志 + 本地先脱敏                             │  (4) 按「场景」选择性挂载与一键同步
       ▼                                                              │      • 静态投影（中英精准 Token 预算 + Skills）
  ┌───────────────────────────────────────────────────────────────────┴──┐
  │                        PContext Local Daemon                         │
  │    (127.0.0.1 · 会话令牌鉴权 · Web 控制台 · 桌面应用 · CLI · 热重载 MCP)  │
  │                                                                      │
  │   [L0 Vault · Agent JIT 网关] 实名身份、证件照与高频填表字段           │
  │                              → 永不直注 Prompt · 按次弹窗授权 + 自动锁定│
  │   [L1 画像与长期记忆]        按场景归类的事实、偏好与项目背景（支持归档）│
  │   [L2 方法论与行为准则]      个人工程品味、决策框架、踩坑清单            │
  │   [L3 Skills 与工具]         可跨平台挂载的 SKILL.md（支持在线编辑）     │
  │                                                                      │
  │   [提炼引擎 + 批量审阅收件箱] 离线/LLM 提炼 → 人工批量审阅入库           │
  └──────────────────────────────────────────────────────────────────────┘
```

## 核心能力

- **四层个人上下文模型（严格安全隔离 + 完整增删改查）**
  - **L0 · 加密保险库（Agent JIT 授权网关）**：专用于实名身份字段、关键证件照与高频填表资料。XChaCha20-Poly1305 独立加密 + OS Keychain / Argon2id，**绝不写入系统提示词**；提供**空闲自动锁定**、**每启动随机 256-bit 会话令牌鉴权**（防本机任意进程 `curl` 绕过与跨端口 CSRF）、即时人工审批（JIT Approval）、一键复制、内存直出 `no-store` 证件预览与不可篡改审计日志。
  - **L1 · 个人画像与长期记忆**：面向人的明文 Markdown + YAML 存储，支持在线编辑、**归档/恢复（Archived）**与按需刷新的 SQLite FTS5 全文检索。
  - **L2 · 个人方法论与准则**：跨会话沉淀编码规范、决策框架与避坑清单，按优先级与**中英双语精准 Token 预算**静态编译投影。
  - **L3 · 可迁移 Skills 与本机雷达**：自动扫描并去重汇总本机全部 Harness 的外部 Skills，支持**勾选批量纳管/同步更新**，并可在控制台直接在线编辑 `SKILL.md` 与归属场景。
- **场景隔离、同步感知与 MCP 热重载**
  - 按可组合的 **Scene（场景）**（如 `core`、`coding`、`life-admin`、自定义场景）做最小权限挂载，删除场景时自动执行**引用完整性保护**。
  - 修改记忆/方法论/Skills 后自动检测已挂载 Harness 的 **待同步（Out-of-Sync）** 状态，支持工作台**一键全量重投影**（`pcontext reapply`）或在设置中开启**变更后自动同步**。
  - 挂载更新采用 **Patch 合并**，不会覆盖你的 `max_static_tokens`、`write_policy`、`allowed_scenes` 与 `ephemeral_ttl_seconds` 高级参数；运行中的 **MCP Server 实时热重载 Binding**，改完权限无需重启 Harness。
- **Agent Files 指令文件雷达工作台**
  - 自动发现全局与工作区项目级 `CLAUDE.md`、`AGENTS.md`、`GEMINI.md`、`.cursorrules`、`.cursor/rules/*.mdc`、`copilot-instructions.md`。
  - 分区可视化编辑器自动隔离「手写规则区」与「PContext 托管场景块」，支持保存前 **Unified Diff 预览**、**一键去重整理**、**模板生成**、**时光机历史快照回滚**与**脱敏反向吸收**。
- **跨 Harness 自动提炼与批量审阅收件箱**
  - 增量扫描四大 Harness 会话日志（含 `dsh` 原生 `zstd` 解码与 T3 Code Antigravity 路径），**本地先脱敏再提炼**；支持离线启发式与 OpenAI / DeepSeek / Magpie 本地网关 / Ollama（内置连通性测试与清晰的 LLM 回退告警）。
  - 支持行内修改标题/正文/场景/类型/优先级、**批量批准/批量忽略**、查看历史记录、一键沉淀为 L3 Skill；检测到敏感凭证提示（Vault Hint）时自动引导至 L0 保险库录入，避免污染明文记忆。
- **6 页签双语控制台（`中文 / EN`）+ 主流工具一键预设**
  - 精简收敛为 **6 大清晰入口**：`工作台`、`提炼收件箱`、`知识与技能（记忆/Skills/场景）`、`指令文件`、`L0 保险库（资产/审计日志）`、`设置`。
  - 内置 **3 步零摩擦冷启动向导**、可点击跳转统计卡、全部危险操作二次确认，以及 **Cursor / Windsurf / OpenCode / Cline / GitHub Copilot** 一键适配器模板预设。

## 快速开始（v0.5.0 实测可用）

```bash
git clone https://github.com/xliang-L/pcontext.git
cd pcontext

# 可选：重新编译纯 Rust Leptos WASM 前端（自动嵌入 pcontext-daemon）
rustup target add wasm32-unknown-unknown
(cd crates/pcontext-ui && trunk build --release)

# 安装单二进制 Rust CLI（pcontext）
cargo install --path crates/pcontext-cli

# 1. 初始化 ~/.pcontext 与 L0 加密保险库（系统钥匙串或主口令）
pcontext init
pcontext vault init --keychain   # 或：--passphrase "<你的口令>"
pcontext doctor

# 2. 零冷启动：扫描本机指令文件与 Skills，反向吸收或批量纳管
pcontext scan --workspace ~/Projects
pcontext absorb ~/.claude/CLAUDE.md --scenes coding
pcontext skill adopt --all --scenes coding

# 3. 录入/编辑个人规则与加密身份资料
pcontext methodology add --title "Rust 错误处理" --body "库 crate 使用 thiserror，入口使用 anyhow。" --scenes coding --priority high
pcontext methodology edit rust-error --priority critical
pcontext vault add-record cn-identity --kind identity --label "个人实名资料" --scenes life-admin --policy ask-each-time --field full_name="..." --field phone="..."
pcontext vault add-asset  cn-id-front ./id_front.jpg --label "身份证正面" --scenes life-admin --policy ask-each-time

# 4. 跨 Harness 自动采集脱敏并提炼候选进入收件箱
pcontext sync --offline          # 离线模式（配置 DEEPSEEK_API_KEY / OPENAI_API_KEY 或在设置页配置本地网关即启用 LLM）
pcontext inbox list

# 5. 按场景选择性挂载到任意 Harness（支持 --dry-run 预览、reapply 同步与 detach 干净回滚）
pcontext attach claude-code --scenes core,coding --vault deny --dry-run
pcontext attach claude-code --scenes core,coding --vault deny
pcontext attach codex       --scenes core,coding --vault deny
pcontext attach antigravity --scenes core,coding --vault deny
pcontext attach dsh         --scenes core,life-admin --vault ask-each-time
pcontext reapply            # 变更记忆/Skills 后一键重新投影全部已挂载 Harness

# 6. 启动带会话鉴权的本地 Web 控制台或 Tauri v2 原生菜单栏桌面应用
pcontext web                                                   # 自动附带一次性会话令牌打开 http://127.0.0.1:4720
cargo run --manifest-path apps/pcontext-desktop/Cargo.toml     # 原生菜单栏桌面应用
```

## 设计文档

- **[RFC-0001：系统架构设计](./docs/RFC-0001-architecture.md)** — 完整说明四层存储模型、场景编译器、L0 加密保险库与 JIT 授权协议、跨 Harness 提炼管道、全 Rust Cargo Workspace 结构及多端交互设计。
- **[Harness 适配器规范](./docs/HARNESS-ADAPTERS.md)** — 详细定义 Claude Code、Codex、Antigravity、DeepSeek Harness (`dsh`) 四大 Harness 的接入路径、外科手术式配置编辑规则、日志采集格式与自定义 `adapter.toml` 扩展标准。

## 演进路线

- [x] **V0.0 · 架构与规范** — 完成架构 RFC、安全模型与四大 Harness 适配器规范。
- [x] **V0.1 · Rust 核心 + 单向挂载 + 作用域 MCP** — 完成 Cargo Workspace、Scene DAG 编译器、四大 Harness `attach`/`detach`/`--dry-run`、声明式 `adapter.toml`、SQLite FTS5 与场景隔离 MCP Server。
- [x] **V0.2 · 加密保险库 + 本地 Daemon + Web/桌面应用** — 完成 `pcontext-vault`（XChaCha20-Poly1305 + Argon2id / OS Keychain + 加密证件库 + TTL 自动擦除 + 审计日志）、`pcontext-daemon`、Leptos 0.7 WASM Web 控制台与 Tauri v2 菜单栏桌面端。
- [x] **V0.3 · 跨 Harness 自动提炼闭环 + Review Inbox** — 完成四大 Harness 增量游标日志采集（含 `dsh` 原生 `zstd` 解码与 T3 Code Antigravity 路径）、本地敏感信息脱敏与离线/LLM 双模式提炼。
- [x] **V0.4 · 指令文件雷达工作台 + 外部 Skills 雷达 + 后台自动采集** — 完成全局与项目级指令文件扫描、分区 Diff 编辑器、一键去重、时光机回滚、脱敏反向吸收与路由诊断。
- [x] **V0.5 · 产品闭环与安全加固** — 完成每启动 256-bit 会话令牌鉴权（封堵同机未授权 `curl` 绕过与跨端口 CSRF）、Vault 空闲自动锁定与锁库唤醒通知、待同步检测 + 一键全量重投影（`pcontext reapply`）与自动重投影、MCP Binding 热重载、中英双语精准 Token 估算、全实体完整 CRUD + 归档 + 引用保护 + 危险操作二次确认、收件箱批量操作与 Vault Hint 跳转、外部 Skills 批量纳管、主流 Harness 一键预设、以及精简收敛的 6 页签双语控制台与 3 步冷启动向导。
- [ ] **V0.6 · 生物识别与跨设备生态** — macOS TouchID 生物识别解锁/审批、端到端加密迁移包（`.pctx.enc`）、1Password / Bitwarden CLI 桥接、语义+全文混合检索、GitHub Release 自动构建 `.dmg` 与预编译 CLI。

## 项目状态

🚀 **v0.5.0 已全面实现并通过测试** — 安全加固、完整 CRUD 闭环、MCP 热重载、待同步自动投影、Agent Files 工作台、6 页签双语 Leptos WASM 控制台与 Tauri v2 桌面端均已跑通。

## 开源协议

[MIT](./LICENSE) © 2026 xliang-L
