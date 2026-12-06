use crate::*;

mod imap_publication;

// 短于维护任务的 60 秒最小逐出年龄。高频打开同一封邮件只落一次访问记录。
const BODY_CACHE_ACCESS_WINDOW_SECS: i64 = 20;

/// 一次只读查询得到的完整正文引用及其访问账目。
#[derive(Clone, Debug)]
pub struct CompleteBodyState {
    /// 当前邮件所属账户。
    pub account_id: mailbox_core::AccountId,
    /// 当前完整正文引用，轻正文不在此列返回。
    pub reference: Option<String>,
    /// 信封是否标记有附件。
    pub has_attachment: bool,
    /// 已确认的 Exchange 远端身份，与正文引用独立。
    pub ews_item_id: Option<String>,
    /// Exchange 缓存正文可用于替换空、旧占位或损坏的预览。
    pub ews_preview_needs_repair: bool,
    /// 原始预览含替换字符，可作为缺失正文时的编码损坏证据。
    pub ews_damaged_preview: Option<String>,
    access: Option<(u64, i64)>,
}

impl CompleteBodyState {
    /// 访问时间仍在合并窗口内，且未领先系统时钟。
    #[must_use]
    pub fn access_is_recent(accessed_at: i64, now: i64) -> bool {
        (now.saturating_sub(BODY_CACHE_ACCESS_WINDOW_SECS)..=now).contains(&accessed_at)
    }

    /// 缺少记录、大小变化或窗口已过时需要通知 writer。
    #[must_use]
    pub fn needs_access_record(&self, bytes: u64, now: i64) -> bool {
        !self.access.is_some_and(|(recorded_bytes, accessed_at)| {
            recorded_bytes == bytes && Self::access_is_recent(accessed_at, now)
        })
    }
}

/// 可重新下载的完整正文缓存候选。
#[derive(Debug, Clone)]
pub struct BodyCacheEntry {
    /// 本地邮件 ID。
    pub message_id: mailbox_core::MessageId,
    /// 本地 blob 引用。
    pub body_ref: String,
    /// 磁盘字节数。
    pub bytes: u64,
    /// 上次访问秒数，用于逐出前比较并交换。
    pub accessed_at: i64,
}

/// 正文缓存逐出扫描的进程内游标。
#[derive(Debug, Clone, Copy)]
pub struct BodyCacheCursor {
    accessed_at: i64,
    rowid: i64,
}

/// 有界逐出扫描的一页结果。
#[derive(Debug)]
pub struct BodyCachePage {
    /// 当前页内可重新下载的正文缓存。
    pub candidates: Vec<BodyCacheEntry>,
    /// 下一页位置，可在本页没有可逐出候选时仍有值。
    pub next: Option<BodyCacheCursor>,
}

impl MailboxStore {
    /// 从同一个只读快照读取邮件、完整正文引用及账目。
    ///
    /// # Errors
    /// 邮件不存在或读取、解码失败时返回存储错误。
    pub fn complete_body_state(&self, id: mailbox_core::MessageId) -> AppResult<CompleteBodyState> {
        self.conn
            .prepare_cached(
                "SELECT m.account_id, CASE WHEN m.body_partial=0 THEN m.body_ref END,
                        c.bytes, c.accessed_at, m.has_attachment, m.ews_item_id, m.snippet
                 FROM messages m LEFT JOIN body_cache_access c
                    ON c.message_id=m.id AND c.body_ref=m.body_ref AND m.body_partial=0
                 WHERE m.id=?1",
            )
            .map_err(|error| storage_error(&error))?
            .query_row([id.to_string()], |row| {
                let bytes: Option<i64> = row.get(2)?;
                let accessed_at: Option<i64> = row.get(3)?;
                let ews_item_id: Option<String> = row.get(5)?;
                let snippet: Option<String> =
                    ews_item_id.as_ref().map(|_| row.get(6)).transpose()?;
                let ews_preview_needs_repair = snippet.as_ref().is_some_and(|snippet| {
                    snippet.trim().is_empty() || mailbox_core::preview::damaged_preview(snippet)
                });
                Ok(CompleteBodyState {
                    account_id: parse_uuid_column(row, 0)?,
                    reference: row.get(1)?,
                    has_attachment: row.get(4)?,
                    ews_item_id,
                    ews_preview_needs_repair,
                    ews_damaged_preview: snippet.filter(|snippet| snippet.contains('\u{fffd}')),
                    access: bytes
                        .and_then(|value| u64::try_from(value).ok())
                        .zip(accessed_at),
                })
            })
            .map_err(|error| storage_error(&error))
    }

    /// 记录已读到的完整正文；仅当引用仍匹配时写入。
    pub fn touch_body_cache(
        &self,
        id: mailbox_core::MessageId,
        body_ref: &str,
        bytes: u64,
        now: i64,
    ) -> AppResult<()> {
        self.record_body_cache_access(id, body_ref, bytes, now, now)
    }

    /// 合并同一完整缓存的连续读取，仍立即记录引用或大小变化。
    pub fn note_cached_body_access(
        &self,
        id: mailbox_core::MessageId,
        body_ref: &str,
        bytes: u64,
        now: i64,
    ) -> AppResult<()> {
        self.record_body_cache_access(
            id,
            body_ref,
            bytes,
            now,
            now.saturating_sub(BODY_CACHE_ACCESS_WINDOW_SECS),
        )
    }

    fn record_body_cache_access(
        &self,
        id: mailbox_core::MessageId,
        body_ref: &str,
        bytes: u64,
        now: i64,
        oldest_recent: i64,
    ) -> AppResult<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO body_cache_access(message_id, body_ref, bytes, accessed_at)
                 SELECT id, body_ref, ?3, ?4 FROM messages WHERE id=?1 AND body_ref=?2 AND body_partial=0
                 ON CONFLICT(message_id) DO UPDATE SET body_ref=excluded.body_ref,bytes=excluded.bytes,accessed_at=excluded.accessed_at
                 WHERE body_cache_access.body_ref!=excluded.body_ref OR body_cache_access.bytes!=excluded.bytes
                    OR body_cache_access.accessed_at NOT BETWEEN ?5 AND excluded.accessed_at",
            )
            .map_err(|e| storage_error(&e))?
            .execute((id.to_string(), body_ref, i64::try_from(bytes).unwrap_or(i64::MAX), now, oldest_recent))
            .map_err(|e| storage_error(&e))?;
        Ok(())
    }

    /// 最旧的可安全重新下载缓存。
    pub fn body_cache_candidates(&self, limit: u32, before: i64) -> AppResult<Vec<BodyCacheEntry>> {
        let sql = format!(
            "SELECT c.message_id,c.body_ref,c.bytes,c.accessed_at FROM body_cache_access c
            JOIN messages m ON m.id=c.message_id JOIN folders f ON f.id=m.folder_id
            JOIN accounts a ON a.id=m.account_id WHERE {ELIGIBLE} AND c.accessed_at < ?1
            ORDER BY c.accessed_at,c.message_id LIMIT ?2"
        );
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| storage_error(&e))?;
        stmt.query_map((before, i64::from(limit.min(500))), body_cache_entry)
            .map_err(|e| storage_error(&e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| storage_error(&e))
    }

    /// 按最后访问时间有界扫描缓存，跳过不可逐出的记录但仍推进游标。
    ///
    /// `limit` 限制所检查的缓存行（最多 500），包含不可逐出的行。
    ///
    /// # Errors
    ///
    /// 查询或解析缓存记录失败时返回错误。
    pub fn scan_body_cache_candidates(
        &self,
        limit: u32,
        before: i64,
        after: Option<BodyCacheCursor>,
    ) -> AppResult<BodyCachePage> {
        let mut result = BodyCachePage {
            candidates: Vec::new(),
            next: None,
        };
        let limit = limit.min(500);
        if limit == 0 {
            return Ok(result);
        }
        let after = after.unwrap_or(BodyCacheCursor {
            accessed_at: i64::MIN,
            rowid: i64::MIN,
        });
        // LRU 索引的隐式第二列是 rowid。拆出同秒分支，避免复合条件只下推时间，
        // 深页每次再遍历同一批旧行。先限定扫描条数，再检查可逐出条件。
        let sql = format!(
            "WITH same_second AS MATERIALIZED (
                SELECT rowid AS cache_rowid,message_id,body_ref,bytes,accessed_at
                FROM body_cache_access WHERE accessed_at=?2 AND accessed_at<?1 AND rowid>?3
                ORDER BY rowid LIMIT ?4
            ), later AS MATERIALIZED (
                SELECT rowid AS cache_rowid,message_id,body_ref,bytes,accessed_at
                FROM body_cache_access WHERE accessed_at>?2 AND accessed_at<?1
                ORDER BY accessed_at,rowid LIMIT (SELECT ?4-COUNT(*) FROM same_second)
            ), page AS (SELECT * FROM same_second UNION ALL SELECT * FROM later)
            SELECT c.message_id,c.body_ref,c.bytes,c.accessed_at,c.cache_rowid,
                CASE WHEN {ELIGIBLE} THEN 1 ELSE 0 END
            FROM page c LEFT JOIN messages m ON m.id=c.message_id
            LEFT JOIN folders f ON f.id=m.folder_id LEFT JOIN accounts a ON a.id=m.account_id
            ORDER BY c.accessed_at,c.cache_rowid"
        );
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map((before, after.accessed_at, after.rowid, limit), |row| {
                let cursor = BodyCacheCursor {
                    accessed_at: row.get(3)?,
                    rowid: row.get(4)?,
                };
                let entry = row
                    .get::<_, bool>(5)?
                    .then(|| body_cache_entry(row))
                    .transpose()?;
                Ok((cursor, entry))
            })
            .map_err(|error| storage_error(&error))?;
        for (index, row) in rows.enumerate() {
            let (cursor, entry) = row.map_err(|error| storage_error(&error))?;
            result.candidates.extend(entry);
            if index + 1 == limit as usize {
                result.next = Some(cursor);
            }
        }
        Ok(result)
    }

    /// 当前完整正文缓存磁盘预算（共享引用只计一次，未知大小由维护逐步发现）。
    pub fn body_cache_bytes(&self) -> AppResult<u64> {
        self.conn
            .prepare_cached(
                "SELECT COALESCE(SUM(bytes),0) FROM (
                SELECT MAX(c.bytes) bytes FROM body_cache_access c JOIN messages m ON m.id=c.message_id
                WHERE m.body_ref=c.body_ref AND m.body_partial=0 GROUP BY c.body_ref)",
            )
            .map_err(|e| storage_error(&e))?
            .query_row([], |r| r.get(0))
            .map_err(|e| storage_error(&e))
    }

    /// 超出配额的完整正文缓存用量。缓存记录的简单总和能快速确认未超额，
    /// 超额时再精确去除共享引用与过期记录。
    ///
    /// # Errors
    ///
    /// 用量读取或计算失败时返回错误。
    pub fn body_cache_excess_bytes(&self, quota: u64) -> AppResult<u64> {
        let upper_bound: u64 = self
            .conn
            .prepare_cached("SELECT COALESCE(SUM(bytes),0) FROM body_cache_access")
            .map_err(|error| storage_error(&error))?
            .query_row([], |row| row.get(0))
            .map_err(|error| storage_error(&error))?;
        if upper_bound <= quota {
            return Ok(0);
        }
        Ok(self.body_cache_bytes()?.saturating_sub(quota))
    }

    /// 清除仍符合安全条件且未被重新访问的引用，保留信封、UID 和全文索引。
    pub fn evict_body_cache(&self, entry: &BodyCacheEntry) -> AppResult<Vec<String>> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| storage_error(&e))?;
        let sql = format!(
            "UPDATE messages SET body_ref=NULL WHERE id IN (
            SELECT m.id FROM messages m JOIN body_cache_access c ON c.message_id=m.id
            JOIN folders f ON f.id=m.folder_id JOIN accounts a ON a.id=m.account_id
            WHERE {ELIGIBLE} AND c.message_id=?1 AND c.body_ref=?2 AND c.accessed_at=?3)"
        );
        let changed = tx
            .prepare_cached(&sql)
            .map_err(|e| storage_error(&e))?
            .execute((
                entry.message_id.to_string(),
                &entry.body_ref,
                entry.accessed_at,
            ))
            .map_err(|e| storage_error(&e))?;
        if changed > 0 {
            tx.prepare_cached("DELETE FROM body_cache_access WHERE message_id=?1")
                .map_err(|e| storage_error(&e))?
                .execute([entry.message_id.to_string()])
                .map_err(|e| storage_error(&e))?;
        }
        tx.commit().map_err(|e| storage_error(&e))?;
        if changed == 0 {
            return Ok(Vec::new());
        }
        self.filter_orphaned_blob_refs(std::slice::from_ref(&entry.body_ref))
    }

    /// 维护扫描发现历史完整正文大小；不覆盖读取路径记录的访问时间。
    pub fn discover_body_cache_file(
        &self,
        body_ref: &str,
        bytes: u64,
        modified: i64,
    ) -> AppResult<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO body_cache_access(message_id,body_ref,bytes,accessed_at)
                SELECT id,body_ref,?2,?3 FROM messages WHERE body_ref=?1 AND body_partial=0
                ON CONFLICT(message_id) DO UPDATE SET bytes=excluded.bytes",
            )
            .map_err(|e| storage_error(&e))?
            .execute((body_ref, i64::try_from(bytes).unwrap_or(i64::MAX), modified))
            .map_err(|e| storage_error(&e))?;
        Ok(())
    }
}

fn body_cache_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<BodyCacheEntry> {
    Ok(BodyCacheEntry {
        message_id: parse_uuid_column(row, 0)?,
        body_ref: row.get(1)?,
        bytes: row.get(2)?,
        accessed_at: row.get(3)?,
    })
}

// 缺少有效同文件夹 UID、非活动账户、本地唯一副本、用户保留及邮件级待回放/定时发送全部 fail-closed。
const ELIGIBLE: &str = "m.body_ref=c.body_ref AND m.body_partial=0 AND m.pinned=0
    AND a.protocol='ImapSmtp' AND a.status='active'
    AND EXISTS(SELECT 1 FROM account_server_configs sc WHERE sc.account_id=m.account_id
        AND sc.incoming_host!='' AND sc.incoming_port>0)
    AND (f.special_use IS NULL OR f.special_use IN ('inbox','archive','junk','trash'))
    AND EXISTS(SELECT 1 FROM imap_message_uids u WHERE u.message_id=m.id
        AND u.account_id=m.account_id AND u.folder_id=m.folder_id AND u.uid>0
        AND u.uid_validity=f.uid_validity AND f.uid_validity>0)
    AND NOT EXISTS(SELECT 1 FROM message_ai_summaries s WHERE s.message_id=m.id
        AND (s.reviewed!=0 OR s.importance_adjust>0))
    AND NOT EXISTS(SELECT 1 FROM outbox_operations o
        WHERE o.account_id=m.account_id
          AND o.status NOT IN ('done','failed_reconciliation')
          AND (
              (json_valid(o.payload_json) AND (
                  json_extract(o.payload_json,'$.message_id')=m.id
                  OR json_extract(o.payload_json,'$.source_message_id')=m.id
                  OR json_extract(o.payload_json,'$.new_message_id')=m.id
                  OR json_extract(o.payload_json,'$.draft_message_id')=m.id
              ))
              OR (NOT json_valid(o.payload_json) AND o.payload_json LIKE '%' || m.id || '%')
          ))
    AND NOT EXISTS(SELECT 1 FROM scheduled_sends ss
        WHERE ss.draft_message_id=m.id AND ss.status IN ('pending','sending'))";

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn seed() -> (MailboxStore, Uuid) {
        seed_store(MailboxStore::open(":memory:").unwrap(), "a", "f")
    }

    fn seed_store(store: MailboxStore, account: &str, folder: &str) -> (MailboxStore, Uuid) {
        let id = Uuid::new_v4();
        store.conn.execute_batch(&format!("INSERT INTO accounts(id,email,display_name,protocol,auth_type,status) VALUES('{account}','a@b','a','ImapSmtp','Password','active');
            INSERT INTO account_server_configs(account_id,source,domain,incoming_host,incoming_port,incoming_security,outgoing_host,outgoing_port,outgoing_security,auth_hint)
                VALUES('{account}','manual','b','imap.b',993,'tls','smtp.b',465,'tls','password');
            INSERT INTO folders(id,account_id,name,path,subscribed,uid_validity) VALUES('{folder}','{account}','Inbox','INBOX',1,7);
            INSERT INTO messages(id,account_id,folder_id,from_address,subject,snippet,body_ref) VALUES('{id}','{account}','{folder}','a@b','subject','snippet','messages/body.eml');
            INSERT INTO imap_message_uids(account_id,folder_id,message_id,uid_validity,uid) VALUES('{account}','{folder}','{id}',7,1);")).unwrap();
        (store, id)
    }

    fn seed_reopenable(store: MailboxStore) -> (MailboxStore, Uuid) {
        seed_store(
            store,
            &Uuid::new_v4().to_string(),
            &Uuid::new_v4().to_string(),
        )
    }

    #[test]
    fn imap_full_body_publication_keeps_cache_when_another_connection_remaps_uid() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mailbox.sqlite");
        let (store, id) = seed_reopenable(MailboxStore::open(&path).unwrap());
        let original_ref = "messages/body.eml";
        let fetched_as = store.imap_uid_by_message_id(id).unwrap().unwrap();
        store.touch_body_cache(id, original_ref, 17, 1).unwrap();
        let concurrent = MailboxStore::open(path).unwrap();
        concurrent
            .conn
            .execute(
                "UPDATE imap_message_uids SET uid_validity=8 WHERE message_id=?1",
                [id.to_string()],
            )
            .unwrap();

        assert!(
            !store
                .publish_imap_full_message_body(&fetched_as, "messages/stale.eml", 99, 2)
                .unwrap()
        );
        assert_eq!(
            store.message_body_ref(id).unwrap().as_deref(),
            Some(original_ref)
        );
        assert_eq!(store.body_cache_bytes().unwrap(), 17);

        let current = store.imap_uid_by_message_id(id).unwrap().unwrap();
        assert!(
            store
                .publish_imap_full_message_body(&current, "messages/new.eml", 23, 3)
                .unwrap()
        );
        assert_eq!(
            store.message_body_ref_state(id).unwrap(),
            Some(("messages/new.eml".to_owned(), false))
        );
        assert_eq!(store.body_cache_bytes().unwrap(), 23);
        store
            .conn
            .execute_batch(
                "CREATE TEMP TRIGGER reject_cache_publication BEFORE UPDATE ON body_cache_access
            BEGIN SELECT RAISE(ABORT,'fixture rejected cache accounting'); END;",
            )
            .unwrap();
        assert!(
            store
                .publish_imap_full_message_body(&current, "messages/failed.eml", 31, 4)
                .is_err()
        );
        assert_eq!(
            store.message_body_ref(id).unwrap().as_deref(),
            Some("messages/new.eml")
        );
        assert_eq!(store.body_cache_bytes().unwrap(), 23);
    }

    #[test]
    fn complete_redownloadable_cache_is_candidate_but_pinned_is_not() {
        let (store, id) = seed();
        store
            .touch_body_cache(id, "messages/body.eml", 1024, 1)
            .unwrap();
        assert_eq!(store.body_cache_candidates(10, 100).unwrap().len(), 1);
        store
            .conn
            .execute("UPDATE messages SET pinned=1", [])
            .unwrap();
        assert!(store.body_cache_candidates(10, 100).unwrap().is_empty());
    }

    #[test]
    fn cache_scan_advances_over_protected_rows_and_breaks_same_second_ties() {
        let (store, first) = seed();
        let second = Uuid::new_v4();
        let third = Uuid::new_v4();
        let young = Uuid::new_v4();
        store
            .conn
            .execute(
                "UPDATE messages SET pinned=1 WHERE id=?1",
                [first.to_string()],
            )
            .unwrap();
        store
            .touch_body_cache(first, "messages/body.eml", 1024, 1)
            .unwrap();
        for (index, id, accessed_at) in [(2, second, 1), (3, third, 1), (4, young, 100)] {
            let reference = format!("message-{index}.eml");
            store.conn.execute("INSERT INTO messages(id,account_id,folder_id,from_address,subject,snippet,body_ref)
                VALUES(?1,'a','f','a@b','s','s',?2)", (id.to_string(), &reference)).unwrap();
            store.conn.execute("INSERT INTO imap_message_uids(account_id,folder_id,message_id,uid_validity,uid)
                VALUES('a','f',?1,7,?2)", (id.to_string(), index)).unwrap();
            store
                .touch_body_cache(id, &reference, 1024, accessed_at)
                .unwrap();
        }

        let protected = store.scan_body_cache_candidates(1, 100, None).unwrap();
        assert!(protected.candidates.is_empty());
        assert!(protected.next.is_some());
        let page = store
            .scan_body_cache_candidates(3, 100, protected.next)
            .unwrap();
        assert_eq!(
            page.candidates
                .iter()
                .map(|entry| entry.message_id)
                .collect::<Vec<_>>(),
            [second, third]
        );
        assert!(page.next.is_none());
    }

    #[test]
    fn body_cache_usage_counts_shared_reference_once_and_ignores_stale_metadata() {
        let (store, first) = seed();
        let copy = Uuid::new_v4();
        let reference = "messages/body.eml";
        store.conn.execute("INSERT INTO messages(id,account_id,folder_id,from_address,subject,snippet,body_ref)
            SELECT ?1,account_id,folder_id,from_address,subject,snippet,body_ref FROM messages WHERE id=?2",
            (copy.to_string(), first.to_string())).unwrap();
        store.touch_body_cache(first, reference, 500, 1).unwrap();
        store.touch_body_cache(copy, reference, 1024, 1).unwrap();
        assert_eq!(store.body_cache_bytes().unwrap(), 1024);
        assert_eq!(store.body_cache_excess_bytes(900).unwrap(), 124);
        assert_eq!(store.body_cache_excess_bytes(1200).unwrap(), 0);
        assert_eq!(store.body_cache_excess_bytes(2000).unwrap(), 0);
        store
            .conn
            .execute(
                "UPDATE messages SET body_partial=1 WHERE id=?1",
                [copy.to_string()],
            )
            .unwrap();
        assert_eq!(store.body_cache_bytes().unwrap(), 500);
    }

    #[test]
    fn paged_eviction_rejects_a_candidate_accessed_by_another_connection() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mailbox.sqlite");
        let (store, id) = seed_reopenable(MailboxStore::open(&path).unwrap());
        let reference = "messages/body.eml";
        store.touch_body_cache(id, reference, 1024, 1).unwrap();
        let page = store.scan_body_cache_candidates(1, 100, None).unwrap();
        let candidate = &page.candidates[0];

        let foreground = MailboxStore::open(path).unwrap();
        foreground
            .touch_body_cache(id, reference, 1024, 200)
            .unwrap();
        assert!(store.evict_body_cache(candidate).unwrap().is_empty());
        assert_eq!(
            store.message_body_ref(id).unwrap().as_deref(),
            Some(reference)
        );
        assert!(
            store
                .scan_body_cache_candidates(1, 100, None)
                .unwrap()
                .candidates
                .is_empty()
        );
    }

    #[test]
    fn nearby_body_accesses_preserve_eviction_age_without_repeating_writes() {
        let (store, id) = seed();
        let body = "messages/body.eml";
        store.touch_body_cache(id, body, 1024, 100).unwrap();
        store.note_cached_body_access(id, body, 1024, 119).unwrap();
        let candidate = store.body_cache_candidates(1, 200).unwrap().remove(0);
        assert_eq!(candidate.accessed_at, 100);

        store.note_cached_body_access(id, body, 1024, 121).unwrap();
        assert!(store.evict_body_cache(&candidate).unwrap().is_empty());
        assert_eq!(
            store.body_cache_candidates(1, 200).unwrap()[0].accessed_at,
            121
        );
    }

    #[test]
    fn complete_body_read_snapshot_filters_access_by_reference_and_current_size() {
        let (store, id) = seed_reopenable(MailboxStore::open(":memory:").unwrap());
        let original = "messages/body.eml";
        store.touch_body_cache(id, original, 1024, 100).unwrap();
        let state = store.complete_body_state(id).unwrap();
        assert_eq!(state.reference.as_deref(), Some(original));
        assert!(!state.needs_access_record(1024, 120));
        assert!(state.needs_access_record(1024, 121));
        assert!(state.needs_access_record(1024, 99));
        assert!(state.needs_access_record(1023, 119));

        let other = "messages/changed.eml";
        store
            .set_message_body_ref_partial(id, other, false)
            .unwrap();
        let changed = store.complete_body_state(id).unwrap();
        assert_eq!(changed.reference.as_deref(), Some(other));
        assert!(changed.needs_access_record(1024, 119));
        store.set_message_body_ref_partial(id, other, true).unwrap();
        assert!(store.complete_body_state(id).unwrap().reference.is_none());
    }

    #[test]
    fn eviction_rechecks_keep_uid_outbox_and_access_before_clearing() {
        let (store, id) = seed();
        store
            .touch_body_cache(id, "messages/body.eml", 1024, 1)
            .unwrap();
        let candidate = store.body_cache_candidates(10, 100).unwrap().remove(0);
        for mutation in [
            "UPDATE folders SET special_use='drafts'".to_owned(),
            "UPDATE accounts SET protocol='Pop3Smtp'".to_owned(),
            "UPDATE accounts SET status='needs_auth'".to_owned(),
            "DELETE FROM account_server_configs".to_owned(),
            "UPDATE imap_message_uids SET uid_validity=8".to_owned(),
            "UPDATE messages SET body_partial=1".to_owned(),
            "INSERT INTO message_ai_summaries(message_id,status,importance_adjust,reviewed,updated_at_epoch) SELECT id,'completed',1,1,0 FROM messages".to_owned(),
        ] {
            let (s, _) = seed();
            s.touch_body_cache(candidate.message_id, "messages/body.eml", 1024, 1)
                .ok();
            let (s2, id2) = seed();
            s2.touch_body_cache(id2, "messages/body.eml", 1024, 1).unwrap();
            let cand2 = s2.body_cache_candidates(10, 100).unwrap().remove(0);
            s2.conn.execute_batch(&mutation).unwrap();
            assert!(s2.body_cache_candidates(10, 100).unwrap().is_empty(), "{mutation}");
            assert!(s2.evict_body_cache(&cand2).unwrap().is_empty(), "{mutation}");
        }
        // 同邮件 outbox 保护该邮件但不冻结同账户其它邮件
        let (s3, id3) = seed();
        let other = Uuid::new_v4();
        s3.conn.execute_batch(&format!(
            "INSERT INTO messages(id,account_id,folder_id,from_address,subject,snippet,body_ref) VALUES('{other}','a','f','a@b','s2','sn2','messages/other.eml');
             INSERT INTO imap_message_uids(account_id,folder_id,message_id,uid_validity,uid) VALUES('a','f','{other}',7,2);
             INSERT INTO outbox_operations(id,account_id,op_kind,payload_json,status,retry_count) VALUES('o','a','set_flags','{{\"message_id\":\"{id3}\"}}','running',0);"
        )).unwrap();
        s3.touch_body_cache(id3, "messages/body.eml", 1024, 1)
            .unwrap();
        s3.touch_body_cache(other, "messages/other.eml", 1024, 1)
            .unwrap();
        let cands = s3.body_cache_candidates(10, 100).unwrap();
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].message_id, other);

        // scheduled_sends 关联邮件同样受保护
        s3.conn.execute(
            "INSERT INTO scheduled_sends(id,account_id,draft_message_id,scheduled_at_epoch_secs,status) VALUES('ss1','a',?1,9999,'pending')",
            [other.to_string()],
        ).unwrap();
        assert!(s3.body_cache_candidates(10, 100).unwrap().is_empty());

        store
            .touch_body_cache(id, "messages/body.eml", 1024, 2)
            .unwrap();
        assert!(store.evict_body_cache(&candidate).unwrap().is_empty());
        let fresh = store.body_cache_candidates(10, 100).unwrap().remove(0);
        assert_eq!(
            store.evict_body_cache(&fresh).unwrap(),
            vec!["messages/body.eml"]
        );
        assert!(store.message_body_ref(id).unwrap().is_none());
    }

    #[test]
    fn eviction_preserves_shared_copy_and_full_text_index() {
        let (store, id) = seed();
        store
            .index_message_content(id, "sender", "", "subject", "retained searchable body", "")
            .unwrap();
        let copy = Uuid::new_v4();
        store.conn.execute("INSERT INTO messages(id,account_id,folder_id,from_address,subject,snippet,body_ref,pinned)
            SELECT ?1,account_id,folder_id,from_address,subject,snippet,body_ref,1 FROM messages WHERE id=?2",
            (copy.to_string(),id.to_string())).unwrap();
        store
            .touch_body_cache(id, "messages/body.eml", 1024, 1)
            .unwrap();
        let entry = store.body_cache_candidates(1, 100).unwrap().remove(0);
        assert!(store.evict_body_cache(&entry).unwrap().is_empty());
        assert_eq!(
            store.message_body_ref(copy).unwrap().as_deref(),
            Some("messages/body.eml")
        );
        assert_eq!(store.search_messages("searchable").unwrap(), vec![id]);
    }

    #[test]
    fn indexed_fts_replacement_and_message_cascade_leave_no_stale_rows() {
        let (store, id) = seed();
        store
            .index_message_content(id, "sender", "", "subject", "obsoleteword", "")
            .unwrap();
        store
            .index_message_content(id, "sender", "", "subject", "replacementword", "")
            .unwrap();
        assert!(store.search_messages("obsoleteword").unwrap().is_empty());
        assert_eq!(store.search_messages("replacementword").unwrap(), vec![id]);
        assert_eq!(
            store
                .conn
                .query_row("SELECT COUNT(*) FROM search_message_rows", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        // 文件夹/账户级联也必须清除 FTS，而非只覆盖显式删邮件路径。
        store.conn.execute("DELETE FROM folders", []).unwrap();
        assert_eq!(
            store
                .conn
                .query_row("SELECT COUNT(*) FROM search_index", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            store
                .conn
                .query_row("SELECT COUNT(*) FROM search_message_rows", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}
