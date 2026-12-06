use crate::*;
use rusqlite::{Connection, Row, Transaction};

const LEGACY_SQL: &str = "CREATE VIRTUAL TABLE search_index_legacy USING fts5(
    message_id UNINDEXED,subject,body,sender,recipients,attachment_name,tokenize='unicode61'
);";
// 正文索引前缀为 64 KiB，留出分词扩张及长地址、主题、附件名列表的空间。
const MAX_DECODED_PAYLOAD_BYTES: usize = 64 * 1024 * 1024;

pub(super) fn migrate(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(
        "DROP TRIGGER search_message_rows_delete;
         ALTER TABLE search_index RENAME TO search_index_legacy;
         ALTER TABLE search_message_rows ADD COLUMN payload BLOB;
         ALTER TABLE search_message_rows ADD COLUMN has_recipients INTEGER NOT NULL DEFAULT 0;
         CREATE VIRTUAL TABLE search_index USING fts5(
             message_id UNINDEXED, subject, body, sender, recipients, attachment_name,
             tokenize='unicode61', detail=full, content='', contentless_delete=1
         );
         CREATE TRIGGER search_message_rows_delete AFTER DELETE ON search_message_rows BEGIN
             DELETE FROM search_index WHERE rowid=OLD.fts_rowid AND OLD.payload IS NOT NULL;
             DELETE FROM search_index_legacy WHERE rowid=OLD.fts_rowid AND OLD.payload IS NULL;
         END;",
    )
    .map_err(|error| storage_error(&error))
}

pub(super) fn finish_migration(conn: &Transaction<'_>) -> AppResult<()> {
    // 删除旧 FTS 段，将空闲页还给同一数据库。保留空兼容表供已预编译查询重试。
    conn.execute_batch("DROP TABLE search_index_legacy;")
        .and_then(|()| conn.execute_batch(LEGACY_SQL))
        .map_err(|error| storage_error(&error))?;
    super::database_space::schedule(conn)
}

pub(super) type IndexColumns = [String; 5];

pub(super) struct IndexRow {
    pub rowid: i64,
    pub columns: IndexColumns,
    pub legacy: bool,
}

pub(super) const COLUMNS_SQL: &str =
    "r.payload, i.subject, i.body, i.sender, i.recipients, i.attachment_name";
pub(super) const LEGACY_JOIN: &str =
    "LEFT JOIN search_index_legacy i ON i.rowid=r.fts_rowid AND r.payload IS NULL";

#[derive(Default)]
pub(super) struct IndexDecoder {
    zstd: zstd::bulk::Decompressor<'static>,
    buffer: Vec<u8>,
}

impl IndexDecoder {
    pub(super) fn columns<'a>(
        &'a mut self,
        row: &'a Row<'_>,
        offset: usize,
    ) -> rusqlite::Result<[&'a str; 5]> {
        use rusqlite::types::ValueRef;
        if let ValueRef::Blob(payload) = row.get_ref(offset)? {
            return self.unpack(payload).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    offset,
                    rusqlite::types::Type::Blob,
                    Box::new(error),
                )
            });
        }
        let field = |n| {
            let value = row.get_ref(offset + n)?;
            value
                .as_str_or_null()
                .map(Option::unwrap_or_default)
                .map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        offset + n,
                        value.data_type(),
                        Box::new(error),
                    )
                })
        };
        Ok([field(1)?, field(2)?, field(3)?, field(4)?, field(5)?])
    }

    fn unpack<'a>(&'a mut self, payload: &'a [u8]) -> AppResult<[&'a str; 5]> {
        let mut bytes = if let Some(frame) = payload.strip_prefix(BLOB_ZSTD_MAGIC) {
            let length = zstd::zstd_safe::get_frame_content_size(frame)
                .ok()
                .flatten()
                .and_then(|length| usize::try_from(length).ok())
                .filter(|length| *length <= MAX_DECODED_PAYLOAD_BYTES)
                .ok_or_else(invalid_payload)?;
            self.buffer.clear();
            self.buffer
                .try_reserve(length)
                .map_err(|_| invalid_payload())?;
            self.zstd
                .decompress_to_buffer(frame, &mut self.buffer)
                .map_err(|error| AppError::Storage {
                    code: "SEARCH_INDEX_DECOMPRESS_FAILED".to_owned(),
                    message: error.to_string(),
                    retryable: false,
                })?;
            self.buffer.as_slice()
        } else {
            payload
        };
        let mut columns = [""; 5];
        for field in &mut columns {
            let (size, tail) = bytes.split_first_chunk::<4>().ok_or_else(invalid_payload)?;
            let (value, rest) = tail
                .split_at_checked(u32::from_le_bytes(*size) as usize)
                .ok_or_else(invalid_payload)?;
            *field = str::from_utf8(value).map_err(|_| invalid_payload())?;
            bytes = rest;
        }
        if !bytes.is_empty() {
            return Err(invalid_payload());
        }
        Ok(columns)
    }
}

pub(super) fn is_payload_error(error: &rusqlite::Error) -> bool {
    matches!(error, rusqlite::Error::FromSqlConversionFailure(_, rusqlite::types::Type::Blob, source)
        if source.is::<AppError>())
}

pub(super) fn replace_damaged_payload(
    tx: &Transaction<'_>,
    rowid: i64,
    columns: [&str; 5],
) -> AppResult<()> {
    tx.execute(
        "UPDATE search_message_rows SET payload=?2 WHERE fts_rowid=?1",
        (rowid, pack(&columns)?),
    )
    .map(|_| ())
    .map_err(|error| storage_error(&error))
}

pub(super) fn read(conn: &Connection, id: &str) -> AppResult<Option<IndexRow>> {
    let sql = format!(
        "SELECT r.fts_rowid, r.payload IS NULL, {COLUMNS_SQL}
         FROM search_message_rows r {LEGACY_JOIN} WHERE r.message_id=?1
           AND (r.payload IS NOT NULL OR i.rowid IS NOT NULL) LIMIT 1"
    );
    conn.prepare_cached(&sql)
        .and_then(|mut statement| {
            statement
                .query_row([id], |row| {
                    Ok(IndexRow {
                        rowid: row.get(0)?,
                        legacy: row.get(1)?,
                        columns: IndexDecoder::default().columns(row, 2)?.map(str::to_owned),
                    })
                })
                .optional()
        })
        .map_err(|error| storage_error(&error))
}

fn pack(columns: &[&str; 5]) -> AppResult<Vec<u8>> {
    let mut bytes = Vec::with_capacity(20 + columns.iter().map(|field| field.len()).sum::<usize>());
    for field in columns {
        let length = u32::try_from(field.len()).map_err(|_| invalid_payload())?;
        bytes.extend(length.to_le_bytes());
        bytes.extend(field.as_bytes());
    }
    compress_blob_bytes(&bytes)
}

fn invalid_payload() -> AppError {
    AppError::validation("SEARCH_INDEX_PAYLOAD_INVALID", "全文索引列数据无效")
}

fn insert_fts(
    conn: &Connection,
    id: &str,
    rowid: i64,
    [subject, body, sender, recipients, attachments]: [&str; 5],
) -> AppResult<()> {
    conn.prepare_cached(
        "INSERT INTO search_index(rowid,message_id,subject,body,sender,recipients,attachment_name)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )
    .and_then(|mut stmt| stmt.execute((rowid, id, subject, body, sender, recipients, attachments)))
    .map(|_| ())
    .map_err(|error| storage_error(&error))
}

pub(super) fn insert(conn: &Transaction<'_>, id: &str, columns: [&str; 5]) -> AppResult<()> {
    let payload = pack(&columns)?;
    let rowid = conn
        .prepare_cached(
            "INSERT INTO search_message_rows(message_id,payload,has_recipients) VALUES(?1,?2,?3)
         RETURNING fts_rowid",
        )
        .and_then(|mut stmt| {
            stmt.query_row((id, payload, !columns[3].is_empty()), |row| row.get(0))
        })
        .map_err(|error| storage_error(&error))?;
    insert_fts(conn, id, rowid, columns)
}

pub(super) fn update(conn: &Transaction<'_>, id: &str, row: &IndexRow) -> AppResult<()> {
    let [subject, body, sender, recipients, attachments] =
        row.columns.each_ref().map(String::as_str);
    let sql = if row.legacy {
        "UPDATE search_index_legacy SET message_id=?2,subject=?3,body=?4,sender=?5,recipients=?6,attachment_name=?7 WHERE rowid=?1"
    } else {
        "UPDATE search_index SET message_id=?2,subject=?3,body=?4,sender=?5,recipients=?6,attachment_name=?7 WHERE rowid=?1"
    };
    if !row.legacy {
        update_payload(conn, row)?;
    }
    conn.prepare_cached(sql)
        .and_then(|mut stmt| {
            stmt.execute((
                row.rowid,
                id,
                subject,
                body,
                sender,
                recipients,
                attachments,
            ))
        })
        .map(|_| ())
        .map_err(|error| storage_error(&error))
}

fn update_payload(conn: &Connection, row: &IndexRow) -> AppResult<()> {
    let payload = pack(&row.columns.each_ref().map(String::as_str))?;
    conn.prepare_cached(
        "UPDATE search_message_rows SET payload=?2,has_recipients=?3 WHERE fts_rowid=?1",
    )
    .and_then(|mut stmt| stmt.execute((row.rowid, payload, !row.columns[3].is_empty())))
    .map(|_| ())
    .map_err(|error| storage_error(&error))
}

pub(super) fn move_legacy(conn: &Transaction<'_>, id: &str, row: &IndexRow) -> AppResult<()> {
    insert_fts(
        conn,
        id,
        row.rowid,
        row.columns.each_ref().map(String::as_str),
    )?;
    update_payload(conn, row)?;
    conn.prepare_cached("DELETE FROM search_index_legacy WHERE rowid=?1")
        .and_then(|mut stmt| stmt.execute([row.rowid]))
        .map(|_| ())
        .map_err(|error| storage_error(&error))
}

pub(super) fn copy_legacy(conn: &Transaction<'_>, row: &IndexRow, id: &str) -> AppResult<()> {
    let rowid: i64 = conn
        .query_row(
            "INSERT INTO search_message_rows(message_id) VALUES(?1) RETURNING fts_rowid",
            [id],
            |row| row.get(0),
        )
        .map_err(|error| storage_error(&error))?;
    conn.execute(
        "INSERT INTO search_index_legacy(rowid,message_id,subject,body,sender,recipients,attachment_name)
         SELECT ?1,?2,subject,body,sender,recipients,attachment_name FROM search_index_legacy WHERE rowid=?3",
        (rowid, id, row.rowid),
    )
    .map(|_| ())
    .map_err(|error| storage_error(&error))
}
