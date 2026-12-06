use crate::*;
use std::collections::HashSet;

impl MailboxStore {
    /// 候选 ref 在 DB 中是否仍被任一消息 body 或附件引用。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn blob_ref_still_used(&self, blob_ref: &str) -> AppResult<bool> {
        if blob_ref.is_empty() {
            return Ok(false);
        }
        // 跳过非本地文件伪引用（EWS 等）
        if blob_ref.starts_with("ews:")
            || blob_ref.starts_with("ews-item:")
            || blob_ref.contains("://")
        {
            return Ok(true);
        }
        // EXISTS 探测走 idx_messages_body_ref / idx_attachments_blob_ref 索引。
        let body_hit: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE body_ref = ?1)",
                [blob_ref],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        if body_hit {
            return Ok(true);
        }
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM attachments WHERE blob_ref = ?1
                 UNION ALL SELECT 1 FROM compose_send_recovery WHERE snapshot_ref = ?1
                 UNION ALL SELECT 1 FROM crypto_keys WHERE public_material_ref = ?1 OR private_material_ref = ?1)",
                [blob_ref],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))
    }

    /// 从候选列表中筛出删除后可安全从磁盘移除的 ref（copy 共享 body 时不会误删）。
    ///
    /// 候选先去重并剔除远端伪引用，再按批（≤500，低于 `SQLite` 变量上限）做
    /// `NOT EXISTS` 索引探测；不再逐候选全表 COUNT。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn filter_orphaned_blob_refs(&self, candidates: &[String]) -> AppResult<Vec<String>> {
        const CHUNK: usize = 500;
        let mut unique: Vec<&str> = candidates
            .iter()
            .map(String::as_str)
            .filter(|blob_ref| {
                !blob_ref.is_empty()
                    && !blob_ref.starts_with("ews:")
                    && !blob_ref.starts_with("ews-item:")
                    && !blob_ref.contains("://")
            })
            .collect();
        unique.sort_unstable();
        unique.dedup();
        if unique.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for chunk in unique.chunks(CHUNK) {
            // 一次 IN 查询取回仍被引用的候选（走 body_ref/blob_ref 索引），
            // 候选与已用集合做差即得孤儿；避免逐候选全表 COUNT。
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(index, _)| format!("?{}", index + 1))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "
                SELECT body_ref AS ref FROM messages WHERE body_ref IN ({placeholders})
                UNION
                SELECT blob_ref AS ref FROM attachments WHERE blob_ref IN ({placeholders})
                UNION
                SELECT snapshot_ref AS ref FROM compose_send_recovery WHERE snapshot_ref IN ({placeholders})
                UNION
                SELECT public_material_ref AS ref FROM crypto_keys WHERE public_material_ref IN ({placeholders})
                UNION
                SELECT private_material_ref AS ref FROM crypto_keys WHERE private_material_ref IN ({placeholders})
                "
            );
            let mut statement = self
                .conn
                .prepare(&sql)
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map(params_from_iter(chunk.iter()), |row| {
                    row.get::<_, String>(0)
                })
                .map_err(|error| storage_error(&error))?;
            let mut used = HashSet::new();
            for row in rows {
                used.insert(row.map_err(|error| storage_error(&error))?);
            }
            out.extend(
                chunk
                    .iter()
                    .filter(|blob_ref| !used.contains(**blob_ref))
                    .map(|blob_ref| (*blob_ref).to_owned()),
            );
        }
        out.sort();
        Ok(out)
    }

    /// 枚举 DB 中全部本地 blob 引用（body + attachments），供 orphan GC。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn all_blob_refs(&self) -> AppResult<Vec<String>> {
        let mut refs = Vec::new();
        {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT body_ref FROM messages
                     WHERE body_ref IS NOT NULL AND body_ref != ''",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                let r = row.map_err(|error| storage_error(&error))?;
                if !r.starts_with("ews:") && !r.starts_with("ews-item:") && !r.contains("://") {
                    refs.push(r);
                }
            }
        }
        {
            let mut statement = self
                .conn
                .prepare("SELECT blob_ref FROM attachments WHERE blob_ref IS NOT NULL AND blob_ref != ''
                          UNION ALL SELECT snapshot_ref FROM compose_send_recovery WHERE snapshot_ref != ''
                          UNION ALL SELECT public_material_ref FROM crypto_keys WHERE public_material_ref != ''
                          UNION ALL SELECT private_material_ref FROM crypto_keys WHERE private_material_ref != ''")
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                let r = row.map_err(|error| storage_error(&error))?;
                if !r.starts_with("ews:") && !r.starts_with("ews-item:") && !r.contains("://") {
                    refs.push(r);
                }
            }
        }
        refs.sort();
        refs.dedup();
        Ok(refs)
    }
}
