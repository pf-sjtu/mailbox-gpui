//! RFC 反向引用边；调用方须在迁移/邮件写入事务内维护。

use crate::{AppResult, storage_error};
use mailbox_core::ThreadId;
use rusqlite::{Connection, OptionalExtension};
use std::collections::HashSet;

use super::threads_inbox::{build_references_storage, normalize_rfc_id_token};

const CREATE_EDGES: &str = "
    CREATE TABLE IF NOT EXISTS thread_reference_edges (
        message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
        account_id TEXT NOT NULL,
        reference_id TEXT NOT NULL COLLATE NOCASE,
        PRIMARY KEY(message_id, reference_id)
    );
    CREATE INDEX IF NOT EXISTS idx_thread_reference_edges_reverse
        ON thread_reference_edges(account_id, reference_id, message_id);";

const INSERT_EDGE: &str = "INSERT OR IGNORE INTO thread_reference_edges
    (message_id, account_id, reference_id) VALUES (?1, ?2, ?3)";

/// v47 迁移调用：创建索引并从历史持久化头字段重建全部边。
/// 不自行提交，整个重建与 schema 版本发布属于调用方的同一事务。
pub(super) fn backfill_thread_references(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(CREATE_EDGES)
        .map_err(|e| storage_error(&e))?;
    conn.execute("DELETE FROM thread_reference_edges", [])
        .map_err(|e| storage_error(&e))?;
    let mut source = conn
        .prepare(
            "SELECT id, account_id, in_reply_to, references_ids FROM messages
         WHERE in_reply_to IS NOT NULL OR references_ids IS NOT NULL",
        )
        .map_err(|e| storage_error(&e))?;
    let mut insert = conn.prepare(INSERT_EDGE).map_err(|e| storage_error(&e))?;
    let rows = source
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(|e| storage_error(&e))?;
    for row in rows {
        let (message_id, account_id, reply, refs) = row.map_err(|e| storage_error(&e))?;
        for reference in build_references_storage(reply.as_deref(), refs.as_deref()).2 {
            insert
                .execute((&message_id, &account_id, reference.to_ascii_lowercase()))
                .map_err(|e| storage_error(&e))?;
        }
    }
    Ok(())
}

/// 在当前邮件写入事务内刷新边，读取 COALESCE 等更新完成后的最终持久化值。
/// 行不存在时删除残留边并返回；删除也由外键级联覆盖。
pub(super) fn refresh_thread_references(conn: &Connection, message_id: &str) -> AppResult<()> {
    conn.prepare_cached("DELETE FROM thread_reference_edges WHERE message_id=?1")
        .map_err(|e| storage_error(&e))?
        .execute([message_id])
        .map_err(|e| storage_error(&e))?;
    let row: Option<(String, Option<String>, Option<String>)> = conn
        .prepare_cached("SELECT account_id, in_reply_to, references_ids FROM messages WHERE id=?1")
        .map_err(|e| storage_error(&e))?
        .query_row([message_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(|e| storage_error(&e))?;
    if let Some((account_id, reply, refs)) = row {
        let mut insert = conn
            .prepare_cached(INSERT_EDGE)
            .map_err(|e| storage_error(&e))?;
        for reference in build_references_storage(reply.as_deref(), refs.as_deref()).2 {
            insert
                .execute((message_id, &account_id, reference.to_ascii_lowercase()))
                .map_err(|e| storage_error(&e))?;
        }
    }
    Ok(())
}

const REFERENCING_THREADS: &str = "SELECT m.thread_id FROM thread_reference_edges e
    JOIN messages m ON m.id=e.message_id AND m.account_id=e.account_id
    WHERE e.account_id=?1 AND e.reference_id=?2 AND m.thread_id IS NOT NULL
    ORDER BY m.rowid ASC";

/// 精确 token 查找并保持旧反向查询的邮件 rowid 顺序，线程重复只保留首次出现。
pub(super) fn threads_referencing(
    conn: &Connection,
    account_id: &str,
    reference_id: &str,
) -> AppResult<Vec<ThreadId>> {
    let Some(reference) = normalize_rfc_id_token(reference_id) else {
        return Ok(Vec::new());
    };
    let mut stmt = conn
        .prepare_cached(REFERENCING_THREADS)
        .map_err(|e| storage_error(&e))?;
    let rows = stmt
        .query_map((account_id, reference.to_ascii_lowercase()), |row| {
            crate::parse_uuid_column(row, 0)
        })
        .map_err(|e| storage_error(&e))?;
    let mut seen = HashSet::new();
    let mut threads = Vec::new();
    for row in rows {
        let thread = row.map_err(|e| storage_error(&e))?;
        if seen.insert(thread) {
            threads.push(thread);
        }
    }
    Ok(threads)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys=ON; BEGIN;
            CREATE TABLE messages(id TEXT PRIMARY KEY,account_id TEXT NOT NULL,
                thread_id TEXT,in_reply_to TEXT,references_ids TEXT);",
        )
        .unwrap();
        backfill_thread_references(&conn).unwrap();
        conn
    }

    fn add(
        conn: &Connection,
        id: &str,
        account: &str,
        thread: Uuid,
        reply: Option<&str>,
        refs: Option<&str>,
    ) {
        conn.execute(
            "INSERT INTO messages VALUES(?1,?2,?3,?4,?5)",
            (id, account, thread.to_string(), reply, refs),
        )
        .unwrap();
    }

    #[test]
    fn historical_backfill_is_exact_case_insensitive_account_scoped_and_rowid_ordered() {
        let conn = fixture();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        add(&conn, "z", "a", first, None, Some("<OTHER@x> <PARENT@x>"));
        add(
            &conn,
            "a",
            "a",
            second,
            Some("parent@X"),
            Some("<parent@x> <PARENT@X>"),
        );
        add(&conn, "duplicate", "a", first, Some("<parent@x>"), None);
        add(
            &conn,
            "substring",
            "a",
            Uuid::new_v4(),
            None,
            Some("<parent@x.extra>"),
        );
        add(
            &conn,
            "other-account",
            "b",
            Uuid::new_v4(),
            Some("<parent@x>"),
            None,
        );
        backfill_thread_references(&conn).unwrap();
        assert_eq!(
            threads_referencing(&conn, "a", "PARENT@x").unwrap(),
            vec![first, second]
        );
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM thread_reference_edges WHERE message_id='a'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        let plan: Vec<String> = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {REFERENCING_THREADS}"))
            .unwrap()
            .query_map(("a", "<parent@x>"), |r| r.get(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            plan.iter()
                .any(|p| p.contains("idx_thread_reference_edges_reverse")
                    && p.contains("reference_id=?")),
            "{plan:?}"
        );
    }

    #[test]
    fn refresh_reads_persisted_coalesce_values_and_tracks_current_thread_then_cascades() {
        let conn = fixture();
        let old = Uuid::new_v4();
        let merged = Uuid::new_v4();
        add(
            &conn,
            "m",
            "a",
            old,
            Some("<parent@x>"),
            Some("<ancestor@x>"),
        );
        refresh_thread_references(&conn, "m").unwrap();
        conn.execute("UPDATE messages SET in_reply_to=COALESCE(?1,in_reply_to), references_ids=COALESCE(?2,references_ids),thread_id=?3 WHERE id='m'",
            (None::<String>,Some("<new@x>"),merged.to_string())).unwrap();
        refresh_thread_references(&conn, "m").unwrap();
        assert!(
            threads_referencing(&conn, "a", "<ancestor@x>")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            threads_referencing(&conn, "a", "<parent@x>").unwrap(),
            vec![merged]
        );
        assert_eq!(
            threads_referencing(&conn, "a", "<new@x>").unwrap(),
            vec![merged]
        );
        conn.execute("DELETE FROM messages WHERE id='m'", [])
            .unwrap();
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM thread_reference_edges", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        refresh_thread_references(&conn, "m").unwrap();
    }

    #[test]
    fn rebuild_and_refresh_are_rolled_back_with_callers_transaction() {
        let conn = fixture();
        let thread = Uuid::new_v4();
        add(&conn, "m", "a", thread, Some("<old@x>"), None);
        refresh_thread_references(&conn, "m").unwrap();
        conn.execute_batch(
            "COMMIT; BEGIN; UPDATE messages SET in_reply_to='<new@x>' WHERE id='m';",
        )
        .unwrap();
        backfill_thread_references(&conn).unwrap();
        assert!(
            threads_referencing(&conn, "a", "<old@x>")
                .unwrap()
                .is_empty()
        );
        conn.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            threads_referencing(&conn, "a", "<old@x>").unwrap(),
            vec![thread]
        );
        assert!(
            threads_referencing(&conn, "a", "<new@x>")
                .unwrap()
                .is_empty()
        );
    }
}
