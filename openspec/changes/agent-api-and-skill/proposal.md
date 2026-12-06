# AI Agent 接口与全局 Skill

## 背景与用户原话

> 给这个项目加一个暴露给AI操作的便捷的接口，包括但不限于各类邮件查询和查看，以及编辑和发送等等（发送要用户确认），并且做好skill配置成我们的全局skill，在前端设置中加一个skill页面便于给任何agent配置skill

## 已确认决策（2026-12-04）

1. **形态**：运行中的 `mailbox-app` 内托管本机回环 JSON 接口；另出极小的控制台 CLI `mailbox-agent.exe` 作为 agent 入口。不做 MCP。
   - 理由：GUI 持有单实例锁、SQLCipher 库与 Credential Manager 凭据，独立进程不能安全并发访问数据，接口宿主只能是 GUI 进程。
2. **确认通道**：发送与删除走 **GUI 弹窗确认**（agent 无法伪造）。CLI 阻塞等待用户决定；拒绝、超时、应用锁定都返回明确状态。
3. **开放能力**：查询/查看；标记（已读/未读/星标）、移动、归档、标签；草稿新建/修改/回复/转发；立即同步。删除与发送需确认。
4. **Skill 页面**：自动探测本机 agent 的全局 skill 目录 + 自定义目录，一键安装/更新/卸载，显示状态。

## 架构

```
agent ──exec──> mailbox-agent.exe ──HTTP 127.0.0.1:<随机端口> + Bearer token──> mailbox-app (agent_api)
                                                                         │
                                       读写 ─> mailbox-service 既有服务函数   │ 发送/删除
                                                                         └─> AppEvent::AgentConfirmRequested
                                                                              └─> GUI 确认卡 ─> resolve(id, 决定)
```

### 1. 服务端 `crates/service/src/agent_api/`（无 UI 耦合）

- **开关**：设置项 `agent_api.enabled`，默认关闭。关闭时不监听端口、删除端点文件。
- **端点文件**：`<用户配置目录>/agent-api.json` = `{version, port, token, pid}`，启用并监听成功后原子写入，退出/关闭时删除。token 为 ≥128 bit 随机值，可在设置里重置（重置后旧 token 立即失效）。token 不进 SQLite 与日志。
- **传输**：`127.0.0.1:0`，`GET /v1/health`（无需 token，仅返回 `{ok, version}`），`POST /v1/call`，体 `{method, params}`，响应 `{ok:true, data}` 或 `{ok:false, error:{code, message}}`。
  - 鉴权：`Authorization: Bearer` 常量时间比较；带 `Origin` 头或 `Host` 不是回环地址的请求一律拒绝（防浏览器/DNS rebinding）；请求体上限 8 MiB。
- **全局拒绝**：应用锁定时除 health 外返回 `APP_LOCKED`；`observe_only` 模式拒绝写操作。账户只读策略沿用既有服务函数校验，不另行硬编码。
- **方法表**（参数 camelCase，内部映射到既有 DTO；返回为 agent 精简过的 JSON，不透传内部大结构）：

| 方法 | 说明 | 确认 |
| --- | --- | --- |
| `methods` | 列出全部方法、参数说明与示例 | — |
| `accounts.list` | 账户（id、地址、显示名、协议、状态、只读） | — |
| `folders.list {accountId?}` | 文件夹（id、显示名经 folder_presentation 同口径、special use、未读数） | — |
| `messages.list {folderId? \| unified:true, limit≤200, offset, unreadOnly?}` | 信封列表 | — |
| `messages.search {query, accountId?, folderId?, limit≤200, offset}` | 复用高级搜索语法 | — |
| `messages.thread {threadId, limit, offset}` | 会话 | — |
| `messages.get {messageId, format: text\|html\|both, maxChars?}` | 头部 + 正文（默认纯文本，HTML 转文本）+ 附件元数据；**不隐式标读** | — |
| `attachments.save {messageId, attachmentId, path}` | 存附件到指定路径（不覆盖已存在文件） | — |
| `messages.mark {messageIds, seen?, flagged?}` | 批量 | — |
| `messages.move {messageIds, targetFolderId}` / `messages.archive {messageIds}` / `messages.label {messageIds, add?, remove?}` | 批量，逐项结果 | — |
| `drafts.list {accountId?}` / `drafts.save {draftId?, accountId, identityId?, to, cc, bcc, subject, textBody, replyToMessageId?, forwardMessageId?}` | 新建或覆盖草稿；回复/转发自动带引用与 In-Reply-To | — |
| `sync.now {accountId?}` | 触发立即收信，返回已排队 | — |
| `messages.send {draftId? \| 完整撰写字段, timeoutSec≤900=300}` | 弹窗确认后发送 | **是** |
| `messages.delete {messageIds, timeoutSec}` | 弹窗确认后删除（移入垃圾箱语义沿用既有 batch Delete） | **是** |

- **确认流程** `agent_api/confirm.rs`：
  - 生成 `PendingConfirmation {id, kind, created_at, summary, frozen_payload}`，广播 `AppEvent::AgentConfirmRequested(id)` 并唤醒主窗（`tray::request_wakeup_main_window`）。
  - 用户决定 `Approve | SaveDraft(仅发送) | Reject`；超时自动 Reject 并从队列移除；应用锁定时清空全部待确认并返回 `APP_LOCKED`。
  - **所见即所发**：批准后发送的是确认卡展示的冻结快照；以确认 id 作为 `send_intent_id`，CLI 重试不重复发送。
  - 返回 `{status: sent|queued|saved_draft|rejected|timeout, ...}`。
- **审计**：内存环形缓冲最近 200 条 `{time, method, ok, errorCode}`（不含邮件内容），设置页展示。

### 2. CLI `crates/agent-cli`（bin `mailbox-agent`，控制台子系统）

- 仅依赖 reqwest（blocking 或单线程 tokio）、serde、serde_json；不依赖 GPUI/storage。端点文件路径与 `mailbox-core` 的配置目录解析一致（用测试锁定）。
- 用法：`mailbox-agent call <method> [--params '<json>' | --params-file <path>]`，以及友好子命令 `status / methods / accounts / folders / list / search / read / thread / mark / move / archive / label / delete / draft / send / sync / save-attachment`。
- 输出：stdout 永远是单个 JSON；退出码 `0` 成功、`2` 用法错误、`3` 应用未运行或接口未启用、`4` 鉴权失败、`5` 用户拒绝、`6` 等待确认超时、`7` 应用锁定、`1` 其他。错误信息给出下一步提示（例如“请让用户打开 Mailbox 并在 设置 → AI 接口与 Skill 中启用”）。
- Windows 下 UTF-8 输出，参数支持 `@file` 读取长正文。

### 3. Skill 源与安装器

- 源文件：仓库 `skills/mailbox/SKILL.md`（frontmatter 含 `name: mailbox`、中英触发词 description、`generated-by: mailbox-app` 标记）。内容：何时使用、前置条件、命令速查、确认语义（绝不尝试绕过；告诉用户去 Mailbox 窗口确认）、隐私（邮件内容敏感，未经用户要求不转交其他外部服务）、典型工作流示例。安装时把 `{{MAILBOX_AGENT}}` 替换为 `mailbox-agent.exe` 绝对路径。经 `include_str!` 嵌入应用。
- 安装器 `agent_api/skills.rs`：
  - 探测目标：Claude `~/.claude/skills`（正本，`~/.claude` 存在即显示）；其余仅在 skills 目录真实存在时显示——`~/.claude_*/skills`、Codex `~/.codex/skills`、通用 `~/.agents/skills`、Pi `~/.pi/agent/skills`、`~/.pi/skills`、Kiro `~/.kiro/skills`、Cursor `~/.cursor/skills`、Antigravity `~/.gemini/antigravity/skills`、Antigravity CLI `~/.gemini/antigravity-cli/skills`、Gemini `~/.gemini/config/skills`、`~/.gemini/skills`、OpenCode `~/.config/opencode/skills`，以及用户自定义目录（持久化到配置）。（2026-12-04 修正：原“父目录存在即显示”会把 agent 不读取的猜测路径显示为未安装。）
  - 本机现状：`~/.claude/skills` 是 git 仓库正本；`.claude_account2/.agents/.pi/.kiro` 的 `skills` 整目录 junction 到正本；`.codex/skills` 下逐个 skill junction。安装器解析 junction 后按**真实目录去重**，经由正本共享的目标显示“经由 Claude 正本共享”。
  - 安装：写入正本 `~/.claude/skills/mailbox/`（无 `~/.claude` 时写入用户选择的第一个目标）；其余真实目录建 `mailbox` 目录 junction 指向正本（`mklink /J`），失败回退为复制。
  - 状态：`未安装 / 已安装 / 可更新（内容哈希不同）/ 冲突（同名目录无 generated-by 标记）`。冲突时不覆盖。
  - 卸载：junction 只删链接本身；真实目录仅在含 `generated-by: mailbox-app` 标记时删除。不对正本 git 仓库做任何 git 操作。

### 4. GUI

- 设置新增 `SettingsTab::Agents`（中「AI 接口与 Skill」/ 英「Agents & skills」），放在「应用与隐私」组，图标沿用现有 icon 集。
  - 接口区：启用开关、监听状态与端口、CLI 绝对路径（复制）、重置 token、最近调用审计。
  - Skill 区：探测到的 agent 表格（名称、目录、状态、安装/更新/卸载），「全部安装/更新」，自定义目录输入与添加/移除，可复制的“给任意 agent 的一句话提示”。
- 确认卡：shell 级模态覆盖层，消费 `AgentConfirmRequested`，多请求排队。发送卡显示账户/身份、收件人/抄送/密送、主题、正文（可滚动纯文本）、附件；删除卡显示数量与前若干封主题/发件人。按钮「发送 / 存为草稿 / 拒绝」或「删除 / 拒绝」；**默认焦点在拒绝，Enter 与单键快捷键不触发批准**；显示倒计时。
- 文案全部进 `catalog.json` 中英双语；主题 token 用 `MailboxTheme`。

## 非目标

- 不做 MCP、不做远程/局域网访问、不在 GUI 未运行时离线访问数据、不开放账户增删与设置修改。

## 验收

- 门禁：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`python scripts/verify_reliability.py release`（同时产出 `mailbox-agent.exe` ARM64 控制台程序）。
- 测试覆盖（新增代码 ≥80%），含非 mock 真实回环测试：真实起服务 + 真实 CLI 进程调用 health/鉴权失败/Origin 拒绝/方法分发；确认流程的批准、拒绝、超时、锁定、重复 intent 不重发；安装器在临时目录覆盖 junction、去重、冲突、卸载安全。
- 主线程真实环境验收：真实配置下启用接口，CLI 只读查询真实邮件；发送走拒绝与存草稿路径；真实外发仅在用户授权后自发自收验证。
