## ADDED Requirements

### Requirement: 明文 SQLite 语句缓存、内存映射与 WAL 自动检查点

`MailboxStore::open` 与 `MailboxStore::open_read_only`（仅明文库入口）MUST 配置 `set_prepared_statement_cache_capacity(128)` 与 `PRAGMA mmap_size = 134217728`（128 MiB）；`MailboxStore::open` MUST 配置 `PRAGMA wal_autocheckpoint = 1000`。`SQLCipher` 加密打开路径 MUST NOT 开启 `mmap_size`。存储层高频静态查询 MUST 使用 `prepare_cached` 复用编译后的语句。

#### Scenario: 明文连接应用调优参数且语句缓存可用

- **WHEN** 通过 `MailboxStore::open` 与 `MailboxStore::open_read_only` 打开文件数据库
- **THEN** 读写连接均启用容量为 128 的预处理语句缓存与内存映射配置，写连接配置 `wal_autocheckpoint = 1000`，且热路径 `prepare_cached` 查询可重复执行无错误

### Requirement: 联系人、日历与待办命令复用共享 DbService

`crates/app/src/contacts.rs`、`crates/app/src/calendar/commands.rs` 与 `crates/app/src/task.rs` 的全部 Tauri 命令 MUST 经由共享 `DbService` 读写通道执行（只读命令走 `read_blocking`，写入命令走 `write_blocking`），不得在每次命令调用时直开新的 `SQLite` 连接。

#### Scenario: 联系人/日历/待办命令不新建数据库连接

- **WHEN** 应用处理联系人、日历、日历同步或待办相关 Tauri 命令
- **THEN** 命令先校验应用解锁状态，再通过进程内共享 `DbService` 的只读或写 worker 闭包访问数据库
