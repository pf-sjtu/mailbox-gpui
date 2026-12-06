use super::*;

const ORPHAN: &str = "NOT EXISTS(SELECT 1 FROM accounts a WHERE a.id=identities.account_id)";

pub(super) fn quarantine_one_identity(store: &MailboxStore) -> Result<usize, String> {
    let tx = store
        .conn
        .unchecked_transaction()
        .map_err(|e| e.to_string())?;
    let failures = tx
        .prepare("PRAGMA foreign_key_check")
        .map_err(|e| e.to_string())?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    if failures.len() != 1
        || failures[0].0 != "identities"
        || failures[0].2 != "accounts"
        || failures[0].1.is_none()
    {
        return Err("只允许恰好一条 identities→accounts 历史孤儿；其它违规拒绝恢复。".to_owned());
    }
    let orphan_count: u64 = tx
        .query_row(
            &format!("SELECT COUNT(*) FROM identities WHERE {ORPHAN}"),
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let has_trigger:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND tbl_name='identities')",[],|r|r.get(0)).map_err(|e|e.to_string())?;
    if orphan_count != 1 || has_trigger {
        return Err("身份孤儿集合或触发器超出安全恢复范围。".to_owned());
    }
    reject_inbound_references(&tx)?;
    let before = table_counts(&tx)?;
    tx.execute_batch(&format!("CREATE TABLE recovery_legacy_identities AS
        SELECT rowid AS recovery_source_rowid,identities.*,CURRENT_TIMESTAMP AS recovery_quarantined_at
        FROM identities WHERE {ORPHAN};")).map_err(|e|e.to_string())?;
    let deleted = tx
        .execute(&format!("DELETE FROM identities WHERE {ORPHAN}"), [])
        .map_err(|e| e.to_string())?;
    let mut after = table_counts(&tx)?;
    if deleted != 1 || after.remove("recovery_legacy_identities") != Some(1) {
        return Err("身份隔离行数不一致，已回滚。".to_owned());
    }
    let old_identities = before.get("identities").copied().unwrap_or(0);
    if after.get("identities").copied() != Some(old_identities.saturating_sub(1)) {
        return Err("身份减少量与隔离行数不一致，已回滚。".to_owned());
    }
    after.insert("identities".to_owned(), old_identities);
    if after != before {
        return Err("隔离改变了其他业务表的行数，已回滚。".to_owned());
    }
    let violations: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_check)",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let quick: String = tx
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if violations || quick != "ok" {
        return Err("候选数据库完整性校验失败，已回滚。".to_owned());
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(deleted)
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn table_names(conn: &Connection) -> Result<Vec<String>, String> {
    conn.prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .map_err(|e|e.to_string())?.query_map([],|r|r.get(0)).map_err(|e|e.to_string())?
        .collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())
}

fn table_counts(conn: &Connection) -> Result<BTreeMap<String, u64>, String> {
    table_names(conn)?
        .into_iter()
        .map(|table| {
            let count = conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {}", quote(&table)),
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            Ok((table, count))
        })
        .collect()
}

fn reject_inbound_references(conn: &Connection) -> Result<(), String> {
    for table in table_names(conn)? {
        let references = conn
            .prepare(&format!("PRAGMA foreign_key_list({})", quote(&table)))
            .map_err(|e| e.to_string())?
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        for (parent, from, to) in references {
            if parent != "identities" {
                continue;
            }
            let has_dependents: bool = conn
                .query_row(
                    &format!(
                        "SELECT EXISTS(SELECT 1 FROM {} child JOIN identities
                ON child.{}=identities.{} WHERE {ORPHAN})",
                        quote(&table),
                        quote(&from),
                        quote(to.as_deref().unwrap_or("id"))
                    ),
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if has_dependents {
                return Err("孤立身份仍被加密密钥或其它业务记录引用，拒绝隔离。".to_owned());
            }
        }
    }
    Ok(())
}
