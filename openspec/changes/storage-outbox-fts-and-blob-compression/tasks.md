## 1. Outbox 因果公平调度与死对账降级

- [x] 1.1 在 `crates/storage/src/store/outbox.rs` 实现 `claim_next_due_outbox_operation`，按 `requires_remote_verification ASC, next_attempt_at_epoch_secs ASC, created_at ASC, rowid ASC` 排序，并校验同账户同目标 `message_id` 无更早未完成操作；同步升级 `list_due_outbox_operations` 与 `claim_due_outbox_operation`。
- [x] 1.2 在 `crates/storage/src/store/outbox_admin.rs` 更新 `apply_outbox_reconciliation_result`，对 `UNSUPPORTED_RECONCILIATION` 且达到重试上限的对账项降级为 `failed_reconciliation` 移出热循环，并新增 `list_failed_reconciliation_outbox_operations` 与 `purge_failed_reconciliation_outbox_operations`。
- [x] 1.3 补充并运行 Outbox 防队头阻塞、同邮件 `Move -> Delete` 因果保序及死对账降级/清理单测。

## 2. BodyCache 精确逐出

- [x] 2.1 修改 `crates/storage/src/store/body_cache.rs` 的 `ELIGIBLE` 谓词，按邮件级 `payload_json`（含 `message_id`/`source_message_id`/`new_message_id`/`draft_message_id`）及 `scheduled_sends` 关联精确保护，解除单条 outbox 对整账户缓存回收的冻结。
- [x] 2.2 补充验证不同邮件不被阻塞、同邮件及待发草稿仍受保护的测试。

## 3. SQLite 调优与 DbService 迁移

- [x] 3.1 在 `crates/storage/src/store/lifecycle.rs` 的明文 `open` / `open_read_only` 设置 `set_prepared_statement_cache_capacity(128)`、`mmap_size = 134_217_728` 与 `open` 的 `wal_autocheckpoint = 1000`（不触碰 SQLCipher 路径）。
- [x] 3.2 将 `unified_inbox.rs`、`search.rs`、`search_index.rs`、`outbox.rs`、`outbox_admin.rs`、`body_cache.rs` 热路径静态查询切换为 `prepare_cached`，并在 `db_service.rs` 补充只读/写通道测试。
- [x] 3.3 在 `crates/app/src/system/db.rs` 新增共享 `DbService` 命令辅助，并将 `contacts.rs`、`calendar/commands.rs`、`task.rs` 迁移至共享读写通道。

## 4. FTS O(N) 分词与全文检索增强

- [x] 4.1 修改 `crates/storage/src/mappers/tokenize.rs`，用 `HashSet<String>` 替代 `Vec::contains` 实现 O(N) 去重分词。
- [x] 4.2 修改 `crates/storage/src/store/search_index.rs` 与 `search.rs` 使用 `search_message_rows` 索引定位缺失索引及命中字段，并新增 `upsert_search_document_full`（64 KiB UTF-8 安全截断、更新/保留索引列）。
- [x] 4.3 补充 O(N) 分词性能/语义测试、`reindex_missing_search_from_envelopes` 测试与 `upsert_search_document_full` 集成测试。

## 5. Blob Zstd 透明压缩

- [x] 5.1 在 `crates/storage/Cargo.toml` 启用 `zstd.workspace = true`，在 `mappers/blob.rs` 与 `mappers/blob_fs.rs` 实现 `b"MBXZ\x01"` + level 3 压缩及先压缩后 AEAD 加密写入，保持 `read`/`read_limited`/`migrate_encryption` 兼容压缩块、历史明文与加密块。
- [x] 5.2 补充 Zstd 往返、加密+压缩、历史明文兼容、`read_limited` 与压缩率单测。

## 6. 校验与交付

- [x] 6.1 校验所有修改文件严格 `<= 400` 行，运行 `cargo fmt --all --check`、`cargo clippy -p mailbox-storage -p mailbox-app --all-targets -- -D warnings`、`cargo test -p mailbox-storage` 及 app 相关测试全绿。
