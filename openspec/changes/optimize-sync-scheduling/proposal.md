# optimize-sync-scheduling

## 背景

后台收信调度存在四处已验证的低效/错误（2026-09-13 实测代码确认）：

1. **文件夹节奏倒挂**：`runtime/jobs_run.rs` 对非 Inbox 文件夹成功后的下次 due 硬编码 600s，Inbox/账户级使用 `poll_interval_minutes`。当用户把轮询间隔设到 >10 分钟（如 30min）时，Sent/Drafts 等反而比 Inbox 收得更勤——与设计意图相反。
2. **认证失败退避过短**：认证失败沿用 15s→300s 的通用指数退避，坏凭据下每小时最多 12 次失败 LOGIN，真实服务端（Outlook 等）可能触发锁定/限流。K-9/Thunderbird Android 对 `AuthenticationFailedException` 的退避是 60 分钟。
3. **调度器空转**：`periodic_loop` 每 5s 无条件 `AppConfig::load_default()`（读盘+JSON 解析）+ `list_accounts` + 每账户 `list_folders`，即使没有任何到期任务。实测路径约 720 次配置解析 + 2600 次文件夹查询/小时。
4. **通知派发固定轮询**：`notification_loop` 每 2s 读 `settings.json` + `notification_intents` 表，空闲时约 1800 次/h。intents 由同步提交产生，可以事件驱动。

## 目标

- 非 Inbox 文件夹的轮询间隔 MUST 不小于 Inbox 间隔（`max(600s, poll_interval)`）。
- 认证失败退避 MUST 显著长于瞬时错误退避（60min），并在账户进入 `NeedsAuth` 后不继续高频失败登录。
- 调度循环在无到期任务时 MUST 跳过配置读盘与数据库扫描；新增账户/配置变更最迟在 60s 内被拾取。
- 通知派发 MUST 事件驱动：同步产生新 intents 时立即派发；保留低频兜底 tick（30s）。

## 非目标

- 不改 `poll_interval_minutes` 默认值与用户可见配置面。
- IMAP IDLE 推送与会话复用属于独立 change（`imap-idle-inbox` / `imap-session-reuse`）。
