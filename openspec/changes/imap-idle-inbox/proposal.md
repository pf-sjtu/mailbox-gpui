# imap-idle-inbox

## 背景

已验证（2026-09-13）：`AsyncImapClient::idle_wait_once` 与 `sync_imap_folder_from_idle_trigger` 实现完整且有测试，但 `crates/app` 零调用——Inbox 仍完全依赖轮询。此外 `idle_wait_once` 把 `ImapAuthKind::Password` 写死，OAuth 账户无法使用。

参照实践：Thunderbird 桌面端服务端支持 IDLE 时默认推送（轮询默认 10min 兜底）；K-9 对选定文件夹跑 `ImapFolderPusher`，可配置续约间隔，IO 错误睡 5min、认证失败睡 60min；Delta Chat 只对单个 watched folder（Inbox）做 IDLE——有意不为所有文件夹 IDLE（每夹一连接的成本不划算）。

## 目标

- IMAP/SMTP 账户的 Inbox 在服务端支持 IDLE 时 MUST 使用推送：新邮件延迟从「poll_interval」降为秒级。
- IDLE 等待 MUST 周期续约（默认 25min，低于常见服务端 29min 上限）；续约/唤醒后触发既有增量同步路径。
- IDLE 不可用或连续失败时 MUST 回退到现有轮询节奏，不产生额外失败风暴。
- 活跃 IDLE 期间该账户 Inbox 的轮询 due MUST 被抑制，避免推送+轮询双份同步。
- App 锁定、账户删除、auto_sync 关闭时 MUST 取消 IDLE 任务。

## 非目标

- 不为非 Inbox 文件夹做 IDLE（遵循 Delta Chat 单夹策略）。
- 不实现 NOTIFY（RFC 5465）——后续增强。
