# Storage Outbox 因果公平调度、BodyCache 精确逐出、SQLite 调优、O(N) 分词与 Blob Zstd 压缩

## Why

在多账户、长驻运行的真实邮箱库下，当前存储与数据访问路径存在五类瓶颈与正确性缺陷：

1. **Outbox 队头阻塞与无死对账收口**：`list_due_outbox_operations` 与 `claim_due_outbox_operation` 按账户串行阻塞在最早一条 `pending` 记录上，导致一条待远端对账（`requires_remote_verification = 1`）或退避中的旧操作卡住同账户全部新鲜操作；同时对 `UNSUPPORTED_RECONCILIATION` 且超过重试上限的对账项缺少 `failed_reconciliation` 终态降级。
2. **BodyCache 账户级误冻结**：`body_cache.rs` 的 `ELIGIBLE` 谓词对存在任意未完成 `outbox_operations` 的账户一刀切禁止逐出，1 条滞留 outbox 即可冻结整账户正文缓存回收。
3. **SQLite 连接配置与命令直开连接**：明文连接未配置 `prepared_statement_cache_capacity`、`mmap_size` 与 `wal_autocheckpoint`，热路径未统一复用 `prepare_cached`；`contacts`、`calendar`、`task` 三组 Tauri 命令仍在每次调用时直开新连接。
4. **FTS O(N²) 分词与全表扫描**：`tokenize.rs` 使用 `Vec::contains` 去重呈 O(N²)，长正文索引性能随文本长度剧增；`reindex_missing_search_from_envelopes` 反查 `UNINDEXED` 的 `search_index`；缺少正文截断与收件人/附件名全文入库接口。
5. **Blob 未压缩存储**：邮件正文与附件以原始明文或直接密文落盘，占用过多本地磁盘空间。

## What Changes

- **Outbox 因果公平调度与死对账降级**：新增 `claim_next_due_outbox_operation` 并同步升级 `list_due_outbox_operations` / `claim_due_outbox_operation`，优先处理新鲜到期操作，仅在同账户同目标 `message_id` 存在更早未完成操作时跳过后续操作；对超限的 `UNSUPPORTED_RECONCILIATION` 降级为 `failed_reconciliation` 并提供查询与清理接口。
- **BodyCache 邮件级保护**：将 `ELIGIBLE` 改写为按 `m.id` 精确匹配 `outbox_operations` 载荷与 `scheduled_sends` 草稿关联。
- **SQLite 调优与 DbService 迁移**：为明文 `open` / `open_read_only`（排除 SQLCipher）启用 `128` 语句缓存、`128 MiB` `mmap_size`、`wal_autocheckpoint = 1000` 及热路径 `prepare_cached`；迁移 `contacts`、`calendar/commands`、`task` 到共享 `DbService`。
- **FTS O(N) 分词与全文检索增强**：`tokenize.rs` 改用 `HashSet<String>` 去重；`reindex_missing_search_from_envelopes` 与 `search_hit_fields_from_index_rows` 经 `search_message_rows` 索引定位；新增 `upsert_search_document_full` 支持 64 KiB 正文截断入库并保留既有列。
- **Blob Zstd 透明压缩**：在 `mailbox-storage` 启用 `zstd`，写入采用 `MBXZ\x01` + level 3 压缩（加密时先压缩再 AEAD 加密），读取兼容压缩块、历史明文块与加密块。

## Capabilities

### New Capabilities

- `outbox-causal-fairness`: Outbox 跨邮件免队头阻塞、同邮件因果保序及死对账降级查询/清理能力。
- `body-cache-eviction-correctness`: 基于邮件级关联谓词的精确正文缓存逐出保护能力。
- `sqlite-prepared-and-wal-tuning`: 明文 SQLite 预处理缓存、内存映射、WAL 自动检查点及命令层 `DbService` 复用能力。
- `fts-o-n-and-full-index`: O(N) 中文/ASCII 分词、索引表驱动补漏与全文增强入库能力。
- `blob-zstd-compression`: Blob Zstd 透明压缩与加密/历史明文向后兼容读写能力。

## Impact

- 影响范围限定在 `crates/storage`、`crates/app/src/{system/db.rs, contacts.rs, calendar/commands.rs, task.rs}`，不改动数据库 schema 版本，不破坏既有 Tauri IPC 与存储公开契约。
