# 设计说明：Storage Outbox、BodyCache、SQLite、FTS 与 Blob Zstd 优化

## 1. Outbox 因果公平调度与死对账降级

- **目标邮件抽取**：从 `payload_json` 解析目标 `message_id`（覆盖 `$.message_id` 与 `Copy` 使用的 `$.source_message_id`），无 `message_id` 的文件夹级/通用操作不与其他邮件相互阻塞。
- **防队头阻塞与排序**：`claim_next_due_outbox_operation` 仅筛选 `status = 'pending' AND requires_remote_verification = 0 AND next_attempt_at_epoch_secs <= ?now`，按 `requires_remote_verification ASC, next_attempt_at_epoch_secs ASC, created_at ASC, rowid ASC` 择优；若存在同账户同目标 `message_id` 的更早未完成操作（`status IN ('pending', 'running')`），跳过该后续操作以保障 `Move -> Delete` 等因果顺序。`list_due_outbox_operations` 与 `claim_due_outbox_operation` 采用一致的因果公平语义，确保既有 worker 循环与新接口行为统一。
- **死对账降级**：`apply_outbox_reconciliation_result` 处理 `Unknown { reason_code }` 时递增 `retry_count` 与 `cycle_retry_count`；当 `reason_code == "UNSUPPORTED_RECONCILIATION"` 且达到 `OUTBOX_MAX_AUTOMATIC_RETRIES` 上限时，将行更新为 `status = 'failed_reconciliation', requires_remote_verification = 0, next_verification_at_epoch_secs = 0`，移出正常回放与每日对账热循环，并在 `outbox_admin.rs` 提供 `list_failed_reconciliation_outbox_operations` 与 `purge_failed_reconciliation_outbox_operations`。因 `crates/core` 的 `OutboxOperationStatus` 不在修改边界内，专用查询辅助行映射将 `failed_reconciliation` 映射为 `OutboxOperationStatus::Failed`，且 `list_outbox_operations_requiring_attention` 保持对现有状态兼容而不抛解码错误。

## 2. BodyCache 精确逐出谓词

- `body_cache.rs` 的 `ELIGIBLE` 谓词移除账户级 `o.account_id = m.account_id AND o.status != 'done'` 拦截，改为：
  - `outbox_operations` 仅当 `o.status NOT IN ('done', 'failed_reconciliation')` 且 `payload_json` 含 `m.id`（`message_id` / `source_message_id` / `new_message_id` / `draft_message_id`，非 JSON 时回退 `LIKE`）时保护 `m`；
  - `scheduled_sends` 当 `ss.draft_message_id = m.id AND ss.status IN ('pending', 'sending')` 时保护 `m`。

## 3. SQLite 调优与 DbService 迁移

- 仅在明文 `MailboxStore::open` 与 `MailboxStore::open_read_only` 设置 `conn.set_prepared_statement_cache_capacity(128)` 与 `let _ = conn.pragma_update(None, "mmap_size", 134_217_728i64)`，在 `open` 额外设置 `let _ = conn.pragma_update(None, "wal_autocheckpoint", 1000i64)`；绝不修改 `lifecycle_encrypted.rs`，避免对 SQLCipher 页解密层开启 `mmap`。
- 将 `unified_inbox.rs`、`search.rs`、`search_index.rs`、`outbox.rs`、`outbox_admin.rs`、`body_cache.rs` 中的静态高频 SQL 迁移为 `prepare_cached`。
- 在 `crates/app/src/system/db.rs` 提供 `with_db_read` / `with_db_write`（含 `require_app_unlocked()` 门禁），将 `contacts.rs`、`calendar/commands.rs`、`task.rs` 全部 34 个命令迁移至共享 `DbService` 读写通道。

## 4. FTS O(N) 分词与全文索引

- `mappers/tokenize.rs` 引入 `TokenCollector { tokens: Vec<String>, seen: HashSet<String> }`，保持词元首次出现顺序的同时将去重复杂度从 O(N²) 降至 O(N)。
- `search_index.rs` 的 `reindex_missing_search_from_envelopes` 改为 `NOT EXISTS (SELECT 1 FROM search_message_rows smr WHERE smr.message_id = m.id)`；`search.rs` 的 `search_hit_fields_from_index_rows` 改为通过 `search_message_rows` JOIN `search_index` 回表。
- 新增 `MailboxStore::upsert_search_document_full(&self, account_id, message_id, to_cc, body_text, attachment_names) -> AppResult<()>`：验证消息归属账户后，按 UTF-8 字符边界截断正文前 `65_536` 字节分词，更新 `recipients` / `body` / `attachment_name`（空输入保留既有非空索引列，既有 `subject` / `sender` 优先保留），并在同一事务内维护 `search_message_rows` 与 `search_index`。

## 5. Blob Zstd 透明压缩

- `crates/storage/Cargo.toml` 启用 `zstd.workspace = true`。
- 写入统一先以 `b"MBXZ\x01"` + `zstd::bulk::compress(bytes, 3)` 压缩；若启用加密，再以 `MBX1` + AES-256-GCM 封装（先压缩后加密）。
- `read` 与 `read_limited` 支持四类数据形态：`MBX1(MBXZ\x01(...))`、`MBX1(历史明文)`、`MBXZ\x01(...)`、`历史未压缩明文`；编解码辅助抽离至 `blob_fs.rs` 以确保各源文件严格 `<= 400` 行。
