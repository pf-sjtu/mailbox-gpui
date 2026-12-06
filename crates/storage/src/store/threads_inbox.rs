use crate::*;

impl MailboxStore {
    /// 近 N 天信封（可限账户），用于退订扫描候选；不读 blob。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn list_recent_envelopes_for_accounts(
        &self,
        account_ids: &[mailbox_core::AccountId],
        since_epoch: i64,
        limit: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        if account_ids.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let placeholders = account_ids
            .iter()
            .enumerate()
            .map(|(i, _)| format!("?{}", i + 1))
            .collect::<Vec<_>>()
            .join(", ");
        let since_idx = account_ids.len() + 1;
        let limit_idx = account_ids.len() + 2;
        let sql = format!(
            "SELECT id, account_id, folder_id, from_display_name, from_address, subject, snippet, seen, flagged, pinned, has_attachment, date_epoch FROM messages WHERE account_id IN ({placeholders}) AND COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER)) >= ?{since_idx} ORDER BY COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER)) DESC LIMIT ?{limit_idx}"
        );
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let mut params: Vec<Box<dyn rusqlite::types::ToSql>> = account_ids
            .iter()
            .map(|id| Box::new(id.to_string()) as Box<dyn rusqlite::types::ToSql>)
            .collect();
        params.push(Box::new(since_epoch));
        params.push(Box::new(i64::from(limit)));
        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().map(std::convert::AsRef::as_ref).collect();
        let rows = statement
            .query_map(param_refs.as_slice(), message_envelope_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 按文件夹入口分页列出会话摘要，摘要跨同账户文件夹聚合。
    ///
    /// # Errors
    ///
    /// 当文件夹不存在、分页参数非法或查询失败时返回错误。
    pub fn list_thread_summaries_by_folder(
        &self,
        folder_id: mailbox_core::FolderId,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<ThreadSummary>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let account_id = self.folder_account_id(folder_id)?;
        // 第一步：分页 thread_id 与聚合同一条 GROUP BY 查询，避免每线程多次往返。
        let mut statement = self
            .conn
            .prepare_cached("SELECT thread_id, COUNT(*) AS message_count, SUM(CASE WHEN seen = 0 THEN 1 ELSE 0 END) AS unread_count, MAX(has_attachment) AS has_attachment, MAX(pinned) AS pinned FROM messages WHERE account_id = ?1 AND thread_id IN (SELECT DISTINCT thread_id FROM messages WHERE folder_id = ?2 AND thread_id IS NOT NULL) GROUP BY thread_id ORDER BY pinned DESC, MAX(COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER))) DESC, thread_id DESC LIMIT ?3 OFFSET ?4")
            .map_err(|error| storage_error(&error))?;
        let aggregates = statement
            .query_map(
                (
                    account_id.to_string(),
                    folder_id.to_string(),
                    i64::from(limit),
                    i64::from(offset),
                ),
                |row| {
                    Ok((
                        parse_uuid_column(row, 0)?,
                        row.get::<_, u32>(1)?,
                        row.get::<_, u32>(2)?,
                        row.get::<_, i64>(3)? != 0,
                        row.get::<_, i64>(4)? != 0,
                    ))
                },
            )
            .map_err(|error| storage_error(&error))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))?;
        if aggregates.is_empty() {
            return Ok(Vec::new());
        }
        // 第二步：窗口函数一次取回当前页全部线程的最新信封（按有效邮件日期与 rowid）。
        let thread_ids = aggregates
            .iter()
            .map(|(thread_id, ..)| *thread_id)
            .collect::<Vec<_>>();
        let mut latest_by_thread = self.latest_envelopes_by_threads(account_id, &thread_ids)?;
        aggregates
            .into_iter()
            .map(
                |(thread_id, message_count, unread_count, has_attachment, pinned)| {
                    let latest =
                        latest_by_thread
                            .remove(&thread_id)
                            .ok_or_else(|| AppError::Storage {
                                code: "THREAD_LATEST_MISSING".to_owned(),
                                message: format!("thread {thread_id} missing latest message"),
                                retryable: false,
                            })?;
                    Ok(ThreadSummary {
                        thread_id,
                        account_id,
                        subject: normalize_thread_subject(&latest.subject),
                        message_count,
                        latest_message_id: latest.message_id,
                        latest_folder_id: latest.folder_id,
                        latest_snippet: latest.snippet,
                        unread_count,
                        has_attachment,
                        pinned,
                    })
                },
            )
            .collect()
    }

    /// 一次查询取回给定线程集合各自的最新信封（窗口函数 `ROW_NUMBER`）。
    pub(crate) fn latest_envelopes_by_threads(
        &self,
        account_id: mailbox_core::AccountId,
        thread_ids: &[mailbox_core::ThreadId],
    ) -> AppResult<HashMap<mailbox_core::ThreadId, ThreadLatestEnvelope>> {
        let placeholders = thread_ids
            .iter()
            .enumerate()
            .map(|(index, _)| format!("?{}", index + 2))
            .collect::<Vec<_>>()
            .join(", ");
        let latest_sql = format!(
            "SELECT thread_id, id, folder_id, subject, snippet FROM (SELECT thread_id, id, folder_id, subject, snippet, ROW_NUMBER() OVER (PARTITION BY thread_id ORDER BY COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER)) DESC, rowid DESC) AS rn FROM messages WHERE account_id = ?1 AND thread_id IN ({placeholders})) WHERE rn = 1"
        );
        let mut latest_statement = self
            .conn
            .prepare_cached(&latest_sql)
            .map_err(|error| storage_error(&error))?;
        let mut params: Vec<Box<dyn rusqlite::types::ToSql>> =
            vec![Box::new(account_id.to_string())];
        params.extend(
            thread_ids
                .iter()
                .map(|thread_id| Box::new(thread_id.to_string()) as _),
        );
        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().map(std::convert::AsRef::as_ref).collect();
        let latest_rows = latest_statement
            .query_map(param_refs.as_slice(), |row| {
                Ok((
                    parse_uuid_column(row, 0)?,
                    ThreadLatestEnvelope {
                        message_id: parse_uuid_column(row, 1)?,
                        folder_id: parse_uuid_column(row, 2)?,
                        subject: row.get::<_, String>(3)?,
                        snippet: row.get::<_, String>(4)?,
                    },
                ))
            })
            .map_err(|error| storage_error(&error))?;
        let mut latest_by_thread = HashMap::new();
        for row in latest_rows {
            let (thread_id, latest) = row.map_err(|error| storage_error(&error))?;
            latest_by_thread.insert(thread_id, latest);
        }
        Ok(latest_by_thread)
    }

    /// 分页列出某会话内全部邮件，按时间正序返回。
    ///
    /// # Errors
    ///
    /// 当分页参数非法或查询失败时返回错误。
    pub fn list_thread_messages(
        &self,
        thread_id: mailbox_core::ThreadId,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut statement = self
            .conn
            .prepare("SELECT id, account_id, folder_id, from_display_name, from_address, subject, snippet, seen, flagged, pinned, has_attachment, date_epoch FROM messages WHERE thread_id = ?1 ORDER BY COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER)), rowid LIMIT ?2 OFFSET ?3")
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (thread_id.to_string(), i64::from(limit), i64::from(offset)),
                message_envelope_from_row,
            )
            .map_err(|error| storage_error(&error))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }
}

/// 归一化单条 RFC Message-ID 为 `<id>` 形式。
pub(crate) fn normalize_rfc_id_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let (Some(start), Some(end)) = (trimmed.find('<'), trimmed.rfind('>'))
        && start < end
    {
        let inner = trimmed[start + 1..end].trim();
        return (!inner.is_empty()).then(|| format!("<{inner}>"));
    }
    let clean = trimmed.trim_matches(['<', '>', ',']).trim();
    (!clean.is_empty() && clean.contains('@')).then(|| format!("<{clean}>"))
}

fn push_unique_id(out: &mut Vec<String>, tok: String) {
    if !out.iter().any(|e| e.eq_ignore_ascii_case(&tok)) {
        out.push(tok);
    }
}

/// 从 `In-Reply-To` / `References` 字符串提取有序去重的 `<msg-id>` 列表。
pub(crate) fn parse_rfc_id_list(raw: Option<&str>) -> Vec<String> {
    let Some(text) = raw else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else { break };
        if let Some(tok) = normalize_rfc_id_token(&rest[open..=open + 1 + close]) {
            push_unique_id(&mut out, tok);
        }
        rest = &after[close + 1..];
    }
    if out.is_empty() {
        for part in text.split(|c: char| c.is_whitespace() || c == ',') {
            if let Some(tok) = normalize_rfc_id_token(part) {
                push_unique_id(&mut out, tok);
            }
        }
    }
    out
}

pub(crate) fn build_references_storage(
    in_reply_to: Option<&str>,
    references_ids: Option<&str>,
) -> (Option<String>, Option<String>, Vec<String>) {
    let reply_list = parse_rfc_id_list(in_reply_to);
    let mut all_refs = parse_rfc_id_list(references_ids);
    for tok in &reply_list {
        if !all_refs.iter().any(|e| e.eq_ignore_ascii_case(tok)) {
            all_refs.push(tok.clone());
        }
    }
    let norm_reply = reply_list.into_iter().next();
    let norm_refs = (!all_refs.is_empty()).then(|| all_refs.join(" "));
    (norm_reply, norm_refs, all_refs)
}

type ThreadResolution = (
    mailbox_core::ThreadId,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn query_thread_id(
    tx: &rusqlite::Transaction<'_>,
    sql: &str,
    acct: &str,
    arg: &str,
) -> AppResult<Option<mailbox_core::ThreadId>> {
    tx.prepare_cached(sql)
        .map_err(|e| storage_error(&e))?
        .query_row((acct, arg), |r| parse_uuid_column(r, 0))
        .optional()
        .map_err(|e| storage_error(&e))
}

const THREAD_BY_RFC_ID_SQL: &str = "SELECT thread_id FROM messages
    WHERE account_id = ?1 AND rfc_message_id IS NOT NULL
      AND LOWER(rfc_message_id) = LOWER(?2) AND thread_id IS NOT NULL
    ORDER BY rowid ASC LIMIT 1";

const THREAD_BY_SUBJECT_SQL: &str = "SELECT thread_id FROM messages
    WHERE account_id=?1 AND thread_id IS NOT NULL AND rfc_message_id IS NULL
      AND LOWER(from_address)=LOWER(?3) AND thread_subject=?2
    ORDER BY rowid ASC LIMIT 1";

pub(super) fn thread_subject_key(subject: &str) -> Option<String> {
    let subject = normalize_thread_subject(subject);
    (subject != "(no subject)").then(|| subject.to_ascii_lowercase())
}

pub(super) fn backfill_thread_subjects(conn: &rusqlite::Connection) -> AppResult<()> {
    let mut select = conn
        .prepare("SELECT rowid, subject FROM messages WHERE rowid > ?1 ORDER BY rowid LIMIT 1000")
        .map_err(|error| storage_error(&error))?;
    let mut update = conn
        .prepare("UPDATE messages SET thread_subject = ?2 WHERE rowid = ?1")
        .map_err(|error| storage_error(&error))?;
    let mut cursor = i64::MIN;
    loop {
        let rows = select
            .query_map([cursor], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| storage_error(&error))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))?;
        if rows.is_empty() {
            return Ok(());
        }
        for (rowid, subject) in rows {
            cursor = rowid;
            if let Some(key) = thread_subject_key(&subject) {
                update
                    .execute((rowid, key))
                    .map_err(|error| storage_error(&error))?;
            }
        }
    }
}

#[test]
fn subject_fallback_uses_exact_thread_key_index() {
    let store = MailboxStore::open(":memory:").expect("store");
    let plan: String = store
        .conn
        .query_row(
            &format!("EXPLAIN QUERY PLAN {THREAD_BY_SUBJECT_SQL}"),
            ("account", "subject", "sender@example.test"),
            |row| row.get(3),
        )
        .expect("query plan");
    assert!(plan.contains("idx_messages_thread_subject"), "{plan}");
    assert!(plan.contains("thread_subject=?"), "{plan}");
}

#[test]
fn thread_rfc_equal_lookup_uses_expression_index() {
    let store = MailboxStore::open(":memory:").expect("store");
    let plan: String = store
        .conn
        .query_row(
            &format!("EXPLAIN QUERY PLAN {THREAD_BY_RFC_ID_SQL}"),
            ("account", "missing@example.test"),
            |row| row.get(3),
        )
        .expect("query plan");
    assert!(plan.contains("idx_messages_rfc_thread_nocase"), "{plan}");
    assert!(plan.contains("<expr>=?"), "{plan}");
}

/// 在事务内按 RFC `In-Reply-To`/`References` 跨文件夹解析并合并 `thread_id`，
/// 独立 RFC 邮件以自身 ID 为锚点。缺失 RFC 头时仅按同账户、同发件人与规范主题归并。
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_and_merge_thread_in_tx(
    tx: &rusqlite::Transaction<'_>,
    account_id: mailbox_core::AccountId,
    subject: &str,
    from_address: &str,
    explicit_thread_id: Option<mailbox_core::ThreadId>,
    rfc_message_id: Option<&str>,
    in_reply_to: Option<&str>,
    references_ids: Option<&str>,
) -> AppResult<ThreadResolution> {
    let acct = account_id.to_string();
    let norm_mid = rfc_message_id.and_then(normalize_rfc_id_token);
    let (norm_reply, norm_refs, ref_tokens) = build_references_storage(in_reply_to, references_ids);
    let mut matched = Vec::new();
    for tok in &ref_tokens {
        if let Some(tid) = query_thread_id(tx, THREAD_BY_RFC_ID_SQL, &acct, tok)?
            && !matched.contains(&tid)
        {
            matched.push(tid);
        }
    }
    if matched.is_empty()
        && let Some(parent_tok) = norm_reply.as_deref()
        && let Some(tid) = query_thread_id(
            tx,
            "SELECT thread_id FROM messages WHERE account_id = ?1 AND in_reply_to IS NOT NULL AND LOWER(in_reply_to) = LOWER(?2) AND thread_id IS NOT NULL ORDER BY rowid ASC LIMIT 1",
            &acct,
            parent_tok,
        )?
    {
        matched.push(tid);
    }
    if let Some(mid) = norm_mid.as_deref()
        && let Some(tid) = query_thread_id(tx, THREAD_BY_RFC_ID_SQL, &acct, mid)?
        && !matched.contains(&tid)
    {
        // 同一封信的发件箱副本和收件副本通常保留同一个 Message-ID。
        matched.push(tid);
    }
    let children = if let Some(mid) = norm_mid.as_deref() {
        super::thread_references::threads_referencing(tx, &acct, mid)?
    } else {
        Vec::new()
    };
    let canonical = if let Some(explicit) = explicit_thread_id {
        explicit
    } else if let Some(&tid) = matched.first().or_else(|| children.first()) {
        tid
    } else if let Some(anchor) = ref_tokens.first().or(norm_mid.as_ref()) {
        // 父邮件晚到时，先由最早已知引用锚定已展示的会话。
        uuid::Uuid::new_v5(
            &account_id,
            format!("mailbox:rfc-thread:{}", anchor.to_ascii_lowercase()).as_bytes(),
        )
    } else {
        let found = if let Some(key) = thread_subject_key(subject) {
            tx.prepare_cached(THREAD_BY_SUBJECT_SQL)
                .map_err(|error| storage_error(&error))?
                .query_row((&acct, key, from_address), |row| parse_uuid_column(row, 0))
                .optional()
                .map_err(|error| storage_error(&error))?
        } else {
            None
        };
        found.unwrap_or_else(|| compute_thread_id(account_id, subject, from_address))
    };
    for old_tid in matched.into_iter().chain(children) {
        if old_tid != canonical {
            tx.execute(
                "UPDATE messages SET thread_id = ?1 WHERE account_id = ?2 AND thread_id = ?3",
                (canonical.to_string(), &acct, old_tid.to_string()),
            )
            .map_err(|e| storage_error(&e))?;
        }
    }
    Ok((canonical, norm_mid, norm_reply, norm_refs))
}
