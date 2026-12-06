# Snooze, Undo Send, Autocomplete, and Category List Queries

## Purpose

补齐邮件延后提醒（Snooze）、可撤回延迟发送（Undo Send）、历史收件人自动补全扩展，以及面向收件箱/文件夹的分类过滤与批量信封填充查询。

## ADDED Requirements

### Requirement: Message Snooze and Automatic Expiry Wakeup

系统 SHALL 支持对邮件设置延后至指定时间戳（`snoozed_until_epoch`）或手动恢复，并在到期时自动解除延后状态恢复展示。

#### Scenario: Snoozed message hidden from active inbox until due or explicitly queried
- **WHEN** 用户调用 `message_snooze` 将邮件延后至未来时间戳 `T`
- **THEN** 该邮件记录 `snoozed_until_epoch = T`（并保存 `snooze_return_folder_id`），在默认收件箱/常规分类列表中隐藏；
- **AND** 当筛选 `category = "snoozed"` 时可见；
- **AND** 当当前时间到达或超过 `T` 后，查询或唤醒逻辑自动清除 `snoozed_until_epoch` 并恢复原文件夹展示。

### Requirement: Short-Delay Scheduled Send for Undo Send and Recipient Autocomplete

系统 SHALL 支持以短延迟窗口（`grace_secs`）入队待发草稿以便用户在倒计时内撤回取消，并将本地 Sent 与 `scheduled_sends` 历史收件人合并到自动补全结果中。

#### Scenario: Draft queued with grace_secs can be cancelled before dispatch
- **WHEN** 用户使用短延迟 `grace_secs` 入队发送草稿
- **THEN** `scheduled_sends` 记录 `scheduled_at = now + grace_secs` 的 `pending` 任务；在到期前调用取消命令可将状态置为 `cancelled` 阻止发送。

#### Scenario: Autocomplete merges Sent and scheduled_sends recipients
- **WHEN** 查询账户联系人/收件人自动补全时
- **THEN** 存储层除了统计收件历史发件人外，还合并来自本地 Sent 邮件及 `scheduled_sends` 对应草稿的历史收件人地址与显示名。

### Requirement: Category-Filtered List Queries and Batch Envelope Enrichment

系统 SHALL 在 `message_list_unified_inbox` 与 `message_list_folder` 中支持按 `category` 过滤（`priority` / `action` / `transactional` / `newsletter` / `screener` / `snoozed`），并批量填充每封返回信封的 `category_bucket`、`sub_kind`、`extracted_code`、`snoozed_until_epoch` 与 `is_vip`。

#### Scenario: Query unified inbox by category with enriched envelope metadata
- **WHEN** 调用方传入 `category = "transactional"` 查询统一收件箱或指定文件夹
- **THEN** 列表仅返回非活跃延后且归类为 `transactional` 的邮件，且每个信封均已填充分类、子类型、验证码、延后时间戳与 VIP 标记。
