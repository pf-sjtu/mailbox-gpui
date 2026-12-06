use crate::*;
use std::collections::HashSet;

/// 脱敏存储的聚合体量与年龄，统计的是字段有效字节。
#[derive(Debug, serde::Serialize)]
#[allow(missing_docs)]
pub struct DeidStorageStats {
    pub entity_count: u64,
    pub entity_payload_bytes: u64,
    pub entities_inactive_30_days: u64,
    pub archive_count: u64,
    pub archive_payload_bytes: u64,
    pub archives_older_than_30_days: u64,
}

impl MailboxStore {
    /// 只读聚合统计，不解析 archive span，也不返回实体或邮件内容。
    ///
    /// # Errors
    ///
    /// 读取脱敏表失败时返回存储错误。
    pub fn deid_storage_stats(&self) -> AppResult<DeidStorageStats> {
        self.conn.query_row(
            "SELECT entity.*, archive.* FROM (
               SELECT COUNT(*),
                      COALESCE(SUM(length(CAST(kind AS BLOB)) + length(CAST(normalized AS BLOB))
                          + length(CAST(original AS BLOB))), 0),
                      COUNT(CASE WHEN COALESCE(last_used_at, created_at) < datetime('now', '-30 days') THEN 1 END)
               FROM deid_entities
             ) entity CROSS JOIN (
               SELECT COUNT(*), COALESCE(SUM(length(spans)), 0),
                      COUNT(CASE WHEN created_at < datetime('now', '-30 days') THEN 1 END)
               FROM message_deid
             ) archive",
            [],
            |row| Ok(DeidStorageStats {
                entity_count: row.get(0)?,
                entity_payload_bytes: row.get(1)?,
                entities_inactive_30_days: row.get(2)?,
                archive_count: row.get(3)?,
                archive_payload_bytes: row.get(4)?,
                archives_older_than_30_days: row.get(5)?,
            }),
        ).map_err(|error| storage_error(&error))
    }
}

/// `message_deid.spans` BLOB 中每条记录的固定字节数：
/// `[u32 start][u32 end][u32 entity_id][u32 split]`（小端，见 ai-deid-gateway design D5）。
const DEID_SPAN_RECORD_BYTES: usize = 16;

/// `get_or_create` 在并发 UNIQUE 冲突下的最大重试次数。
const DEID_ENTITY_MAX_ATTEMPTS: u32 = 5;

/// 把 span 列表编码为紧凑 BLOB：重复 `[u32 start][u32 end][u32 entity_id][u32 split]`（小端）。
fn encode_deid_spans(spans: &[DeidSpan]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(spans.len() * DEID_SPAN_RECORD_BYTES);
    for span in spans {
        blob.extend_from_slice(&span.start.to_le_bytes());
        blob.extend_from_slice(&span.end.to_le_bytes());
        blob.extend_from_slice(&span.entity_id.to_le_bytes());
        blob.extend_from_slice(&span.split.to_le_bytes());
    }
    blob
}

/// 解码 `message_deid.spans` BLOB；长度不是 16 的倍数视为数据损坏。
fn decode_deid_spans(blob: &[u8]) -> AppResult<Vec<DeidSpan>> {
    if !blob.len().is_multiple_of(DEID_SPAN_RECORD_BYTES) {
        return Err(AppError::Storage {
            code: "DEID_SPANS_BLOB_INVALID".to_owned(),
            message: format!(
                "message_deid.spans length {} is not a multiple of {DEID_SPAN_RECORD_BYTES}",
                blob.len()
            ),
            retryable: false,
        });
    }
    let mut spans = Vec::with_capacity(blob.len() / DEID_SPAN_RECORD_BYTES);
    for chunk in blob.chunks_exact(DEID_SPAN_RECORD_BYTES) {
        let read = |offset: usize| {
            u32::from_le_bytes([
                chunk[offset],
                chunk[offset + 1],
                chunk[offset + 2],
                chunk[offset + 3],
            ])
        };
        spans.push(DeidSpan {
            start: read(0),
            end: read(4),
            entity_id: read(8),
            split: read(12),
        });
    }
    Ok(spans)
}

impl MailboxStore {
    /// 按 `(kind, normalized)` 取实体；不存在则分配 kind 内下一编号插入。
    ///
    /// 命中既有条目时刷新 `last_used_at`（GC 依据）并返回首次记录的 `original`，不覆盖。
    /// 并发写入撞上 `UNIQUE(kind, normalized)` 或 `UNIQUE(kind, ordinal)` 时重读/重算重试。
    ///
    /// # Errors
    ///
    /// 当查询/写入失败、编号溢出或重试耗尽仍冲突时返回 `AppError::Storage`。
    pub fn deid_entity_get_or_create(
        &self,
        kind: &str,
        normalized: &str,
        original: &str,
    ) -> AppResult<DeidEntityRecord> {
        for _ in 0..DEID_ENTITY_MAX_ATTEMPTS {
            if let Some(record) = self.deid_entity_lookup(kind, normalized)? {
                self.conn
                    .execute(
                        "UPDATE deid_entities SET last_used_at = CURRENT_TIMESTAMP
                         WHERE id = ?1",
                        [record.id],
                    )
                    .map_err(|error| storage_error(&error))?;
                return Ok(record);
            }
            let ordinal = self.deid_entity_next_ordinal(kind)?;
            match self.conn.execute(
                "INSERT INTO deid_entities (kind, normalized, original, ordinal)
                 VALUES (?1, ?2, ?3, ?4)",
                (kind, normalized, original, ordinal),
            ) {
                Ok(_) => {
                    return Ok(DeidEntityRecord {
                        id: self.conn.last_insert_rowid(),
                        kind: kind.to_owned(),
                        normalized: normalized.to_owned(),
                        original: original.to_owned(),
                        ordinal,
                    });
                }
                Err(rusqlite::Error::SqliteFailure(error, _))
                    if error.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    // 其他连接抢先写入：下一轮循环重读 (kind, normalized) 或重算 ordinal。
                }
                Err(error) => return Err(storage_error(&error)),
            }
        }
        Err(AppError::Storage {
            code: "DEID_ENTITY_ALLOCATE_FAILED".to_owned(),
            message: "deid_entities insert kept hitting UNIQUE conflicts".to_owned(),
            retryable: true,
        })
    }

    /// 按占位符 `(kind, ordinal)` 取原文；不存在返回 `None`。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn deid_entity_by_placeholder(
        &self,
        kind: &str,
        ordinal: u32,
    ) -> AppResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT original FROM deid_entities WHERE kind = ?1 AND ordinal = ?2",
                (kind, ordinal),
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 按主键 `id` 读取实体字典条目；不存在返回 `None`。
    ///
    /// `message_deid` 缓存命中渲染时需要按 `entity_id` 反查 `kind`/`ordinal`/`original`。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn deid_entity_by_id(&self, id: i64) -> AppResult<Option<DeidEntityRecord>> {
        self.conn
            .query_row(
                "SELECT id, kind, normalized, original, ordinal
                 FROM deid_entities
                 WHERE id = ?1",
                [id],
                |row| {
                    Ok(DeidEntityRecord {
                        id: row.get(0)?,
                        kind: row.get(1)?,
                        normalized: row.get(2)?,
                        original: row.get(3)?,
                        ordinal: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 按 `(kind, normalized)` 读取实体字典条目；不存在返回 `None`。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn deid_entity_lookup(
        &self,
        kind: &str,
        normalized: &str,
    ) -> AppResult<Option<DeidEntityRecord>> {
        self.conn
            .query_row(
                "SELECT id, kind, normalized, original, ordinal
                 FROM deid_entities
                 WHERE kind = ?1 AND normalized = ?2",
                (kind, normalized),
                |row| {
                    Ok(DeidEntityRecord {
                        id: row.get(0)?,
                        kind: row.get(1)?,
                        normalized: row.get(2)?,
                        original: row.get(3)?,
                        ordinal: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 读取邮件级脱敏档案；`(message_id, input_hash)` 未命中返回 `None`。
    ///
    /// # Errors
    ///
    /// 当查询失败或 spans BLOB 损坏时返回 `AppError::Storage`。
    pub fn message_deid_get(
        &self,
        message_id: &str,
        input_hash: &str,
    ) -> AppResult<Option<MessageDeidRecord>> {
        let row = self
            .conn
            .query_row(
                "SELECT policy_version, model_version, spans
                 FROM message_deid
                 WHERE message_id = ?1 AND input_hash = ?2",
                (message_id, input_hash),
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| storage_error(&error))?;
        row.map(|(policy_version, model_version, blob)| {
            Ok(MessageDeidRecord {
                policy_version,
                model_version,
                spans: decode_deid_spans(&blob)?,
            })
        })
        .transpose()
    }

    /// 写入邮件级脱敏档案；同 `(message_id, input_hash)` 覆盖（策略/模型升级后重写）。
    ///
    /// # Errors
    ///
    /// 当 `message_id` 不存在（外键）或写入失败时返回 `AppError::Storage`。
    pub fn message_deid_put(
        &self,
        message_id: &str,
        input_hash: &str,
        policy_version: &str,
        model_version: &str,
        spans: &[DeidSpan],
    ) -> AppResult<()> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO message_deid
                    (message_id, input_hash, policy_version, model_version, spans)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                (
                    message_id,
                    input_hash,
                    policy_version,
                    model_version,
                    encode_deid_spans(spans),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// GC：删除「过期且无任何 `message_deid` 引用」的实体，返回删除条数。
    ///
    /// 过期判定：`COALESCE(last_used_at, created_at)` 早于 `cutoff_epoch_secs`。
    /// spans 是 BLOB，纯 SQL 无法判引用，这里在 Rust 侧扫描 `message_deid`
    /// 收集被引用的实体 id 集合（档案规模小，可接受）。
    ///
    /// # Errors
    ///
    /// 当查询、BLOB 解码或删除失败时返回 `AppError::Storage`。
    pub fn deid_entity_gc_unused(&self, cutoff_epoch_secs: i64) -> AppResult<usize> {
        let referenced = self.deid_referenced_entity_ids()?;
        let candidates = {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT id FROM deid_entities
                     WHERE CAST(strftime('%s', COALESCE(last_used_at, created_at)) AS INTEGER) < ?1",
                )
                .map_err(|error| storage_error(&error))?;
            statement
                .query_map([cutoff_epoch_secs], |row| row.get::<_, i64>(0))
                .map_err(|error| storage_error(&error))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| storage_error(&error))?
        };
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let mut removed = 0_usize;
        for id in candidates {
            if referenced.contains(&id) {
                continue;
            }
            tx.execute("DELETE FROM deid_entities WHERE id = ?1", [id])
                .map_err(|error| storage_error(&error))?;
            removed += 1;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(removed)
    }

    /// kind 内下一个待分配编号（`MAX(ordinal) + 1`，首条为 1）。
    fn deid_entity_next_ordinal(&self, kind: &str) -> AppResult<u32> {
        let value: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(ordinal), 0) + 1 FROM deid_entities WHERE kind = ?1",
                [kind],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        u32::try_from(value).map_err(|_error| AppError::Storage {
            code: "DEID_ORDINAL_OVERFLOW".to_owned(),
            message: format!("deid ordinal overflow for kind {kind}"),
            retryable: false,
        })
    }

    /// 扫描全部 `message_deid.spans`，收集仍被档案引用的实体 id 集合。
    fn deid_referenced_entity_ids(&self) -> AppResult<HashSet<i64>> {
        let mut statement = self
            .conn
            .prepare("SELECT spans FROM message_deid")
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([], |row| row.get::<_, Vec<u8>>(0))
            .map_err(|error| storage_error(&error))?;
        let mut referenced = HashSet::new();
        for row in rows {
            let blob = row.map_err(|error| storage_error(&error))?;
            for span in decode_deid_spans(&blob)? {
                referenced.insert(i64::from(span.entity_id));
            }
        }
        Ok(referenced)
    }
}
