# Tasks: imap-idle-inbox

## 1. 后端

- [x] 1.1 `idle_wait_once` 增加 `ImapAuthKind` 参数 + `should_stop` 取消闭包（10s 看门狗粒度经 `StopSource` drop 中断 wait）；调用点与测试同步。

## 2. Runtime IDLE 子系统

- [x] 2.1 `runtime/idle.rs`：`IDLE_TASKS` 注册表、`maybe_start`（幂等 + `Arc::ptr_eq` 自摘除）、`stop_account`/`stop_all`。
- [x] 2.2 任务循环：10min 主动续约、Notified→Inbox due 置 now + 入队增量、指数退避（1s→5min，jitter）、连续 5 次失败或不支持协议→30min 冷却。
- [x] 2.3 `jobs_run`：ImapSmtp Inbox 同步成功后 `maybe_start`；`periodic_loop` 抑制存活 IDLE 账户的 Inbox 目标。
- [x] 2.4 生命周期：`app_lock_blocks_background_work` 进 `should_stop`；`account_remove` 调 `stop_account`；`auto_sync_enabled=false` 不启动。

## 3. 测试

- [x] 3.1 单测：`idle_registry_tracks_liveness_and_stop_account_cancels` 等 13 个 runtime 测试全绿。
- [x] 3.2 GreenMail 真实验证：`idle_wait_wakes_on_new_delivery`（SMTP 投递后 2.03s 推送唤醒）+ `idle_wait_cancel_interrupts_promptly`（取消后 10.0s 看门狗内中断），7/7 通过。

## 4. 收尾

- [x] 4.1 fmt + clippy + cargo test。
- [x] 4.2 `pnpm build:app` + 真实账户 IDLE 观察（诊断复跑记录见 design.md 验收段）。

## 实现偏差

- 续约周期实现为 10min（`ImapIdlePolicy` 默认值，源自既有 `backends::imap_idle` 原语），非提案初稿的 25min；更短续约对 NAT/代理超时更保守。
- 认证失败不自旋重试：IDLE 任务检测到 `authentication_rejected` 直接退出并进入 30min 冷却，凭据更新由普通轮询/NeedsAuth 流程负责。
