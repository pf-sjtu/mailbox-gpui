# Change Proposal: Multi-Tier Inbox Rules and Domain Workflows

## Why

当前收件箱后端存在以下关键业务缺口：
1. **缺少毫秒级确定性分级与全账户验证码提取**：新邮件入库后完全依赖异步 AI（Jev / LLM），无确定性 L0 分类（`priority` / `action` / `transactional` / `newsletter` / `screener`）与子类型（`otp` / `bill` / `shipping` / `security` / `calendar`），也未实现跨全账户中英文 OTP 验证码提取；同时若仅依据 `List-Unsubscribe` 判为推广邮件，会把带退订头的验证码、安全告警、VIP 与往返回复误降级。
2. **原生规则未接入同步通知前链路且 `CountOnly` 模式被静默丢弃**：`sync_account_inner` 新邮件落库后直接唤醒 `NOTIFICATION_WAKE`，未先执行账户启用的 `mail_rules`；导致已被规则移走、标读或标记跳过通知的邮件仍可能触发横幅通知，且 `NotificationMode::CountOnly` 在 `notifications/native.rs` 中被错误抑制并跳过事件发射。
3. **Jev 候选集缺少账户/文件夹/正文占位/时间窗口收口**：`list_jev_grade_candidates` 与 `count_jev_grades` 未过滤停用账户、`trash/junk/sent/drafts`、Exchange `ews-item:` 占位引用及超 90 天历史邮件，造成评分资源浪费与统计失真。
4. **领域工作流闭环缺失**：缺少延后提醒（Snooze）与到期恢复、基于短延迟窗口的撤回发送（Undo Send）、历史发件/定时发送收件人补全扩充，以及收件箱/文件夹的分类过滤与信封字段批量填充。

## What Changes

1. **L0->L1->L2 多级分类引擎与全账户 OTP 提取**：
   - 在 `crates/core/src/classify/` 新增确定性 L0 规则分类器与中英文 OTP 提取器，强制高优先级信号（`OTP`、`Security`、`VIP`、`同线程往返回复`）优先于 `List-Unsubscribe`。
   - 合并 L1（`jev`）与 L2（`llm`）建议写库，严格尊重 `messages.category_override IS NOT NULL` 用户手动覆盖锁定。
   - 新增 `message_set_category` 命令供前端手动归类锁定。
2. **原生同步前规则执行与通知闭环**：
   - 在 `jobs_run.rs` 新邮件落库后、唤醒 `NOTIFICATION_WAKE` 之前，自动执行 L0 分类与账户启用的 `mail_rules` 并写入 `rule_applied_actions` 幂等防重，抑制已移走/已读/标记跳过通知邮件的待发通知意图。
   - 修复 `NotificationMode::CountOnly`，发送轻量 `mail://new` 计数状态事件并计为已处理。
3. **Jev 候选集收口**：
   - 收口 `list_jev_grade_candidates` 与 `count_jev_grades`：仅限 `accounts.status = 'active'`、非 `trash/junk/sent/drafts`、排除 `ews-item:` 正文占位符、近 90 天邮件。
4. **Snooze、可撤回延迟发送、补全扩充与分类列表查询**：
   - 新增 `message_snooze` 与到期自动取消延后/恢复逻辑。
   - `message/compose/scheduled.rs` 与 `scheduled_sends.rs` 支持短延迟 `grace_secs` 入队以支持 Undo Send；`autocomplete.rs` 合并本地 Sent / `scheduled_sends` 历史收件人。
   - `messages_read.rs` 与 `message/list.rs` 支持按 `category` 过滤（含 `snoozed` 默认隐藏与筛选可见），并批量填充 `category_bucket`、`sub_kind`、`extracted_code`、`snoozed_until_epoch`、`is_vip`。

## Impact

- Affected crates: `mailbox-core`, `mailbox-storage`, `mailbox-app`.
- Strict boundary compliance: 不修改 `main.rs`、`manifest.rs`、`rows.rs`、`unified_inbox.rs` 及跨 Track DTO 文件；新增命令通过 `message/ops.rs`、`message/compose/scheduled.rs` 等导出路径供 `integrator` 注册。
