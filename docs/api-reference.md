# Mailbox 进程内服务与事件

原生 GPUI 客户端调用 `mailbox-service` 库的 Rust 服务函数。 `AppHost` 提供 Tokio 运行时、窗口回调及应用事件广播。以 [Rust 库入口](../crates/service/src/lib.rs)、[宿主与事件定义](../crates/service/src/platform.rs) 和 [宿主契约测试](../crates/service/tests/host_contract.rs) 为准。

- [宿主初始化、调用方式与错误](api/overview.md)
- [AppEvent 负载与消费约定](api/events.md)

## 服务入口

| 领域 | Rust 模块 |
| --- | --- |
| 账户、身份、OAuth、代理 | [`account`](../crates/service/src/account/mod.rs) |
| 文件夹与保存的搜索 | [`folder`](../crates/service/src/folder/mod.rs) |
| 邮件列表、搜索、组织与撰写 | [`message`](../crates/service/src/message/mod.rs) |
| 手动同步、正文、附件 | [`sync_commands`](../crates/service/src/sync_commands/mod.rs) |
| 自动收信与后台任务 | [`runtime`](../crates/service/src/runtime/mod.rs) |
| 应用锁、数据库与系统设置 | [`system`](../crates/service/src/system/mod.rs) |
| AI 与脱敏 | [`ai`](../crates/service/src/ai.rs) |
| 通知与点击目标 | [`notifications`](../crates/service/src/notifications.rs) |
| 临时邮箱 | [`tempmail`](../crates/service/src/tempmail/mod.rs) |

## 历史资料（WebView 时期）

以下分域页保留迁移前的桥接示例和字段记录。查阅当前签名与行为时，以相应 Rust 服务和类型为准。

[错误](api/errors.md) · [账户](api/accounts.md) · [邮件](api/mail.md) · [搜索](api/search.md) · [同步](api/sync.md) · [应用锁](api/app-lock.md) · [LLM](api/llm.md) · [通知](api/notifications.md) · [命令索引](api/misc.md)

## 本机 Agent 接口

桌面进程可按设置托管回环接口。CLI、方法参数、确认与技能安装见 [Agent 接口与技能](agent-api.md)。
