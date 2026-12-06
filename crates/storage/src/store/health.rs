use crate::*;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

/// 只读数据库、引用与磁盘检查结果。
#[allow(missing_docs)]
#[derive(Debug, Serialize)]
pub struct StorageHealth {
    pub schema_version: u32,
    pub supported_schema_version: u32,
    pub foreign_key_violations: u64,
    pub search_mismatched_rows: u64,
    pub search_unindexed_messages: u64,
    pub referenced_blobs: usize,
    pub missing_blobs: usize,
    pub orphan_blobs: usize,
    pub unsafe_blob_paths: usize,
    pub blob_bytes: u64,
    pub blob_scan_complete: bool,
}

impl MailboxStore {
    /// 从一个只读事务检查 SQLite、FTS 映射和本地文件引用。
    /// blob 检查超过文件预算时将返回部分结果。
    ///
    /// # Errors
    ///
    /// `SQLite` 查询或文件系统遍历失败时返回存储错误。
    pub fn storage_health(&self, blob_root: &Path, scan_limit: usize) -> AppResult<StorageHealth> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let schema_version = self.schema_version()?;
        let mut statement = tx
            .prepare("PRAGMA quick_check(20)")
            .map_err(|error| storage_error(&error))?;
        let messages = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| storage_error(&error))?;
        let mut sqlite_issue_count = 0;
        for message in messages {
            sqlite_issue_count +=
                usize::from(message.map_err(|error| storage_error(&error))? != "ok");
        }
        if sqlite_issue_count > 0 {
            return Err(AppError::validation(
                "DATABASE_QUICK_CHECK_FAILED",
                format!("SQLite quick_check 返回 {sqlite_issue_count} 条异常（最多报告 20 条）"),
            ));
        }
        let count = |sql| {
            tx.query_row(sql, [], |row| row.get::<_, u64>(0))
                .map_err(|error| storage_error(&error))
        };
        let foreign_key_violations = count("SELECT COUNT(*) FROM pragma_foreign_key_check")?;
        let search_mismatched_rows = if schema_version < 54 {
            count(
                "SELECT (
               SELECT COUNT(*) FROM search_message_rows map
               LEFT JOIN search_index idx ON idx.rowid = map.fts_rowid
               LEFT JOIN messages m ON m.id = map.message_id
               WHERE idx.message_id IS NOT map.message_id OR m.id IS NULL
             ) + (
               SELECT COUNT(*) FROM search_index idx
               LEFT JOIN search_message_rows map ON map.fts_rowid = idx.rowid
               WHERE map.fts_rowid IS NULL
             )",
            )?
        } else {
            count(
                "SELECT (
                   SELECT COUNT(*) FROM search_message_rows map
                   LEFT JOIN search_index_docsize idx ON idx.id=map.fts_rowid AND map.payload IS NOT NULL
                   LEFT JOIN search_index_legacy legacy ON legacy.rowid=map.fts_rowid AND map.payload IS NULL
                   LEFT JOIN messages m ON m.id=map.message_id
                   WHERE m.id IS NULL OR
                     CASE WHEN map.payload IS NULL THEN legacy.message_id IS NOT map.message_id ELSE idx.id IS NULL END
                 ) + (
                   SELECT COUNT(*) FROM search_index_docsize idx
                   LEFT JOIN search_message_rows map ON map.fts_rowid=idx.id
                   WHERE map.fts_rowid IS NULL OR
                     (map.payload IS NULL AND EXISTS(
                       SELECT 1 FROM search_index_legacy_docsize legacy WHERE legacy.id=idx.id
                     ))
                 ) + (
                   SELECT COUNT(*) FROM search_index_legacy legacy
                   LEFT JOIN search_message_rows map ON map.fts_rowid=legacy.rowid AND map.payload IS NULL
                   WHERE map.fts_rowid IS NULL
                 )",
            )?
        };
        let search_unindexed_messages = count(
            "SELECT COUNT(*) FROM messages m
             WHERE NOT EXISTS (SELECT 1 FROM search_message_rows map WHERE map.message_id = m.id)",
        )?;
        let references = self.all_blob_refs()?;
        drop(statement);
        tx.commit().map_err(|error| storage_error(&error))?;

        let files = scan_blob_files(blob_root, &references, scan_limit)?;
        Ok(StorageHealth {
            schema_version,
            supported_schema_version: SCHEMA_VERSION,
            foreign_key_violations,
            search_mismatched_rows,
            search_unindexed_messages,
            referenced_blobs: references.len(),
            missing_blobs: files.missing,
            orphan_blobs: files.orphans,
            unsafe_blob_paths: files.unsafe_paths,
            blob_bytes: files.bytes,
            blob_scan_complete: files.complete,
        })
    }
}

struct BlobInventory {
    missing: usize,
    orphans: usize,
    unsafe_paths: usize,
    bytes: u64,
    complete: bool,
}

fn scan_blob_files(root: &Path, references: &[String], limit: usize) -> AppResult<BlobInventory> {
    let mut missing = references
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let mut inventory = BlobInventory {
        missing: 0,
        orphans: 0,
        unsafe_paths: 0,
        bytes: 0,
        complete: true,
    };
    let mut dirs = vec![PathBuf::from(root)];
    let mut visited = 0;
    while let Some(dir) = dirs.pop() {
        match fs::symlink_metadata(&dir) {
            Ok(metadata) if !metadata.is_dir() || metadata.file_type().is_symlink() => {
                inventory.unsafe_paths += 1;
                continue;
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io_storage_error(&error)),
        }
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io_storage_error(&error)),
        };
        for item in entries {
            visited += 1;
            if visited > limit {
                inventory.complete = false;
                return Ok(inventory);
            }
            let item = item.map_err(|error| io_storage_error(&error))?;
            let path = item.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(io_storage_error(&error)),
            };
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                dirs.push(path);
            } else if metadata.is_file() {
                if path.extension().is_some_and(|extension| extension == "tmp") {
                    continue;
                }
                inventory.bytes = inventory.bytes.saturating_add(metadata.len());
                if let Ok(relative) = path.strip_prefix(root) {
                    let relative = relative.to_string_lossy().replace('\\', "/");
                    inventory.orphans += usize::from(!missing.remove(relative.as_str()));
                }
            } else {
                inventory.unsafe_paths += 1;
            }
        }
    }
    inventory.missing = missing.len();
    Ok(inventory)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_check_reports_references_without_mutating_fts_or_blobs() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("mailbox.sqlite");
        let blob_root = directory.path().join("blobs");
        fs::create_dir(&blob_root).unwrap();
        fs::write(blob_root.join("shared"), b"retained").unwrap();
        fs::write(blob_root.join("orphan"), b"unreferenced").unwrap();
        {
            let store = MailboxStore::open(&database).unwrap();
            store.conn.execute_batch(
                "INSERT INTO accounts (id, email, display_name, protocol, auth_type, status)
                 VALUES ('a', 'a@example.com', 'a', 'ImapSmtp', 'Password', 'active');
                 INSERT INTO folders (id, account_id, name, path) VALUES ('f', 'a', 'INBOX', 'INBOX');
                 INSERT INTO messages (id, account_id, folder_id, from_address, subject, snippet, body_ref) VALUES
                   ('one', 'a', 'f', 'a@example.com', '', '', 'shared'),
                   ('two', 'a', 'f', 'a@example.com', '', '', 'shared'),
                   ('three', 'a', 'f', 'a@example.com', '', '', 'missing');
                 INSERT INTO search_index (rowid, message_id, subject) VALUES (991, 'one', 'example');
                 INSERT INTO search_message_rows (fts_rowid, message_id) VALUES (991, 'two');"
            ).unwrap();
        }
        let store = MailboxStore::open_read_only(&database).unwrap();
        let report = store.storage_health(&blob_root, 100).unwrap();
        assert!(report.blob_scan_complete);
        assert_eq!(report.referenced_blobs, 2);
        assert_eq!(report.missing_blobs, 1);
        assert_eq!(report.orphan_blobs, 1);
        assert_eq!(report.search_mismatched_rows, 1);
        assert_eq!(report.search_unindexed_messages, 2);
        assert_eq!(fs::read(blob_root.join("orphan")).unwrap(), b"unreferenced");
        let partial = store.storage_health(&blob_root, 0).unwrap();
        assert!(!partial.blob_scan_complete);
    }
}
