use crate::*;

const OUTBOX_PRE_COLUMNS: &[(&str, &str)] = &[
    ("next_attempt_at_epoch_secs", "INTEGER NOT NULL DEFAULT 0"),
    ("cycle_retry_count", "INTEGER NOT NULL DEFAULT 0"),
    ("claimed_at_epoch_secs", "INTEGER"),
    ("claim_owner", "TEXT"),
    ("requires_remote_verification", "INTEGER NOT NULL DEFAULT 0"),
    (
        "next_verification_at_epoch_secs",
        "INTEGER NOT NULL DEFAULT 0",
    ),
];

const NOTIFICATION_PRE_COLUMNS: &[(&str, &str)] = &[
    ("retry_count", "INTEGER NOT NULL DEFAULT 0"),
    ("next_attempt_at_epoch_secs", "INTEGER NOT NULL DEFAULT 0"),
    ("suppressed_reason", "TEXT"),
];

const MESSAGE_POST_COLUMNS: &[(&str, &str)] = &[
    ("pinned", "INTEGER NOT NULL DEFAULT 0"),
    ("thread_id", "TEXT"),
    ("thread_subject", "TEXT"),
    ("date_epoch", "INTEGER"),
    // 1 表示正文 blob 为「仅文本部分」合成体（附件/图片已剥离），阅读器视为未缓存。
    ("body_partial", "INTEGER NOT NULL DEFAULT 0"),
    // v42：RFC 会话头、延后（Snooze）、智能分类与验证码提取字段。
    ("rfc_message_id", "TEXT"),
    ("in_reply_to", "TEXT"),
    ("references_ids", "TEXT"),
    ("snoozed_until_epoch", "INTEGER"),
    ("snooze_return_folder_id", "TEXT"),
    ("category_bucket", "TEXT"),
    ("sub_kind", "TEXT"),
    ("category_source", "TEXT"),
    ("category_override", "TEXT"),
    ("extracted_code", "TEXT"),
    ("ews_item_id", "TEXT"),
];

const AI_SUMMARY_POST_COLUMNS: &[(&str, &str)] = &[
    // v40：AI 分级来源（jev_envelope / jev_body / llm）。历史行的 NULL 语义等同 llm。
    ("grade_source", "TEXT"),
    // v42：AI 分类桶、子类别与验证码提取缓存。
    ("category_bucket", "TEXT"),
    ("sub_kind", "TEXT"),
    ("extracted_code", "TEXT"),
];

impl MailboxStore {
    fn ensure_columns(&self, table_name: &str, columns: &[(&str, &str)]) -> AppResult<()> {
        for &(column_name, definition) in columns {
            self.ensure_column(table_name, column_name, definition)?;
        }
        Ok(())
    }

    /// 执行当前版本迁移。
    ///
    /// # Errors
    ///
    /// 当建表、启用外键或写入迁移版本失败时返回 `AppError::Storage`。
    #[allow(
        clippy::too_many_lines,
        reason = "迁移的预补列、索引、数据修复及版本必须保持单事务顺序可审查"
    )]
    pub fn migrate(&self) -> AppResult<()> {
        self.conn
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|error| storage_error(&error))?;
        let migration_result = (|| -> AppResult<()> {
            self.is_schema_current()?;
            let previous_schema_version = if self.table_exists("schema_migrations")? {
                self.schema_version()?
            } else {
                0
            };
            // 已存在的表不会通过 CREATE TABLE IF NOT EXISTS 增补列。
            // 必须先补齐 SCHEMA_SQL 内索引及触发器引用的新增列。
            if self.table_exists("outbox_operations")? {
                self.ensure_columns("outbox_operations", OUTBOX_PRE_COLUMNS)?;
            }
            if self.table_exists("notification_intents")? {
                self.ensure_columns("notification_intents", NOTIFICATION_PRE_COLUMNS)?;
            }
            if self.table_exists("saved_searches")? {
                self.ensure_column("saved_searches", "unavailable_account_id", "TEXT")?;
            }
            self.conn
                .execute_batch(SCHEMA_SQL)
                .map_err(|error| storage_error(&error))?;
            self.ensure_column("accounts", "sort_order", "INTEGER")?;
            self.ensure_column("account_server_configs", "incoming_username", "TEXT")?;
            self.ensure_column("account_server_configs", "outgoing_username", "TEXT")?;
            self.ensure_column("identities", "signature_id", "TEXT")?;
            self.ensure_column("jmap_account_states", "bootstrap_json", "TEXT")?;
            self.ensure_column("jmap_message_ids", "bootstrap_generation", "TEXT")?;
            self.ensure_column("imap_message_uids", "rfc822_size", "INTEGER")?;
            self.ensure_columns("messages", MESSAGE_POST_COLUMNS)?;
            if previous_schema_version < 50 {
                self.migrate_ews_item_ids()?;
            }
            if previous_schema_version < 47 {
                super::threads_inbox::backfill_thread_subjects(&self.conn)?;
                super::thread_references::backfill_thread_references(&self.conn)?;
            }
            // 旧库迁移兜底：SCHEMA_SQL 对既有库只在 CREATE TABLE IF NOT EXISTS 跳过之后执行。
            self.conn
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS message_ai_summaries (
                        message_id TEXT PRIMARY KEY,
                        status TEXT NOT NULL,
                        summary TEXT NOT NULL DEFAULT '',
                        importance INTEGER,
                        importance_adjust INTEGER NOT NULL DEFAULT 0,
                        reviewed INTEGER NOT NULL DEFAULT 0,
                        grade_source TEXT,
                        category_bucket TEXT,
                        sub_kind TEXT,
                        extracted_code TEXT,
                        model TEXT,
                        truncated INTEGER NOT NULL DEFAULT 0,
                        attempts INTEGER NOT NULL DEFAULT 0,
                        last_error TEXT,
                        updated_at_epoch INTEGER NOT NULL,
                        FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
                    );
                    CREATE INDEX IF NOT EXISTS idx_msg_ai_importance
                        ON message_ai_summaries(status, importance);",
                )
                .map_err(|error| storage_error(&error))?;
            self.ensure_columns("message_ai_summaries", AI_SUMMARY_POST_COLUMNS)?;
            self.conn
                .execute_batch(
                    "CREATE INDEX IF NOT EXISTS idx_msg_ai_grade_source
                        ON message_ai_summaries(grade_source)",
                )
                .map_err(|error| storage_error(&error))?;
            if previous_schema_version < 41 {
                self.conn
                    .execute_batch(
                        "INSERT OR IGNORE INTO search_message_rows(fts_rowid, message_id)
                     SELECT rowid, message_id FROM search_index;",
                    )
                    .map_err(|error| storage_error(&error))?;
            }
            if previous_schema_version < 42 {
                self.conn
                    .execute_batch(
                        "DELETE FROM search_message_rows
                         WHERE NOT EXISTS (
                             SELECT 1 FROM messages m WHERE m.id = search_message_rows.message_id
                         );",
                    )
                    .map_err(|error| storage_error(&error))?;
            }
            if previous_schema_version < 54 {
                super::search_fts::migrate(&self.conn)?;
                super::search_position_repair::schedule_existing_positions(&self.conn)?;
            }
            self.ensure_column("scheduled_sends", "remote_message_id", "TEXT")?;
            // v39：派发失败原因持久化；blob 回收引用检查走索引而非逐候选全表扫描。
            self.ensure_column("scheduled_sends", "last_error", "TEXT")?;
            // v51：历史发送中记录缺少可证明的认领身份，保持 NULL。
            self.ensure_column("scheduled_sends", "claim_attempt_id", "TEXT")?;
            self.conn
                .execute_batch(
                    "CREATE INDEX IF NOT EXISTS idx_messages_body_ref
                        ON messages(body_ref);
                    CREATE INDEX IF NOT EXISTS idx_attachments_blob_ref
                        ON attachments(blob_ref);
                    CREATE INDEX IF NOT EXISTS idx_outbox_due
                        ON outbox_operations(status, requires_remote_verification, next_attempt_at_epoch_secs, account_id, created_at);",
                )
                .map_err(|error| storage_error(&error))?;
            // 29 前的 retry 没有请求身份、认领时间或远端 outcome；升级后禁止直接重发。
            if previous_schema_version > 0 && previous_schema_version < 33 {
                self.conn
                    .execute(
                        "UPDATE outbox_operations
                     SET requires_remote_verification = 1,
                         next_attempt_at_epoch_secs = 0
                     WHERE status IN ('pending', 'running', 'failed')",
                        [],
                    )
                    .map_err(|error| storage_error(&error))?;
            }
            // 依赖后补列的索引必须在 ensure_column 之后创建，否则旧库会因缺列而失败。
            self.conn
                .execute_batch(
                    "CREATE INDEX IF NOT EXISTS idx_messages_date_epoch
                        ON messages(date_epoch DESC);
                    CREATE INDEX IF NOT EXISTS idx_messages_folder
                        ON messages(folder_id, pinned DESC, created_at DESC);
                    CREATE INDEX IF NOT EXISTS idx_messages_folder_order
                        ON messages(folder_id, pinned, COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER)));
                    CREATE INDEX IF NOT EXISTS idx_messages_thread
                        ON messages(account_id, thread_id, created_at DESC);
                    CREATE INDEX IF NOT EXISTS idx_messages_rfc_mid
                        ON messages(account_id, rfc_message_id) WHERE rfc_message_id IS NOT NULL;
                    CREATE INDEX IF NOT EXISTS idx_messages_rfc_thread_nocase
                        ON messages(account_id, LOWER(rfc_message_id))
                        WHERE rfc_message_id IS NOT NULL AND thread_id IS NOT NULL;
                    CREATE INDEX IF NOT EXISTS idx_messages_thread_subject
                        ON messages(account_id, LOWER(from_address), thread_subject)
                        WHERE thread_subject IS NOT NULL AND thread_id IS NOT NULL AND rfc_message_id IS NULL;
                    CREATE INDEX IF NOT EXISTS idx_messages_thread_reply
                        ON messages(account_id, LOWER(in_reply_to))
                        WHERE in_reply_to IS NOT NULL AND thread_id IS NOT NULL;
                    CREATE INDEX IF NOT EXISTS idx_messages_snoozed
                        ON messages(snoozed_until_epoch) WHERE snoozed_until_epoch IS NOT NULL;
                    CREATE INDEX IF NOT EXISTS idx_messages_category
                        ON messages(account_id, category_bucket);",
                )
                .map_err(|error| storage_error(&error))?;
            // 自愈遗留数据：早期版本曾用枚举 Debug 形态（如 `Inbox`）存 special_use。
            self.conn
                .execute(
                    "UPDATE folders SET special_use = LOWER(special_use)
                    WHERE special_use IS NOT NULL AND special_use <> LOWER(special_use)",
                    [],
                )
                .map_err(|error| storage_error(&error))?;
            self.heal_folder_display_metadata()?;
            self.backfill_message_thread_ids()
        })();
        match migration_result {
            Ok(()) => self
                .conn
                .execute_batch("COMMIT")
                .map_err(|error| storage_error(&error)),
            Err(error) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    }

    pub(crate) fn ensure_column(
        &self,
        table_name: &str,
        column_name: &str,
        definition: &str,
    ) -> AppResult<()> {
        if self.column_exists(table_name, column_name)? {
            return Ok(());
        }
        self.conn
            .execute(
                &format!("ALTER TABLE {table_name} ADD COLUMN {column_name} {definition}"),
                [],
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    pub(crate) fn column_exists(&self, table_name: &str, column_name: &str) -> AppResult<bool> {
        let mut statement = self
            .conn
            .prepare(&format!("PRAGMA table_info({table_name})"))
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|error| storage_error(&error))?;
        for row in rows {
            if row.map_err(|error| storage_error(&error))? == column_name {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
