use super::*;

pub(super) fn verify_selected_uid_validity(actual: Option<u32>, expected: u64) -> AppResult<()> {
    let Some(actual) = actual.filter(|validity| *validity != 0) else {
        return Err(network_error(
            "IMAP_UIDVALIDITY_MISSING",
            "邮件服务器未返回可用的文件夹版本，请先同步该文件夹。".to_owned(),
            true,
        ));
    };
    if expected != u64::from(actual) {
        return Err(network_error(
            "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC",
            "服务器文件夹版本已变化，请先同步该文件夹。".to_owned(),
            true,
        ));
    }
    Ok(())
}

impl AsyncImapClient {
    /// 在同一只读会话核对 UIDVALIDITY 后，查询单封邮件的旗标。
    /// 坐标已变化或远端没有该 UID 时返回 `None`。
    ///
    /// # Errors
    ///
    /// 当连接、认证或查询失败时返回错误。
    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_verified_uid_flags(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        uid_validity: u64,
        kind: ImapAuthKind,
    ) -> AppResult<Option<ImapUidFlags>> {
        if uid == 0 || uid_validity == 0 {
            return Ok(None);
        }
        let mut session = self.login(username, secret, kind).await?;
        let info = imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let flags = if info.uid_validity.map(u64::from) == Some(uid_validity) {
            fetch_flags_on_session(&mut session, mailbox, &uid.to_string(), None)
                .await?
                .into_iter()
                .find(|flags| flags.uid == uid)
        } else {
            None
        };
        logout_quietly(session).await;
        Ok(flags)
    }

    /// 按 UID 范围拉取标准 flag 状态。
    ///
    /// `changed_since` 非空时使用 CONDSTORE `CHANGEDSINCE` 修饰符；服务端不支持时会返回
    /// IMAP 命令错误，由调用方决定是否回退为全量 flag 比对。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 UID FETCH 失败时返回错误。
    #[allow(
        clippy::too_many_arguments,
        reason = "IMAP 客户端调用面与 async-imap 上游参数一一对应,合并参数会牺牲语义清晰度"
    )]
    pub async fn fetch_uid_flags(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        changed_since: Option<u64>,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<ImapUidFlags>> {
        if uid_start == 0 || uid_start > uid_end {
            return Ok(Vec::new());
        }
        self.fetch_uid_set_flags(
            username,
            secret,
            mailbox,
            &format!("{uid_start}:{uid_end}"),
            changed_since,
            kind,
        )
        .await
    }

    /// 按 UID 集合拉 FLAGS（高效对账：只查本地已有 UID，避免 1..UIDNEXT 全箱扫）。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 UID FETCH 失败时返回错误。
    pub async fn fetch_uid_set_flags(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid_set: &str,
        changed_since: Option<u64>,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<ImapUidFlags>> {
        let uid_set = uid_set.trim();
        if uid_set.is_empty() {
            return Ok(Vec::new());
        }
        let mut session = self.login(username, secret, kind).await?;
        session.examine(mailbox).await.map_err(imap_command_error)?;
        let flags = fetch_flags_on_session(&mut session, mailbox, uid_set, changed_since).await?;
        logout_quietly(session).await;
        Ok(flags)
    }

    /// **单连接**：分批拉本地 UID 的 FLAGS（对账一次登录）。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 UID FETCH 失败时返回错误。
    #[allow(
        clippy::too_many_arguments,
        reason = "IMAP 对账参数与协议请求字段一一对应，合并参数会降低调用语义清晰度"
    )]
    pub async fn fetch_uid_list_flags_chunked(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uids: &[u32],
        changed_since: Option<u64>,
        batch_limit: u32,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<ImapUidFlags>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let mut session = self.login(username, secret, kind).await?;
        session.examine(mailbox).await.map_err(imap_command_error)?;
        let chunk = batch_limit.clamp(1, 200) as usize;
        let mut flags = Vec::with_capacity(uids.len());
        for part in uids.chunks(chunk) {
            let uid_set = format_uid_set(part);
            let batch =
                fetch_flags_on_session(&mut session, mailbox, &uid_set, changed_since).await?;
            flags.extend(batch);
        }
        flags.sort_by_key(|left| left.uid);
        logout_quietly(session).await;
        Ok(flags)
    }

    /// **单连接** flag 对账：同一 `EXAMINE` 会话内先拉全量 flags（删除检测），
    /// 再在 `changed_since` 非空时拉 `CHANGEDSINCE` 增量（flag 回放），避免两次往返各建一条连接。
    ///
    /// 返回 `(全量 flags, CHANGEDSINCE 增量)`；未做增量拉取时第二项为 `None`。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 FETCH 失败时返回错误。
    #[allow(clippy::too_many_arguments)]
    pub async fn reconcile_uid_list_flags(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uids: &[u32],
        changed_since: Option<u64>,
        batch_limit: u32,
        kind: ImapAuthKind,
    ) -> AppResult<(Vec<ImapUidFlags>, Option<Vec<ImapUidFlags>>)> {
        if uids.is_empty() {
            return Ok((Vec::new(), None));
        }
        let mut session = self.login(username, secret, kind).await?;
        let mailbox_info = imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let effective_changed_since =
            changed_since.filter(|_| mailbox_info.highest_modseq.is_some_and(|modseq| modseq > 0));
        let (all_flags, changed) = reconcile_flags_single_pass_on_session(
            &mut session,
            mailbox,
            uids,
            effective_changed_since,
            batch_limit,
        )
        .await?;
        logout_quietly(session).await;
        Ok((all_flags, changed))
    }

    /// 按 mailbox + UID 设置或移除标准 IMAP flag。
    ///
    /// # Errors
    ///
    /// 当连接、认证、SELECT 或 STORE 失败时返回错误。
    #[allow(
        clippy::too_many_arguments,
        reason = "IMAP STORE 命令参数面与上游一致,合并参数会牺牲语义清晰度"
    )]
    pub async fn set_flag(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        flag: &str,
        enabled: bool,
        kind: ImapAuthKind,
    ) -> AppResult<()> {
        self.set_flag_inner(username, secret, mailbox, uid, flag, enabled, kind, None)
            .await
    }

    /// 在本次写会话验证本地 UID 所属的文件夹版本后设置或移除旗标。
    ///
    /// # Errors
    /// 当版本无法核对，或连接、认证、SELECT、STORE 失败时返回错误。
    #[allow(clippy::too_many_arguments, reason = "与 UID STORE 和登录参数对应")]
    pub async fn set_flag_checked(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        flag: &str,
        enabled: bool,
        kind: ImapAuthKind,
        expected_uid_validity: u64,
    ) -> AppResult<()> {
        self.set_flag_inner(
            username,
            secret,
            mailbox,
            uid,
            flag,
            enabled,
            kind,
            Some(expected_uid_validity),
        )
        .await
    }

    #[allow(clippy::too_many_arguments, reason = "从两个公开入口共用同一写会话")]
    async fn set_flag_inner(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        flag: &str,
        enabled: bool,
        kind: ImapAuthKind,
        expected_uid_validity: Option<u64>,
    ) -> AppResult<()> {
        validate_imap_flag(flag)?;
        let mut session = self.login(username, secret, kind).await?;
        let selected = imap_command_with_deadline("SELECT", session.select(mailbox)).await?;
        if let Some(expected) = expected_uid_validity
            && let Err(error) = verify_selected_uid_validity(selected.uid_validity, expected)
        {
            logout_quietly(session).await;
            return Err(error);
        }
        let command = if enabled {
            format!("+FLAGS.SILENT ({flag})")
        } else {
            format!("-FLAGS.SILENT ({flag})")
        };
        tokio::time::timeout(IMAP_COMMAND_DEADLINE, async {
            super::write_steps::flag_step(&mut session, &uid.to_string(), &command).await
        })
        .await
        .map_err(|_| {
            timeout_error(
                "IMAP_STORE_TIMEOUT",
                "UID STORE exceeded 30 seconds".to_owned(),
            )
        })?
        .map_err(imap_command_error)?;
        logout_quietly(session).await;
        Ok(())
    }
}

#[cfg(test)]
mod uid_validity_tests {
    use super::verify_selected_uid_validity;
    use mailbox_core::AppError;

    #[test]
    fn selected_version_must_be_present_nonzero_and_equal() {
        assert!(verify_selected_uid_validity(Some(17), 17).is_ok());
        for (actual, expected, expected_error) in [
            (None, 17, "IMAP_UIDVALIDITY_MISSING"),
            (Some(0), 0, "IMAP_UIDVALIDITY_MISSING"),
            (Some(18), 17, "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC"),
        ] {
            assert!(matches!(verify_selected_uid_validity(actual, expected),
                Err(AppError::Network { code, retryable: true, .. }) if code == expected_error));
        }
    }
}
