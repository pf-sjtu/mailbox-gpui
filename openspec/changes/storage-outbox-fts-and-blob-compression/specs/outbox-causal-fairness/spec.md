## ADDED Requirements

### Requirement: Outbox 防队头阻塞与因果保序认领

`MailboxStore` MUST 提供 `claim_next_due_outbox_operation`，按 `requires_remote_verification ASC, next_attempt_at_epoch_secs ASC, created_at ASC` 排序认领到期且未隔离（`requires_remote_verification = 0`）的 `pending` 操作；若操作载荷指向特定 `message_id`（或 `source_message_id`），且同账户下存在指向同一邮件的更早未完成操作（`pending` 或 `running`），则 MUST 跳过该后续操作以保证同邮件因果保序，而指向不同邮件的操作 MUST 不被阻塞。`list_due_outbox_operations` 与 `claim_due_outbox_operation` MUST 遵循同一因果与防队头阻塞语义。

#### Scenario: 待对账旧操作不阻塞同账户其他邮件的新鲜操作

- **WHEN** 同一账户中邮件 A 有一条 `requires_remote_verification = 1` 的旧操作，随后邮件 B 入队一条新鲜到期操作
- **THEN** `claim_next_due_outbox_operation` 与 `list_due_outbox_operations` 跳过邮件 A 的隔离项，优先认领/返回邮件 B 的新鲜操作

#### Scenario: 同邮件操作严格因果保序

- **WHEN** 同一账户同一邮件 M 先入队 `Move`（处于 `pending` 退避或 `running` 状态），随后入队 `Delete`
- **THEN** 在 `Move` 完成之前，`claim_next_due_outbox_operation` 与 `list_due_outbox_operations` 跳过 `Delete` 而不得提前执行

### Requirement: 死对账项终态降级与清理

当 `apply_outbox_reconciliation_result` 收到 `Unknown { reason_code: "UNSUPPORTED_RECONCILIATION" }` 且累计重试达到自动上限（`OUTBOX_MAX_AUTOMATIC_RETRIES`）时，系统 MUST 将该操作降级为 `status = 'failed_reconciliation'`、`requires_remote_verification = 0` 并移出正常回放及每日对账热循环，同时提供查询与清理接口。

#### Scenario: UNSUPPORTED_RECONCILIATION 达上限后移出热循环

- **WHEN** 一条待对账操作连续以 `UNSUPPORTED_RECONCILIATION` 触发对账失败直至达到重试上限
- **THEN** 该操作状态变为 `failed_reconciliation`，不再被 `list_due_outbox_reconciliation_operations`、`list_outbox_operations_requiring_verification` 或 `claim_next_due_outbox_operation` 返回，且可通过 `list_failed_reconciliation_outbox_operations` 查询并通过 `purge_failed_reconciliation_outbox_operations` 清理
