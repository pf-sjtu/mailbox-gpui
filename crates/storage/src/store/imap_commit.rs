use crate::*;

mod reconciliation;

impl MailboxStore {
    /// 原子提交一批 IMAP 信封、UID 映射与文件夹同步游标。
    ///
    /// # Errors
    ///
    /// 当任一消息/映射/游标写入失败时整批回滚。
    #[allow(
        clippy::too_many_lines,
        reason = "IMAP 批量落库的多个步骤有显式阶段(uid 映射/标签/特殊用途)需要保持顺序可读,不应拆函数"
    )]
    pub fn commit_imap_envelope_batch(
        &self,
        account_id: mailbox_core::AccountId,
        state: &ImapFolderState,
        messages: &[(MessageEnvelope, ImapMessageUid)],
    ) -> AppResult<()> {
        self.commit_imap_envelope_batch_with_delivery(account_id, state, messages, false)
    }

    /// 原子提交 IMAP 信封、UID、cursor 和新邮件通知 intents。
    ///
    /// `is_new_delivery` 必须由同步层依据旧 cursor、backfill 和 UIDVALIDITY reset 判定；
    /// storage 只在本批真正新插入的 Inbox 邮件上写 intent。
    #[allow(
        clippy::too_many_lines,
        reason = "IMAP 批量提交必须让邮件、UID、cursor 与通知 intent 共用一个事务"
    )]
    pub fn commit_imap_envelope_batch_with_delivery(
        &self,
        account_id: mailbox_core::AccountId,
        state: &ImapFolderState,
        messages: &[(MessageEnvelope, ImapMessageUid)],
        is_new_delivery: bool,
    ) -> AppResult<()> {
        self.commit_imap_envelope_batch_with_delivery_if_cursor(
            account_id,
            state,
            messages,
            is_new_delivery,
            None,
        )
    }

    /// 带比较并交换语义的 IMAP 提交。expected 与当前本地 cursor/UID state 不一致时，
    /// 返回 `SYNC_CURSOR_CONFLICT` 且整个事务不写入邮件、映射、cursor 或通知 intent。
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub fn commit_imap_envelope_batch_with_delivery_if_cursor(
        &self,
        account_id: mailbox_core::AccountId,
        state: &ImapFolderState,
        messages: &[(MessageEnvelope, ImapMessageUid)],
        is_new_delivery: bool,
        expected: Option<&ImapFolderState>,
    ) -> AppResult<()> {
        self.commit_imap_rows(
            account_id,
            state,
            messages
                .iter()
                .map(|(envelope, mapping)| (envelope, mapping, None)),
            is_new_delivery,
            expected,
        )
    }

    /// 提交 IMAP 信封及同一 UID 坐标的可选 RFC822.SIZE。
    ///
    /// # Errors
    /// 游标已被推进或任何一条写入失败时回滚整批。
    pub fn commit_sized_imap_envelope_batch(
        &self,
        account_id: mailbox_core::AccountId,
        state: &ImapFolderState,
        messages: &[ImapEnvelopeIngest],
        is_new_delivery: bool,
        expected: Option<&ImapFolderState>,
    ) -> AppResult<()> {
        self.commit_imap_rows(
            account_id,
            state,
            messages
                .iter()
                .map(|row| (&row.envelope, &row.mapping, row.wire_size)),
            is_new_delivery,
            expected,
        )
    }

    #[allow(clippy::too_many_lines)]
    fn commit_imap_rows<'a>(
        &self,
        account_id: mailbox_core::AccountId,
        state: &ImapFolderState,
        messages: impl IntoIterator<Item = (&'a MessageEnvelope, &'a ImapMessageUid, Option<u64>)>,
        is_new_delivery: bool,
        expected: Option<&ImapFolderState>,
    ) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        if let Some(expected) = expected {
            let matches: bool = tx
                .query_row(
                    "SELECT EXISTS(
                    SELECT 1 FROM folders f
                    LEFT JOIN sync_states s ON s.account_id = f.account_id AND s.folder_id = f.id
                    WHERE f.id = ?1 AND f.account_id = ?2
                      AND f.uid_validity IS ?3 AND f.uid_next IS ?4
                      AND COALESCE(s.cursor_json, '{}') = ?5
                )",
                    (
                        state.folder_id.to_string(),
                        account_id.to_string(),
                        optional_u64_to_i64(expected.uid_validity)?,
                        optional_u64_to_i64(expected.uid_next)?,
                        &expected.cursor_json,
                    ),
                    |row| row.get(0),
                )
                .map_err(|error| storage_error(&error))?;
            if !matches {
                return Err(AppError::Storage {
                    code: "SYNC_CURSOR_CONFLICT".to_owned(),
                    message: "local IMAP cursor or UID state changed before batch commit"
                        .to_owned(),
                    retryable: true,
                });
            }
        }
        let folder_is_inbox: bool = tx
            .query_row(
                "SELECT COALESCE(special_use = 'inbox', 0) FROM folders WHERE id = ?1 AND account_id = ?2",
                (state.folder_id.to_string(), account_id.to_string()),
                |row| row.get::<_, bool>(0),
            )
            .optional()
            .map_err(|error| storage_error(&error))?
            .unwrap_or(false);
        let commit_id = uuid::Uuid::new_v4().to_string();
        {
            // 批内预编译复用：信封/映射/通知/索引每条消息共四条语句，不再按条 prepare。
            let mut insert_message = tx
                .prepare("INSERT OR IGNORE INTO messages (id, account_id, folder_id, from_display_name, from_address, subject, snippet, seen, flagged, pinned, thread_id, has_attachment, date_epoch, rfc_message_id, in_reply_to, references_ids, thread_subject) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)")
                .map_err(|error| storage_error(&error))?;
            let mut insert_intent = tx
                .prepare("INSERT OR IGNORE INTO notification_intents (commit_id, account_id, message_id, folder_id, sender, subject, action_json, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending')")
                .map_err(|error| storage_error(&error))?;
            let mut upsert_uid = tx
                .prepare(super::imap_state::UPSERT_IMAP_UID)
                .map_err(|error| storage_error(&error))?;
            // FTS 与信封同事务：消除「已入库未索引」崩溃窗口，批级事务数收敛为 1。
            let mut delete_index = tx
                .prepare("DELETE FROM search_message_rows WHERE message_id = ?1")
                .map_err(|error| storage_error(&error))?;
            let mut token_cache = HashMap::new();
            for (message, mapping, size) in messages {
                let snippet = if message.snippet.trim() == message.subject.trim() {
                    ""
                } else {
                    &message.snippet
                };
                let (thread_id, norm_mid, norm_reply, norm_refs) =
                    crate::store::threads_inbox::resolve_and_merge_thread_in_tx(
                        &tx,
                        message.account_id,
                        &message.subject,
                        &message.from.address,
                        message.thread_id,
                        message.rfc_message_id.as_deref(),
                        message.in_reply_to.as_deref(),
                        None,
                    )?;
                let inserted = insert_message
                    .execute(rusqlite::params![
                        message.id.to_string(),
                        message.account_id.to_string(),
                        message.folder_id.to_string(),
                        message.from.display_name.as_deref(),
                        &message.from.address,
                        &message.subject,
                        snippet,
                        i64::from(message.seen),
                        i64::from(message.flagged),
                        i64::from(message.pinned),
                        thread_id.to_string(),
                        i64::from(message.has_attachment),
                        message.date_epoch,
                        norm_mid.as_deref(),
                        norm_reply.as_deref(),
                        norm_refs.as_deref(),
                        super::threads_inbox::thread_subject_key(&message.subject),
                    ])
                    .map_err(|error| storage_error(&error))?;
                if inserted > 0 {
                    if norm_refs.is_some() {
                        super::thread_references::refresh_thread_references(
                            &tx,
                            &message.id.to_string(),
                        )?;
                    }
                    if is_new_delivery && folder_is_inbox {
                        insert_intent
                            .execute((
                                &commit_id,
                                message.account_id.to_string(),
                                message.id.to_string(),
                                message.folder_id.to_string(),
                                notification_sender(&message.from),
                                notification_subject(&message.subject, 80),
                                notification_action_json(
                                    message.account_id,
                                    message.folder_id,
                                    message.id,
                                ),
                            ))
                            .map_err(|error| storage_error(&error))?;
                    }
                    delete_index
                        .execute([message.id.to_string()])
                        .map_err(|error| storage_error(&error))?;
                    super::search_index::write_fts_row(
                        &tx,
                        &message.id.to_string(),
                        &cached_tokenize_search_text(&mut token_cache, &message.subject),
                        &cached_tokenize_search_text(&mut token_cache, snippet),
                        &cached_tokenize_search_text(&mut token_cache, &message.from.address),
                        "",
                        "",
                    )?;
                }
                upsert_uid
                    .execute((
                        mapping.account_id.to_string(),
                        mapping.folder_id.to_string(),
                        mapping.message_id.to_string(),
                        u64_to_i64(mapping.uid_validity)?,
                        i64::from(mapping.uid),
                        optional_u64_to_i64(size)?,
                    ))
                    .map_err(|error| storage_error(&error))?;
            }
        }
        let changed = tx
            .execute(
                "UPDATE folders SET uid_validity = ?1, uid_next = ?2, highest_modseq = ?3 WHERE id = ?4 AND account_id = ?5",
                (
                    optional_u64_to_i64(state.uid_validity)?,
                    optional_u64_to_i64(state.uid_next)?,
                    optional_u64_to_i64(state.highest_modseq)?,
                    state.folder_id.to_string(),
                    account_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(folder_not_found(state.folder_id));
        }
        tx.execute(
            "INSERT INTO sync_states (account_id, folder_id, cursor_json, last_synced_at, error_json) VALUES (?1, ?2, ?3, CURRENT_TIMESTAMP, ?4) ON CONFLICT(account_id, folder_id) DO UPDATE SET cursor_json = excluded.cursor_json, last_synced_at = CURRENT_TIMESTAMP, error_json = excluded.error_json",
            (account_id.to_string(), state.folder_id.to_string(), &state.cursor_json, state.error_json.as_deref()),
        )
        .map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 清空某文件夹的本地缓存邮件（UIDVALIDITY 变化重建前调用）。
    ///
    /// # Errors
    ///
    /// 当删除失败时返回错误。
    pub fn purge_imap_folder_messages(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<usize> {
        let (n, _) =
            self.purge_imap_folder_messages_collect_orphaned_blobs(account_id, folder_id)?;
        Ok(n)
    }

    /// 失效旧 UID 坐标，移除可重建的信封并返回孤儿 blob 引用。
    ///
    /// # Errors
    ///
    /// 删除失败时返回错误。
    pub fn purge_imap_folder_messages_collect_orphaned_blobs(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<(usize, Vec<String>)> {
        let candidates = self.folder_message_blob_refs(folder_id)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let mut select = tx
            .prepare(
                "
                SELECT m.id FROM messages m
                WHERE m.account_id = ?1 AND m.folder_id = ?2
                  AND EXISTS (SELECT 1 FROM imap_message_uids u
                      WHERE u.account_id=m.account_id AND u.folder_id=m.folder_id
                        AND u.message_id=m.id)
                  AND m.pinned=0 AND m.flagged=0 AND COALESCE(m.body_ref,'')=''
                  AND NOT EXISTS (SELECT 1 FROM attachments a WHERE a.message_id=m.id)
                  AND NOT EXISTS (SELECT 1 FROM message_labels l WHERE l.message_id=m.id)
                  AND NOT EXISTS (SELECT 1 FROM message_flags f WHERE f.message_id=m.id)
                  AND NOT EXISTS (SELECT 1 FROM message_ai_summaries s WHERE s.message_id=m.id
                      AND (s.reviewed!=0 OR s.importance_adjust>0))
                  AND NOT EXISTS (SELECT 1 FROM outbox_operations o WHERE o.account_id=m.account_id
                      AND o.status NOT IN ('done','failed_reconciliation')
                      AND instr(o.payload_json,m.id)>0)
                  AND NOT EXISTS (SELECT 1 FROM scheduled_sends ss WHERE ss.draft_message_id=m.id
                      AND ss.status IN ('pending','sending'))
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let message_ids: Vec<String> = select
            .query_map((account_id.to_string(), folder_id.to_string()), |row| {
                row.get::<_, String>(0)
            })
            .map_err(|error| storage_error(&error))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))?;
        drop(select);
        for message_id in &message_ids {
            tx.execute(
                "DELETE FROM search_message_rows WHERE message_id = ?1",
                (message_id,),
            )
            .map_err(|error| storage_error(&error))?;
            tx.execute("DELETE FROM messages WHERE id = ?1", (message_id,))
                .map_err(|error| storage_error(&error))?;
        }
        let deleted = message_ids.len();
        tx.execute(
            "
            DELETE FROM imap_message_uids
            WHERE account_id = ?1 AND folder_id = ?2
            ",
            (account_id.to_string(), folder_id.to_string()),
        )
        .map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        let orphans = self.filter_orphaned_blob_refs(&candidates)?;
        Ok((deleted, orphans))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailbox_core::{
        Account, AccountStatus, AuthType, EmailAddress, Folder, ProtocolKind, SpecialUse,
    };
    use uuid::Uuid;

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "同一数据集验证失败回滚、成功提交及过期重放顺序"
    )]
    fn verified_uid_mutations_and_checkpoint_are_atomic() {
        let store = MailboxStore::open(":memory:").unwrap();
        let account_id = Uuid::new_v4();
        store
            .insert_account(&Account {
                id: account_id,
                email: "fixture@example.test".to_owned(),
                display_name: "fixture".to_owned(),
                protocol: ProtocolKind::ImapSmtp,
                auth_type: AuthType::AppPassword,
                status: AccountStatus::Active,
            })
            .unwrap();
        let [folder_id, moved_to, _] = thread_folders(&store, account_id);
        let [vanished, changed, moved] = std::array::from_fn(|_| Uuid::new_v4());
        for (uid, id, folder) in [
            (1, vanished, folder_id),
            (2, changed, folder_id),
            (3, moved, moved_to),
        ] {
            store.conn.execute(
                "INSERT INTO messages(id, account_id, folder_id, from_address, subject, snippet)
                 VALUES(?1,?2,?3,'sender@example.test','fixture','')",
                (id.to_string(), account_id.to_string(), folder.to_string()),
            ).unwrap();
            store
                .upsert_imap_message_uid(&ImapMessageUid {
                    account_id,
                    folder_id,
                    message_id: id,
                    uid_validity: 7,
                    uid,
                })
                .unwrap();
        }
        let expected = ImapFolderState {
            folder_id,
            uid_validity: Some(7),
            uid_next: Some(4),
            highest_modseq: Some(20),
            cursor_json: r#"{"last_uid":3,"reconciled_modseq":20}"#.to_owned(),
            error_json: None,
        };
        store
            .upsert_imap_folder_state(account_id, &expected)
            .unwrap();
        let broken = ImapFolderState {
            highest_modseq: Some(u64::MAX),
            ..expected.clone()
        };
        assert!(
            store
                .commit_imap_verified_reconciliation(
                    account_id,
                    &expected,
                    &broken,
                    None,
                    &[1..=1, 3..=3],
                    &[(2, true, false)],
                )
                .is_err()
        );
        assert!(store.message_envelope(vanished).is_ok());
        assert!(!store.message_envelope(changed).unwrap().seen);
        assert_eq!(
            store.imap_folder_state(account_id, folder_id).unwrap(),
            Some(expected.clone())
        );
        let state = ImapFolderState {
            highest_modseq: Some(21),
            cursor_json: r#"{"last_uid":3,"reconciled_modseq":21}"#.to_owned(),
            ..expected.clone()
        };
        let report = store
            .commit_imap_verified_reconciliation(
                account_id,
                &expected,
                &state,
                None,
                &[1..=1, 3..=3],
                &[(2, true, false)],
            )
            .unwrap();
        assert_eq!((report.0, report.1), (1, 1));
        assert!(store.message_envelope(vanished).is_err());
        assert!(store.message_envelope(changed).unwrap().seen);
        assert!(store.message_envelope(moved).is_ok());
        assert_eq!(
            store.imap_folder_state(account_id, folder_id).unwrap(),
            Some(state.clone())
        );
        assert!(
            store
                .commit_imap_verified_reconciliation(
                    account_id,
                    &expected,
                    &state,
                    None,
                    &[2..=2],
                    &[],
                )
                .is_err()
        );
        assert!(store.message_envelope(changed).is_ok());
    }

    fn thread_folders(store: &MailboxStore, account_id: Uuid) -> [Uuid; 3] {
        [SpecialUse::Inbox, SpecialUse::Sent, SpecialUse::Archive].map(|special| {
            let folder = Folder {
                id: Uuid::new_v4(),
                account_id,
                name: format!("{special:?}"),
                path: format!("{special:?}"),
                special_use: Some(special),
                subscribed: true,
                parent_id: None,
            };
            store.insert_folder(&folder).unwrap();
            folder.id
        })
    }

    #[test]
    fn cross_folder_references_merge_and_unrelated_senders_keep_separate_threads() {
        let store = MailboxStore::open(":memory:").unwrap();
        let acc = Account {
            id: Uuid::new_v4(),
            email: "u@ex.com".into(),
            display_name: "U".into(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        };
        store.insert_account(&acc).unwrap();
        let fids = thread_folders(&store, acc.id);
        let mk =
            |f, from: &str, subj: &str, mid: Option<&str>, reply: Option<&str>| MessageEnvelope {
                id: Uuid::new_v4(),
                account_id: acc.id,
                folder_id: f,
                from: EmailAddress {
                    display_name: None,
                    address: from.into(),
                },
                subject: subj.into(),
                snippet: String::new(),
                seen: false,
                flagged: false,
                pinned: false,
                has_attachment: false,
                date_epoch: Some(1_700_000_000),
                thread_id: None,
                rfc_message_id: mid.map(str::to_owned),
                in_reply_to: reply.map(str::to_owned),
                snoozed_until_epoch: None,
                category_bucket: None,
                sub_kind: None,
                extracted_code: None,
                is_vip: false,
            };
        let msgs = [
            mk(
                fids[1],
                "me@ex.com",
                "Diff",
                Some("<m2@ex.com>"),
                Some("<m1@ex.com>"),
            ),
            mk(
                fids[0],
                "alice@ex.com",
                "Q4 Plan",
                Some("<m1@ex.com>"),
                None,
            ),
            mk(
                fids[2],
                "bob@ex.com",
                "Fwd",
                Some("<m3@ex.com>"),
                Some("<m2@ex.com>"),
            ),
            mk(fids[0], "alice@ex.com", "Budget", None, None),
            mk(fids[1], "bob@ex.com", "Re: Budget", None, None),
            mk(fids[1], "alice@ex.com", "Re: Budget", None, None),
            mk(
                fids[2],
                "me@ex.com",
                "Another representation",
                Some("<m1@ex.com>"),
                None,
            ),
            mk(
                fids[0],
                "alice@ex.com",
                "Q4 Plan",
                Some("<other@ex.com>"),
                None,
            ),
        ];
        for m in &msgs {
            store.insert_message_envelope(m).unwrap();
        }
        let tid = |i: usize| -> String {
            store
                .conn
                .query_row(
                    "SELECT thread_id FROM messages WHERE id = ?1",
                    [msgs[i].id.to_string()],
                    |r| r.get(0),
                )
                .unwrap()
        };
        assert_eq!(tid(0), tid(1));
        assert_eq!(tid(1), tid(2));
        assert_ne!(tid(3), tid(4));
        assert_eq!(tid(3), tid(5));
        assert_eq!(tid(1), tid(6));
        assert_ne!(tid(1), tid(7));
        assert_ne!(tid(0), tid(3));
    }

    #[test]
    fn uidvalidity_reset_detaches_mappings_and_keeps_local_content() {
        let store = MailboxStore::open(":memory:").expect("store");
        let account_id = Uuid::new_v4();
        let folder_id = Uuid::new_v4();
        store
            .insert_account(&Account {
                id: account_id,
                email: "reset@example.test".to_owned(),
                display_name: "账户".to_owned(),
                protocol: ProtocolKind::ImapSmtp,
                auth_type: AuthType::AppPassword,
                status: AccountStatus::Active,
            })
            .expect("account");
        store
            .insert_folder(&Folder {
                id: folder_id,
                account_id,
                name: "收件箱".to_owned(),
                path: "INBOX".to_owned(),
                special_use: Some(SpecialUse::Inbox),
                subscribed: true,
                parent_id: None,
            })
            .expect("folder");
        let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
        for (index, id) in ids.iter().copied().enumerate() {
            store.conn.execute(
                "INSERT INTO messages(id, account_id, folder_id, from_address, subject, snippet)
                 VALUES(?1,?2,?3,'sender@example.test','主题','')",
                (id.to_string(), account_id.to_string(), folder_id.to_string()),
            ).expect("message");
            if index < 2 {
                store
                    .upsert_imap_message_uid(&ImapMessageUid {
                        account_id,
                        folder_id,
                        message_id: id,
                        uid_validity: 17,
                        uid: u32::try_from(index + 1).unwrap(),
                    })
                    .expect("mapping");
            }
        }
        store
            .set_message_body_ref(ids[1], "local-body")
            .expect("body");
        let (deleted, orphans) = store
            .purge_imap_folder_messages_collect_orphaned_blobs(account_id, folder_id)
            .expect("reset");
        assert_eq!(deleted, 1);
        assert!(orphans.is_empty());
        assert!(store.message_envelope(ids[0]).is_err());
        assert!(store.message_envelope(ids[1]).is_ok());
        assert!(store.message_envelope(ids[2]).is_ok());
        assert!(
            store
                .imap_uids_by_folder(account_id, folder_id, 17)
                .unwrap()
                .is_empty()
        );
    }
}
