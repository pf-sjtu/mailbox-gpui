## ADDED Requirements

### Requirement: Inbox IDLE 推送

ImapSmtp 账户在服务端支持 IMAP IDLE 时 MUST 对其 Inbox 建立常驻 IDLE 等待；新数据到达 MUST 在秒级触发既有增量同步，不依赖轮询间隔。IDLE 支持 OAuth 与密码两种认证方式。

#### Scenario: 新邮件即时到达

- **WHEN** 某账户 Inbox 的 IDLE 等待期间服务端推送新邮件
- **THEN** 客户端在数秒内执行一次该文件夹增量同步，邮件落库并产生通知 intent

#### Scenario: 周期续约

- **WHEN** IDLE 等待超过续约窗口（默认 25min）无任何推送
- **THEN** 客户端结束本轮 IDLE 并立即续约新一轮，不产生邮件同步

### Requirement: IDLE 失败回退

IDLE 不可用（服务端无能力）或连续失败 MUST 自动回退到 `poll_interval` 轮询；瞬时网络错误 MUST 按指数退避重试 IDLE，认证错误 MUST 停止 IDLE 并转 `NeedsAuth`。

#### Scenario: 服务端不支持 IDLE

- **WHEN** 连接报告不支持 IDLE 或 IDLE 初始化被拒
- **THEN** 该账户 Inbox 回到正常轮询节奏，不反复尝试 IDLE

#### Scenario: IDLE 与轮询互斥

- **WHEN** 某账户 Inbox 的 IDLE 任务存活
- **THEN** 周期调度不为该账户 Inbox 入队轮询任务（其他文件夹节奏不变）

### Requirement: IDLE 生命周期

App 锁定、账户被删除、`auto_sync_enabled` 关闭或手动取消时，存活 IDLE 任务 MUST 被及时取消并释放连接；不得留下孤儿连接或僵尸任务。

#### Scenario: 锁定即断

- **WHEN** 用户锁定应用
- **THEN** 所有 IDLE 等待在秒级被取消，连接释放

#### Scenario: 解锁恢复

- **WHEN** 应用解锁且账户仍为 active
- **THEN** Inbox 完成一次轮询同步后重新建立 IDLE 任务
