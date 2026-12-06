# Design: imap-idle-inbox

## 1. 后端修正

`idle_wait_once` 增加 `ImapAuthKind` 参数（现写死 `Password`），OAuth 账户走既有 `authenticate_xoauth2` 路径。

## 2. Runtime IDLE 子系统（`runtime/idle.rs`）

- `IDLE_TASKS: Mutex<HashMap<AccountId, IdleHandle>>`，`IdleHandle { cancel: Arc<Notify>, task: JoinHandle }`。
- 入口：`jobs_run` 中 ImapSmtp 账户的 Inbox 同步成功后调用 `idle::maybe_start(account)`——幂等（已有任务则跳过）。
- 任务循环：
  1. `idle_wait_once(user, secret, INBOX, 25min)`。
  2. `Notified` → 为 Inbox 入队一个 `JobTrigger::Automatic` 的文件夹任务（走既有增量同步，不走特殊路径）。
  3. `Timeout` → 直接续约（重进 IDLE）。
  4. 瞬时错误 → 指数退避重试 IDLE（5s→300s 封顶）；连续 ≥3 次失败或明确 `IDLE` 不支持 → 退出任务、恢复轮询 due。
  5. 认证错误 → 置 `NeedsAuth` + 退出（60min 退避由 optimize-sync-scheduling 提供）。
- 抑制：每 tick `periodic_loop` 过滤掉 `IDLE_TASKS` 中存活账户的 Inbox 目标。
- 取消：`cancel.notify_one()` 让 `idle_wait_once` 的 `wait` 提前返回（用 `wait_with_timeout` 的 stop handle 或 select cancel）；账户删除/app lock/auto_sync off 时清理。
- 唤醒同步回环：Inbox 任务完成后若 IDLE 任务仍存活不重复启动（幂等）；若已死则 `maybe_start` 复活。

## 3. 并发约束

- IDLE 持有的是独立长连接，不占用 `NETWORK` 4 槽信号量（只等待不传输）；唤醒触发的同步任务仍走正常槽位与账户锁。
- 每账户至多 1 个 IDLE 任务、1 个 Inbox 推送连接。

## 4. 遥测

- `diagnostic_stage`-style 记录 idle start/renew/wake/stop，落 `runtime-diagnostics.jsonl`，不含敏感内容。

## 风险

- 服务端半开连接：25min 续约内若 NAT 断链，`wait` 返回错误或超时后下一轮换新连接；最坏退化为轮询等价行为。
- `async-imap` 的 `wait_with_timeout` 已提供 stop handle，可满足即时取消。
