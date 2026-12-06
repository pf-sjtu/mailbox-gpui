# event-driven-daemons Specification

## ADDED Requirements

### Requirement: 发件箱与定时发送事件驱动调度
`outbox_worker` SHALL 暴露 `OUTBOX_WAKE` 与 `SCHEDULED_WAKE`（`LazyLock<Notify>`）及对应唤醒函数，平时基于最近到期操作或最长 10 分钟兜底窗口通过 `tokio::select!` 睡眠，并直接在异步任务内持有异步互斥门执行回放，不得每 30 秒创建临时 Tokio Runtime。

#### Scenario: 入队或唤醒通知立即中断睡眠
- **WHEN** 调用 `wake_outbox_worker()` 或 `wake_scheduled_worker()`
- **THEN** 正在 `tokio::select!` 睡眠中的对应后台任务立即唤醒处理到期项而不等待兜底超时

#### Scenario: 无到期任务时按最近到期时间或 10 分钟上限休眠
- **WHEN** 队列为空或最近计划任务在未来
- **THEN** 任务在 `tokio::select!` 中按 `min(next_due, 10min)` 休眠且不新建临时 Tokio Runtime

### Requirement: 维护扫描冷却与事件唤醒
`maintenance` SHALL 暴露 `MAINTENANCE_WAKE`（`LazyLock<Notify>`），且 `maintenance_scan::Phase::BlobScan` 在完成一轮全量目录遍历后 SHALL 进入至少 6 小时的冷却期；冷却期内若无待清理工作，`maintenance` 循环不得每分钟打开应用数据库。

#### Scenario: BlobScan 全量扫描完成后进入 6 小时冷却
- **WHEN** `maintenance_scan` 遍历完成全部 blob 目录并清空扫描栈
- **THEN** 状态机进入至少 6 小时的冷却期，在冷却截止前返回零扫描步进

### Requirement: 网络恢复同步防抖
`runtime/network.rs` 处理 `runtime_network_restored` 时 SHALL 强制实施 3 秒防抖窗口并唤醒周期调度循环，避免网络抖动期间重复排队全量同步。

#### Scenario: 3 秒窗口内连续网络恢复只触发一次同步
- **WHEN** 在 3 秒内连续调用两次网络恢复入口
- **THEN** 第二次调用被防抖忽略返回 0，仅在超过 3 秒冷却后才再次入队同步
