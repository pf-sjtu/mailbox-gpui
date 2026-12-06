use super::*;

impl AsyncImapClient {
    /// 读取远端报告的消息数与当前 UIDVALIDITY。
    ///
    /// # Errors
    ///
    /// STATUS 失败或没有返回两个请求字段。
    pub async fn empty_mailbox_count(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        kind: ImapAuthKind,
    ) -> AppResult<(u32, u64)> {
        let mut session = self.login(username, secret, kind).await?;
        let (count, validity) = session
            .status_messages(mailbox)
            .await
            .map_err(imap_command_error)?;
        logout_quietly(session).await;
        count.zip(validity.map(u64::from)).ok_or_else(|| {
            AppError::validation(
                "IMAP_EMPTY_COUNT_UNAVAILABLE",
                "IMAP STATUS omitted MESSAGES or UIDVALIDITY.",
            )
        })
    }

    /// 永久删除选定文件夹内当前存在的全部邮件。
    ///
    /// # Errors
    ///
    /// 连接失败、文件夹只读或服务端拒绝清空时返回错误。
    pub async fn empty_mailbox(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        expected_uid_validity: Option<u64>,
        confirmation: (ImapAuthKind, bool, u32),
    ) -> AppResult<()> {
        let (kind, user_assigned, expected_count) = confirmation;
        let mut session = self.login(username, secret, kind).await?;
        if !self
            .list_folders_on_session(&mut session)
            .await?
            .iter()
            .any(|folder| {
                folder.path == mailbox
                    && (matches!(
                        folder.special_use,
                        Some(mailbox_core::SpecialUse::Trash | mailbox_core::SpecialUse::Junk)
                    ) || (user_assigned
                        && expected_uid_validity.is_some()
                        && folder.special_use.is_none()))
            })
        {
            return Err(AppError::validation(
                "IMAP_EMPTY_ROLE_CHANGED",
                "The folder or its role changed. Sync folders and assign the role again.",
            ));
        }
        let selected = session.select(mailbox).await.map_err(imap_command_error)?;
        if expected_uid_validity
            .is_some_and(|expected| selected.uid_validity.map(u64::from) != Some(expected))
        {
            return Err(AppError::validation(
                "IMAP_EMPTY_IDENTITY_CHANGED",
                "The folder identity changed. Sync folders and assign the role again.",
            ));
        }
        let capabilities = session.capabilities().await.map_err(imap_command_error)?;
        super::write_steps::empty_steps(
            &mut session,
            capabilities.has_str("UIDPLUS") || capabilities.has_str("IMAP4rev2"),
            expected_count,
        )
        .await?;
        logout_quietly(session).await;
        Ok(())
    }

    /// 按源 mailbox + UID 将邮件移动到目标 mailbox。
    ///
    /// 优先使用 RFC 6851 `UID MOVE`。服务端不支持 MOVE 时，仅在支持 UIDPLUS
    /// 的情况下使用 `UID COPY` + 标记删除 + `UID EXPUNGE`；不会使用普通
    /// `EXPUNGE`，以免误清理同一 mailbox 中其他已标记删除的邮件。
    ///
    /// # Errors
    ///
    /// 当连接、认证、SELECT、MOVE/COPY/STORE/UID EXPUNGE 失败，或服务端缺少安全
    /// 回退所需能力时返回错误。
    pub async fn move_uid_message(
        &self,
        username: &str,
        secret: &str,
        source_mailbox: &str,
        uid: u32,
        target_mailbox: &str,
        kind: ImapAuthKind,
    ) -> AppResult<ImapMoveOutcome> {
        if uid == 0 {
            return Err(AppError::validation(
                "IMAP_UID_INVALID",
                "imap uid must be greater than zero",
            ));
        }
        let mut session = self.login(username, secret, kind).await?;
        let before = session
            .examine(target_mailbox)
            .await
            .map_err(imap_command_error)?;
        session
            .select(source_mailbox)
            .await
            .map_err(imap_command_error)?;
        let capabilities = session.capabilities().await.map_err(imap_command_error)?;
        let method = plan_imap_move_method(
            capabilities.has_str("MOVE"),
            capabilities.has_str("UIDPLUS"),
        )?;
        super::write_steps::move_steps(&mut session, method, &uid.to_string(), target_mailbox)
            .await?;
        // MOVE 已产生远端副作用：后续 EXAMINE 失败不得标成可重试，否则 outbox 会再 MOVE。
        let after = session.examine(target_mailbox).await.ok();
        logout_quietly(session).await;
        let uid_validity = after
            .as_ref()
            .and_then(|status| status.uid_validity)
            .map(u64::from);
        Ok(ImapMoveOutcome {
            method,
            new_uid: after.as_ref().and_then(|status| {
                infer_copied_uid(
                    before.uid_next.map(u64::from),
                    before.uid_validity.map(u64::from),
                    status.uid_next.map(u64::from),
                    uid_validity,
                )
                .map(u64::from)
            }),
            uid_validity,
        })
    }

    /// 按 mailbox + UID 永久删除：`UID STORE \Deleted` + `UID EXPUNGE`（需 UIDPLUS）。
    ///
    /// 禁止普通 `EXPUNGE`，以免清掉同一 mailbox 里其他已标删邮件。UID 已不存在时视为成功。
    ///
    /// # Errors
    ///
    /// 当 UID 非法、服务端无 UIDPLUS、连接/认证/SELECT/STORE/UID EXPUNGE 失败时返回错误。
    pub async fn expunge_uid_message(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        kind: ImapAuthKind,
    ) -> AppResult<()> {
        if uid == 0 {
            return Err(AppError::validation(
                "IMAP_UID_INVALID",
                "imap uid must be greater than zero",
            ));
        }
        let mut session = self.login(username, secret, kind).await?;
        session.select(mailbox).await.map_err(imap_command_error)?;
        let capabilities = session.capabilities().await.map_err(imap_command_error)?;
        require_imap_uidplus(capabilities.has_str("UIDPLUS"))?;
        super::write_steps::delete_steps(&mut session, &uid.to_string()).await?;
        logout_quietly(session).await;
        Ok(())
    }

    /// 按源 mailbox + UID 将邮件复制到目标 mailbox（不删除源）。
    ///
    /// 当前 `async-imap` 未暴露 `COPYUID`。单封复制且无并发 APPEND 时，用目标夹
    /// COPY 前后的 `UIDNEXT` 差分推断新 UID，供本地 `imap_message_uids` 落盘，避免
    /// 下次增量同步再插入一封重复信封。
    ///
    /// # Errors
    ///
    /// 当 UID 非法、连接、认证、SELECT/EXAMINE 或 `UID COPY` 失败时返回错误。
    pub async fn copy_uid_message(
        &self,
        username: &str,
        secret: &str,
        source_mailbox: &str,
        uid: u32,
        target_mailbox: &str,
        kind: ImapAuthKind,
    ) -> AppResult<ImapCopyOutcome> {
        if uid == 0 {
            return Err(AppError::validation(
                "IMAP_UID_INVALID",
                "imap uid must be greater than zero",
            ));
        }
        let mut session = self.login(username, secret, kind).await?;
        let before = session
            .examine(target_mailbox)
            .await
            .map_err(imap_command_error)?;
        session
            .select(source_mailbox)
            .await
            .map_err(imap_command_error)?;
        super::write_steps::copy_step(&mut session, &uid.to_string(), target_mailbox).await?;
        // COPY 已产生远端副作用：后续 EXAMINE 失败不得标成可重试网络错误，否则 outbox 会再 COPY 一份。
        let after = session.examine(target_mailbox).await.ok();
        logout_quietly(session).await;
        let uid_validity = after
            .as_ref()
            .and_then(|status| status.uid_validity)
            .map(u64::from);
        Ok(ImapCopyOutcome {
            new_uid: after.as_ref().and_then(|status| {
                infer_copied_uid(
                    before.uid_next.map(u64::from),
                    before.uid_validity.map(u64::from),
                    status.uid_next.map(u64::from),
                    uid_validity,
                )
            }),
            uid_validity,
        })
    }

    /// 把 RFC822 追加到 mailbox，标志 `(\Draft \Seen)`。可选地在成功后 `UID EXPUNGE` 旧草稿。
    ///
    /// `replace` 为 `(uid, uid_validity)`：仅当当前 mailbox 的 UIDVALIDITY 一致时才清理旧 UID。
    /// 新 UID 用 APPEND 前后 `UIDNEXT` 差分推断（与 COPY 相同限制）。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 `APPEND` 失败时返回错误。旧 UID 清理失败不导致整体失败。
    /// `UIDVALIDITY` 与存储值不一致时跳过 EXPUNGE，避免误删他人邮件。
    pub async fn append_rfc822_message(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        content: &[u8],
        replace: Option<(u32, u64)>,
        kind: ImapAuthKind,
    ) -> AppResult<ImapCopyOutcome> {
        if content.is_empty() {
            return Err(AppError::validation(
                "IMAP_APPEND_EMPTY",
                "cannot APPEND an empty RFC822 payload",
            ));
        }
        let mut session = self.login(username, secret, kind).await?;
        let before = session.examine(mailbox).await.map_err(imap_command_error)?;
        super::write_steps::append_step(&mut session, mailbox, content).await?;
        // APPEND 已落远端：后续 EXAMINE 失败只导致 UID 未知，不得整段可重试以免再造一份草稿。
        let after = session.examine(mailbox).await.ok();
        let uid_validity = after
            .as_ref()
            .and_then(|status| status.uid_validity)
            .map(u64::from);
        let new_uid = after.as_ref().and_then(|status| {
            infer_copied_uid(
                before.uid_next.map(u64::from),
                before.uid_validity.map(u64::from),
                status.uid_next.map(u64::from),
                uid_validity,
            )
        });
        if let (Some((old_uid, stored_validity)), Some(new_uid), Some(_)) =
            (replace, new_uid, after.as_ref())
            && should_replace_imap_uid(old_uid, new_uid, Some(stored_validity), uid_validity)
            && let Ok(capabilities) = session.capabilities().await
            && capabilities.has_str("UIDPLUS")
            && session.select(mailbox).await.is_ok()
        {
            let uid_set = old_uid.to_string();
            if let Ok(stream) = session
                .uid_store(uid_set.as_str(), "+FLAGS.SILENT (\\Deleted)")
                .await
            {
                let _ = stream.try_collect::<Vec<_>>().await;
            }
            if let Ok(stream) = session.uid_expunge(uid_set).await {
                let _ = stream.try_collect::<Vec<_>>().await;
            }
        }
        logout_quietly(session).await;
        Ok(ImapCopyOutcome {
            new_uid,
            uid_validity,
        })
    }
}
