## ADDED Requirements

### Requirement: WAL checkpoint 结果如实上报

维护任务 MUST 读取 `wal_checkpoint(TRUNCATE)` 的 busy 标志：busy 时有限重试，最终仍 busy MUST 报告失败而非成功。

#### Scenario: 读者占用 WAL
- **WHEN** 存在长读事务导致 checkpoint busy
- **THEN** 维护报告 `wal_checkpoint_ok=false`，不报成功

### Requirement: 在途登记锁可恢复

blob 在途登记锁中毒时 MUST 恢复内部数据继续工作，MUST NOT panic 进程。

#### Scenario: 某线程持锁 panic
- **WHEN** 在途登记锁被毒化后再次登记
- **THEN** 登记成功且 guard 释放后计数正确
