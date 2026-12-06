## ADDED Requirements

### Requirement: 批量本地更新单事务化

同一批次的同类本地标志更新（如标已读/标未读）MUST 在单个 `SQLite` 事务内完成，事务内复用预编译语句；对应的 outbox 入队 MUST 支持批量写入（单事务多条），不得为每条消息各起一个事务。

#### Scenario: 千条标已读

- **WHEN** 用户对 1000 封未读邮件执行「全部标已读」
- **THEN** 本地标志更新与 outbox 入队各在常数个事务内完成（而非 2000+ 个独立事务），且逐条成功/失败明细语义保持不变

### Requirement: 批量操作逐项失败隔离保持

批量化 MUST 不改变既有逐项结果语义：单项失败仅计入 `failures`，不回滚同批其他成功项。

#### Scenario: 部分项目标文件夹非法

- **WHEN** 批量移动中个别消息因校验失败（如跨账户目标）报错
- **THEN** 失败项记录在 `failures` 中，其余项正常完成，DTO 的 `success_count`/`failure_count` 与逐项执行结果一致
