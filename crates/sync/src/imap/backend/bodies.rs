use super::*;

impl ImapMailboxBackend {
    /// 拉取完整正文并返回用于下载的 IMAP 坐标，供调用方原子发布缓存。
    ///
    /// # Errors
    /// 当映射缺失、在途变化或服务器无法确认正文时返回错误。
    pub async fn fetch_message_body_with_mapping(
        &self,
        message_id: MessageId,
    ) -> AppResult<(Vec<u8>, ImapMessageUid)> {
        let (mapping, mailbox) = {
            let store = lock_store(&self.store)?;
            self.message_uid_location(&store, message_id)?
        };
        let bytes = self
            .source
            .fetch_message_body(&self.auth, &mailbox, mapping.uid, mapping.uid_validity)
            .await?;
        let store = lock_store(&self.store)?;
        if !uid_mapping_is_current(&store, &mapping, &mailbox)? {
            return Err(body_mapping_changed());
        }
        Ok((bytes, mapping))
    }

    /// 按文件夹路径和 `UIDVALIDITY` 分组批量拉取「仅文本正文」。
    /// 文件夹版本无法确认时延期该组，保留其他组的结果。
    ///
    /// # Errors
    ///
    /// 当存储失败、无法取得任何分组结果或底层拉取失败时返回错误。
    pub async fn fetch_text_bodies(
        &self,
        message_ids: &[MessageId],
    ) -> AppResult<Vec<(MessageId, ImapTextBodyFetch)>> {
        self.fetch_text_bodies_with_mapping(message_ids)
            .await
            .map(|rows| rows.into_iter().map(|(id, _, fetch)| (id, fetch)).collect())
    }

    /// 拉取轻正文并携带下载时验证的 IMAP 映射。无映射的单封错误保留原本地 ID。
    ///
    /// # Errors
    /// 当存储或分组拉取失败时返回错误。过期分组延期重试。
    pub async fn fetch_text_bodies_with_mapping(
        &self,
        message_ids: &[MessageId],
    ) -> AppResult<Vec<(MessageId, Option<ImapMessageUid>, ImapTextBodyFetch)>> {
        let mut by_mailbox: HashMap<(String, u64), Vec<ImapMessageUid>> = HashMap::new();
        let mut out = Vec::new();
        {
            let store = lock_store(&self.store)?;
            for message_id in message_ids {
                // 单条映射缺失不拖累整批：记为该条目的错误结果。
                let entry = self.message_uid_location(&store, *message_id);
                match entry {
                    Ok((mapping, path)) => by_mailbox
                        .entry((path, mapping.uid_validity))
                        .or_default()
                        .push(mapping),
                    Err(error) => out.push((
                        *message_id,
                        None,
                        ImapTextBodyFetch {
                            uid: 0,
                            wire_size: None,
                            raw: None,
                            partial: false,
                            has_attachment: false,
                            error: Some(error.to_string()),
                        },
                    )),
                }
            }
        }
        let mut deferred = None;
        for ((mailbox, validity), entries) in by_mailbox {
            let uids: Vec<u32> = entries.iter().map(|entry| entry.uid).collect();
            let results = match self
                .source
                .fetch_text_bodies(&self.auth, &mailbox, &uids, validity)
                .await
            {
                Ok(rows) => rows,
                Err(error) if is_body_namespace_error(&error) => {
                    deferred.get_or_insert(error);
                    continue;
                }
                Err(error) => return Err(error),
            };
            let mut by_uid: HashMap<u32, ImapMessageUid> = entries
                .into_iter()
                .map(|entry| (entry.uid, entry))
                .collect();
            let store = lock_store(&self.store)?;
            for result in results {
                if let Some(mapping) = by_uid.remove(&result.uid) {
                    if uid_mapping_is_current(&store, &mapping, &mailbox)? {
                        out.push((mapping.message_id, Some(mapping), result));
                    } else {
                        deferred.get_or_insert_with(body_mapping_changed);
                    }
                }
            }
        }
        if out.is_empty()
            && let Some(error) = deferred
        {
            return Err(error);
        }
        Ok(out)
    }

    pub(super) fn message_uid_location(
        &self,
        store: &MailboxStore,
        message_id: MessageId,
    ) -> AppResult<(ImapMessageUid, String)> {
        let mapping = required_imap_mapping(store, message_id)?;
        ensure_account(self.account_id, mapping.account_id)?;
        let folder = store.folder_by_id(mapping.folder_id)?;
        ensure_account(self.account_id, folder.account_id)?;
        Ok((mapping, folder.path))
    }
}

pub(super) fn uid_mapping_is_current(
    store: &MailboxStore,
    expected: &ImapMessageUid,
    mailbox: &str,
) -> AppResult<bool> {
    if store.imap_uid_by_message_id(expected.message_id)?.as_ref() != Some(expected) {
        return Ok(false);
    }
    let folder = store.folder_by_id(expected.folder_id)?;
    Ok(folder.account_id == expected.account_id && folder.path == mailbox)
}

pub(super) fn body_mapping_changed() -> AppError {
    AppError::Network {
        code: "IMAP_BODY_MAPPING_CHANGED_REQUIRES_RESYNC".to_owned(),
        message: "邮件位置或文件夹版本已更新，请先重新同步文件夹。".to_owned(),
        retryable: true,
    }
}

fn is_body_namespace_error(error: &AppError) -> bool {
    matches!(error, AppError::Network { code, .. }
        if code == "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC" || code == "IMAP_UIDVALIDITY_MISSING")
}
