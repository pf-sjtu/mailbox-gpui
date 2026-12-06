# AppEvent 事件契约

`AppHost::emit(AppEvent)` 先调用 `HostCallbacks::on_event`，然后发送到容量为 256 的 Tokio broadcast 通道。回调可能在后台线程调用，无订阅者时也会执行。 `AppHost` 克隆共享运行时、回调和事件通道。

`subscribe()` 只接收订阅后的事件。首次打开界面时读取服务快照，收到 `RecvError::Lagged` 时重新拉取当前状态， `Closed` 时结束读取。GPUI 把 UI 更新投递到窗口上下文，应用锁通过宿主回调单独处理。

| 变体 | 负载与消费语义 |
| --- | --- |
| `SyncCompleted` | `RunSnapshot`，持久状态提交后发布。按同步范围和 Inbox 状态刷新受影响账户 |
| `SyncProgress` | `SyncProgressEventDto`，同步阶段和进度 |
| `MailNew` | `MailNewEventDto`，含账户、文件夹、邮件 UUID。仅计数时可含 `mode` 和 `count` |
| `NotificationOpenPending` | 提示消费待处理的通知目标，目标由 `notification_take_open_target` 校验并取出 |
| `AiMessageSummary` | `MessageAiSummaryDto`，有更新的邮件摘要 |
| `AiJobChanged` | 任务 UUID，用来查询当前任务状态 |
| `AiTriageStatus` | `AiTriageStatusDto`，分诊流水线状态 |
| `SystemAppLocked` | 应用已锁定 |
| `WorkspaceRecycleRequested` | `u64` 代次，回收隐藏主窗前须确认同一代次 |
| `MailSnoozeDue` | `message_ids: Vec<String>`，已到期邮件 |
| `MailScheduledSend` | `scheduled_send_id`、`draft_message_id`、`status` 和可选 `last_error` |

[枚举及负载源码](../../crates/service/src/platform.rs) · [GPUI 消费入口](../../crates/gpui-app/src/host.rs)
