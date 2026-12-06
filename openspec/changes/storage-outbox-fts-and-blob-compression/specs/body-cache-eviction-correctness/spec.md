## ADDED Requirements

### Requirement: 邮件级正文缓存逐出保护

`MailboxStore::body_cache_candidates` 与 `MailboxStore::evict_body_cache` 中的 `outbox_operations` 保护谓词 MUST 以**邮件级**（而非账户级）匹配：仅当未完成 outbox 操作（`status NOT IN ('done', 'failed_reconciliation')`）的 `payload_json` 引用了目标邮件 `m.id`（`message_id` / `source_message_id` / `new_message_id` / `draft_message_id`），或存在关联该邮件的待发/发送中 `scheduled_sends` 记录时，才阻止该邮件正文缓存被逐出。

#### Scenario: 同账户滞留 outbox 不冻结无关邮件的缓存回收

- **WHEN** 账户 A 中仅邮件 M1 存在未完成的 `outbox_operations` 记录，而同账户邮件 M2 满足全部 IMAP 重下载条件且无关联 outbox 或定时发送记录
- **THEN** `body_cache_candidates` 返回 M2 而不返回 M1，`evict_body_cache` 允许清除 M2 的本地缓存而保留 M1

#### Scenario: 关联定时发送或目标邮件的 outbox 仍受保护

- **WHEN** 邮件 M1 在 `outbox_operations.payload_json`（如 `message_id` 或 `source_message_id`）中被引用，或作为 `scheduled_sends.draft_message_id` 处于 `pending`/`sending` 状态
- **THEN** `body_cache_candidates` 与 `evict_body_cache` 均拒绝逐出 M1 的正文缓存
