# Project Context

> 本文件为 OpenSpec 提供项目级背景，所有 change artifact 在生成时都会读取此处约定。

## Purpose

一款基于 Rust 的**多邮箱管理桌面客户端**（代号 `mailbox`），功能覆盖范围对标并不低于「网易邮箱大师」与「Foxmail」。

核心定位（结合两款竞品短板形成差异化）：

- **像 Foxmail 一样本地高性能**：Rust + SQLite 本地存储，支撑百万级邮件、大本地库。
- **像网易邮箱大师一样跨端与易接入**：云端配置引擎式一键添加、统一收件箱、多账户聚合。
- **补两者空白**：OAuth 顺滑且不绑定设备数上限、本地库加密（隐私）、（远期）独立移动端。

首期目标平台：**仅 Windows**（x86_64 / arm64-windows 优先）。但 core 引擎按平台无关设计，为远期跨端预留。

## Tech Stack

GUI / 应用框架：

- **Tauri 2.x**：Rust 后端 + Web 前端。富文本/HTML 邮件渲染走 WebView，UI 还原度高、体积远小于 Electron。
- **前端框架：React + Vite**（TypeScript）。配色用 CSS 变量 token 系统（框架无关），由 React ThemeProvider 驱动主题切换。

Rust core 协议栈（优先 MIT/Apache-2.0 许可，规避 GPL/AGPL 传染）：

| 环节 | 选型 | 备注 |
|---|---|---|
| MIME 解析 | `mail-parser`（Stalwart 系） | 零拷贝、100% safe、最成熟 |
| MIME 构建 | `mail-builder`（Stalwart 系） | 出站邮件构建 |
| SMTP 发送 | `lettre`（主）/ `mail-send` | async + 多 TLS；XOAUTH2 需自拼 SASL |
| IMAP（async） | `async-imap`（稳）/ `imap-client`+`imap-next`（新，sans-IO） | 选型前需做 IDLE 可靠性 PoC |
| POP3 客户端 | 自实现（生态空白，协议简单） | — |
| JMAP 客户端 | 自实现（参考 meli functional / Stalwart 服务端反推） | 生态空白 |
| Exchange/EWS | Microsoft Graph API（M365 优先）+ EWS SOAP（自建 Exchange，远期） | Rust 无成熟 EWS crate |
| OAuth2 | `oauth2` crate + `keyring`（凭据存 Windows Credential Manager） | 各家差异大，最大工程量来源 |
| 本地存储 | `rusqlite` + SQLite（FTS5 全文索引），敏感场景 `sqlcipher` | 参考 meli / Delta Chat |
| 全文中文分词 | `jieba-rs`（FTS5 自定义 tokenizer） | 中文场景必须提前解决 |
| 异步运行时 | `tokio` | 全异步 |
| DKIM/SPF/DMARC | `mail-auth`（Stalwart 系） | 收发验证 |

架构范式（借鉴 Delta Chat + Mailspring）：

- **Rust core 引擎单点**：持有 DB、配置、账户后台 worker；协议层用 trait 后端抽象（IMAP/POP3/JMAP/EWS 统一接口，借鉴 himalaya `email-lib`）。
- **core 与 UI 解耦**：sync engine 可作为独立模块/进程，Tauri 前端通过命令/事件（或 JSON-RPC）调用 core，为远期多端（FFI / RPC）预留。
- **本地存储三分层**（借鉴 Stalwart）：元数据库 / 正文 blob / 全文索引分离，利于大附件与海量邮件。
- 同步：增量同步 + IMAP IDLE 推送 + 退避式 fake-idle 兜底（Delta Chat 范本）。

## Project Conventions

### Code Style

- 交流、注释、文档语言：**简体中文**。
- Rust 标准 `rustfmt` + `clippy`（CI 必过）；模块按 capability 划分 crate（workspace）。
- 命名：crate/模块 snake_case；类型 PascalCase。

### Architecture Patterns

- Cargo **workspace 多 crate**：core 引擎、协议后端、存储、Tauri 应用分 crate。
- 协议后端用 trait + enum 分发；协议解析与 IO 解耦（参考 imap-next sans-IO）。
- 账户模型：账户(account) → 身份(identity，账户内可多发信身份) → 文件夹/邮箱（参考 Thunderbird/meli）。
- 应用设置、SQLite DB 与 blob 数据统一位于 `~/.config/mailbox/`；设置从 `settings.json` 加载和修改。敏感信息（密码/token/OAuth refresh）一律走 `keyring`，禁止落库明文；`.env` 仅用于开发/测试沙箱变量。

### Testing Strategy

- 测试目录 `tests/`，长期测试 `tour/` 子目录；覆盖率 ≥ 80%，关键路径 ≥ 90%。
- 必须含**非 mock 的真实协议环境测试**。当前项目约束禁止 Docker：Windows 本地优先用原生 Stalwart 服务或 GreenMail standalone(JRE)；没有本机服务时使用 `.env` 中的 `MAILBOX_SANDBOX_*` 外部/局域网沙箱端点跑被忽略的真实协议测试。Dovecot 仅作为非 Windows/远程沙箱候选。
- 协议选型类决策（如 IMAP IDLE 库）须先 PoC 验证再固化。
- 工具：`cargo test` + `cargo llvm-cov`（覆盖率门槛 80）。

### Git Workflow

- 主分支 `main`；功能分支开发。
- 提交信息格式：`<type>(<scope>): <desc>`（type: feat/fix/docs/test/refactor/chore）。
- 关键节点用 `git notes` 记录（修改前/实现时/完成时/Debug 批准后）。
- 每次 commit 后附 git notes（任务/变更摘要/文件/原因）。

## Domain Context

- **竞品功能基线**：见首个 change 的 proposal/specs，已梳理网易邮箱大师 vs Foxmail 完整功能对比与 P0/P1/P2 分档。
- **协议合规**：参考的开源客户端 meli/Mailspring 为 GPL-3.0、himalaya/Stalwart 为 AGPL-3.0 —— **仅借鉴架构思路，不复制代码**；依赖 crate 优先 MIT/Apache-2.0。
- **国内邮箱特性**：QQ/163/126 多用「授权码」而非标准 OAuth2；网易侧 OAuth 授权码默认约 2 台设备上限（真实用户痛点，差异化抓手）。

## Important Constraints

- 仅在线 API，禁止本地大模型（如涉及 AI 翻译等增值功能）。
- 全功能完整 spec：spec 须覆盖对标竞品的全部 capability（账户/收发/组织/搜索/联系人/日历/通知/安全等），但实现按 P0(MVP)→P1→P2 分阶段 roadmap 推进。
- 四协议全覆盖为目标：IMAP/POP3/SMTP + OAuth2 + Exchange/EWS(Graph 优先) + JMAP；其中 EWS/JMAP 为已知高风险/高成本项，roadmap 靠后。

## External Dependencies

- 邮件服务商 OAuth2：Google (Gmail)、Microsoft (Outlook/M365 + Graph API)、网易/腾讯（授权码）。
- 凭据存储：Windows Credential Manager（经 `keyring`）。
- 测试用邮件服务：Stalwart(Windows 原生优先) / GreenMail standalone(需 JRE) / 外部 IMAP+SMTP 沙箱端点；禁止 Docker 方案。
