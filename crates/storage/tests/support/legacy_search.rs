use rusqlite::Connection;
use std::path::Path;

/// 通过展开合成 v54 文档构造旧版普通 FTS 表。测试仍经正常入口实际升级。
pub fn rewrite(path: &Path, version: u32) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "DROP TRIGGER search_message_rows_delete;
         DROP TABLE search_index;
         ALTER TABLE search_index_legacy RENAME TO search_index;
         CREATE TRIGGER search_message_rows_delete AFTER DELETE ON search_message_rows BEGIN
             DELETE FROM search_index WHERE rowid=OLD.fts_rowid;
         END;",
    )
    .unwrap();
    let mut reader = db
        .prepare("SELECT fts_rowid,message_id,payload FROM search_message_rows")
        .unwrap();
    let rows = reader
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })
        .unwrap();
    for row in rows {
        let (rowid, id, payload) = row.unwrap();
        let bytes = payload
            .strip_prefix(b"MBXZ\x01")
            .map_or(payload.clone(), |frame| {
                zstd::stream::decode_all(frame).unwrap()
            });
        let mut fields = bytes.as_slice();
        let mut cols = std::array::from_fn::<_, 5, _>(|_| {
            let (size, tail) = fields.split_first_chunk::<4>().unwrap();
            let (value, rest) = tail.split_at(u32::from_le_bytes(*size) as usize);
            fields = rest;
            String::from_utf8(value.to_vec()).unwrap()
        });
        for col in &mut cols {
            if version < 53 {
                if let Some((keywords, _)) = col.split_once(" \u{e002} ") {
                    col.truncate(keywords.len());
                }
            } else {
                *col = col.replace("\u{e003} ", "");
            }
        }
        let [subject, body, sender, recipients, attachments] = cols;
        db.execute(
            "INSERT INTO search_index(rowid,message_id,subject,body,sender,recipients,attachment_name)
             VALUES(?1,?2,?3,?4,?5,?6,?7)",
            (rowid, id, subject, body, sender, recipients, attachments),
        )
        .unwrap();
    }
    drop(reader);
    db.execute_batch(
        "ALTER TABLE search_message_rows DROP COLUMN payload;
         ALTER TABLE search_message_rows DROP COLUMN has_recipients;",
    )
    .unwrap();
    db.execute("DELETE FROM schema_migrations WHERE version>?1", [version])
        .unwrap();
    if version < 53 {
        db.execute_batch("DROP TABLE search_position_gaps;")
            .unwrap();
    }
}
