use super::*;

impl AsyncImapClient {
    /// 只读选择 mailbox 并按 UID 倒序拉取一页最小信封。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 FETCH 失败时返回错误。
    pub async fn fetch_envelopes(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        page: u32,
        page_size: u32,
    ) -> AppResult<Vec<ImapEnvelope>> {
        if page_size == 0 {
            return Ok(Vec::new());
        }
        let mut session = self.login(username, secret, ImapAuthKind::Password).await?;
        let mailbox_info = imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let total = mailbox_info.exists;
        if total == 0 {
            logout_quietly(session).await;
            return Ok(Vec::new());
        }
        let Some(sequence) = sequence_page(total, page, page_size)? else {
            logout_quietly(session).await;
            return Ok(Vec::new());
        };
        // 不拉 BODYSTRUCTURE：QQ 等服务端对部分历史邮件的 BODYSTRUCTURE/嵌套 ENVELOPE
        // 会触发 imap-proto 解析失败（TakeWhile1），导致整批 FETCH 失败。
        // 附件标记改在打开正文时再判定；列表同步优先稳定。
        let fetches = tokio::time::timeout(IMAP_COMMAND_DEADLINE, async {
            session
                .fetch(sequence, ENVELOPE_FETCH_ITEMS)
                .await?
                .try_collect::<Vec<_>>()
                .await
        })
        .await
        .map_err(|_| timeout_error("IMAP_FETCH_TIMEOUT", "FETCH exceeded 30 seconds".to_owned()))?
        .map_err(imap_command_error)?;
        let mut envelopes = fetches
            .into_iter()
            .filter_map(|fetch| imap_envelope_from_fetch(mailbox, &fetch))
            .collect::<Vec<_>>();
        envelopes.sort_by_key(|right| std::cmp::Reverse(right.uid));
        logout_quietly(session).await;
        Ok(envelopes)
    }

    /// 只读获取 mailbox 的 UID 同步状态。
    ///
    /// # Errors
    ///
    /// 当连接、认证或 EXAMINE 失败时返回错误。
    pub async fn examine_mailbox(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        kind: ImapAuthKind,
    ) -> AppResult<ImapMailboxStatus> {
        let mut session = self.login(username, secret, kind).await?;
        let mailbox_info = imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let status = ImapMailboxStatus {
            exists: mailbox_info.exists,
            uid_validity: mailbox_info.uid_validity.map(u64::from),
            uid_next: mailbox_info.uid_next.map(u64::from),
            highest_modseq: mailbox_info.highest_modseq,
        };
        logout_quietly(session).await;
        Ok(status)
    }

    /// 按 UID 范围拉取最小信封。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 UID FETCH 失败时返回错误。
    pub async fn fetch_uid_envelopes(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<ImapEnvelope>> {
        if uid_start == 0 || uid_start > uid_end {
            return Ok(Vec::new());
        }
        self.fetch_uid_set_envelopes(
            username,
            secret,
            mailbox,
            &format!("{uid_start}:{uid_end}"),
            kind,
        )
        .await
    }

    /// 按 UID 集合拉取信封（逗号/区间序列，如 `1,5,10:20`）。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 UID FETCH 失败时返回错误。
    pub async fn fetch_uid_set_envelopes(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid_set: &str,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<ImapEnvelope>> {
        let uid_set = uid_set.trim();
        if uid_set.is_empty() {
            return Ok(Vec::new());
        }
        let mut session = self.login(username, secret, kind).await?;
        imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let envelopes = fetch_envelopes_on_session(&mut session, mailbox, uid_set).await?;
        logout_quietly(session).await;
        Ok(envelopes)
    }

    /// 一次会话分块拉取整个 mailbox 的信封（缺日期远端回填用）。
    ///
    /// 按 UID 区间每 1000 一条 `UID FETCH`：大文件夹单次 `1:*` 会超过
    /// 30s 命令超时；区间内不存在的 UID 被服务器自然跳过。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 UID FETCH 失败时返回错误。
    pub async fn fetch_all_envelopes(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<ImapEnvelope>> {
        const ENVELOPE_CHUNK: u32 = 1000;
        let mut session = self.login(username, secret, kind).await?;
        let mailbox_info = imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let uid_next = mailbox_info.uid_next.unwrap_or(0);
        if uid_next <= 1 {
            logout_quietly(session).await;
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut lo = 1u32;
        while lo < uid_next {
            let hi = lo.saturating_add(ENVELOPE_CHUNK - 1).min(uid_next - 1);
            let chunk =
                fetch_envelopes_on_session(&mut session, mailbox, &format!("{lo}:{hi}")).await;
            match chunk {
                Ok(envelopes) => out.extend(envelopes),
                Err(error) => {
                    logout_quietly(session).await;
                    return Err(error);
                }
            }
            lo = hi + 1;
        }
        logout_quietly(session).await;
        Ok(out)
    }

    /// **单连接**：`UID SEARCH SINCE` + 分批 `UID FETCH` 信封。
    ///
    /// 避免每批重新 TLS/LOGIN（QQ 上会导致「正在收信」假死数分钟）。
    ///
    /// # Errors
    ///
    /// 连接/认证/SEARCH/FETCH 失败时返回错误。
    pub async fn search_since_and_fetch_envelopes(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        since_imap_date: &str,
        batch_limit: u32,
        kind: ImapAuthKind,
    ) -> AppResult<(ImapMailboxStatus, Vec<ImapEnvelope>)> {
        self.search_since_and_fetch_envelopes_limited(
            username,
            secret,
            mailbox,
            since_imap_date,
            batch_limit,
            Some(400),
            kind,
        )
        .await
    }

    /// 同 [`Self::search_since_and_fetch_envelopes`]，可自定义 UID 上限。
    ///
    /// `max_uids=None` 表示不截断（历史补拉）；`Some(n)` 只取最新 n 个 UID。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE、SEARCH 或 FETCH 失败时返回错误。
    #[allow(
        clippy::too_many_arguments,
        reason = "IMAP 增量同步参数与协议请求字段一一对应，合并参数会降低调用语义清晰度"
    )]
    pub async fn search_since_and_fetch_envelopes_limited(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        since_imap_date: &str,
        batch_limit: u32,
        max_uids: Option<usize>,
        kind: ImapAuthKind,
    ) -> AppResult<(ImapMailboxStatus, Vec<ImapEnvelope>)> {
        let mut session = self.login(username, secret, kind).await?;
        let mailbox_info = session.examine(mailbox).await.map_err(imap_command_error)?;
        let status = ImapMailboxStatus {
            exists: mailbox_info.exists,
            uid_validity: mailbox_info.uid_validity.map(u64::from),
            uid_next: mailbox_info.uid_next.map(u64::from),
            highest_modseq: mailbox_info.highest_modseq,
        };
        let query = format!("SINCE {since_imap_date}");
        let ids = imap_command_with_deadline("UID SEARCH", session.uid_search(query)).await?;
        let mut uids = ids.into_iter().collect::<Vec<_>>();
        uids.sort_unstable();
        // QQ 等对 SINCE 可能回过大 UID 集；例行同步只取最新一段，避免数十分钟 FETCH。
        if let Some(max) = max_uids.filter(|n| *n > 0)
            && uids.len() > max
        {
            uids = uids.split_off(uids.len() - max);
        }
        let chunk = batch_limit.clamp(1, 200) as usize;
        let mut envelopes = Vec::with_capacity(uids.len());
        for part in uids.chunks(chunk) {
            let uid_set = format_uid_set(part);
            let batch = fetch_envelopes_on_session(&mut session, mailbox, &uid_set).await?;
            envelopes.extend(batch);
        }
        envelopes.sort_by_key(|left| left.uid);
        logout_quietly(session).await;
        Ok((status, envelopes))
    }

    /// **单连接**执行 `UID SEARCH SINCE`，并逐批交付匹配信封。
    ///
    /// 不聚合所有信封，以便调用方在每次 FETCH 后立即提交本地事务。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE、SEARCH、FETCH 或消费者提交失败时返回错误。
    #[allow(clippy::too_many_arguments)]
    pub async fn visit_search_since_envelopes(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        since_imap_date: &str,
        batch_limit: u32,
        max_uids: Option<usize>,
        kind: ImapAuthKind,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<ImapMailboxStatus> {
        let mut session = self.login(username, secret, kind).await?;
        let mailbox_info = imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let status = ImapMailboxStatus {
            exists: mailbox_info.exists,
            uid_validity: mailbox_info.uid_validity.map(u64::from),
            uid_next: mailbox_info.uid_next.map(u64::from),
            highest_modseq: mailbox_info.highest_modseq,
        };
        // 此入口拉取计划由调用方固定为 SINCE；begin 仅作状态校验钩子，忽略指令。
        let _directive = consumer.begin(&status).await?;
        let ids = imap_command_with_deadline(
            "UID SEARCH",
            session.uid_search(format!("SINCE {since_imap_date}")),
        )
        .await?;
        let mut uids = ids.into_iter().collect::<Vec<_>>();
        uids.sort_unstable();
        if let Some(max) = max_uids.filter(|n| *n > 0)
            && uids.len() > max
        {
            uids = uids.split_off(uids.len() - max);
        }
        for part in uids.chunks(batch_limit.clamp(1, 200) as usize) {
            let rows =
                fetch_envelopes_on_session(&mut session, mailbox, &format_uid_set(part)).await?;
            consumer.consume(rows).await?;
        }
        logout_quietly(session).await;
        Ok(status)
    }

    /// **单连接**：按 UID 区间分批拉信封（日常增量，不反复登录）。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 FETCH 失败时返回错误。
    #[allow(
        clippy::too_many_arguments,
        reason = "IMAP 分页参数与协议请求字段一一对应，合并参数会降低调用语义清晰度"
    )]
    pub async fn fetch_uid_range_envelopes_chunked(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        batch_limit: u32,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<ImapEnvelope>> {
        if uid_start == 0 || uid_start > uid_end {
            return Ok(Vec::new());
        }
        let mut session = self.login(username, secret, kind).await?;
        session.examine(mailbox).await.map_err(imap_command_error)?;
        let batch = batch_limit.clamp(1, 200);
        let mut envelopes = Vec::new();
        let mut next = uid_start;
        while next <= uid_end {
            let end = next.saturating_add(batch).saturating_sub(1).min(uid_end);
            let batch_rows =
                fetch_envelopes_on_session(&mut session, mailbox, &format!("{next}:{end}")).await?;
            envelopes.extend(batch_rows);
            if end == u32::MAX {
                break;
            }
            next = end.saturating_add(1);
        }
        envelopes.sort_by_key(|left| left.uid);
        logout_quietly(session).await;
        Ok(envelopes)
    }

    /// **单连接**按 UID 区间读取信封，并把每个小批立即交给消费者。
    ///
    /// 与 `fetch_uid_range_envelopes_chunked` 不同，此方法不会聚合邮箱级
    /// payload；消费者可在两个 FETCH 之间提交数据库事务。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE、FETCH 或消费者提交失败时返回错误。
    #[allow(clippy::too_many_arguments)]
    pub async fn visit_uid_range_envelopes(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        batch_limit: u32,
        kind: ImapAuthKind,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<()> {
        if uid_start == 0 || uid_start > uid_end {
            return Ok(());
        }
        let mut session = self.login(username, secret, kind).await?;
        imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let batch = batch_limit.clamp(1, 200);
        let mut next = uid_start;
        while next <= uid_end {
            let end = next.saturating_add(batch).saturating_sub(1).min(uid_end);
            let rows =
                fetch_envelopes_on_session(&mut session, mailbox, &format!("{next}:{end}")).await?;
            consumer.consume(rows).await?;
            if end == u32::MAX {
                break;
            }
            next = end.saturating_add(1);
        }
        logout_quietly(session).await;
        Ok(())
    }

    /// **单连接**文件夹同步：`EXAMINE` 状态 → `consumer.begin` 决定拉取指令 → 分批交付信封。
    ///
    /// 把「预检状态」与「信封拉取」合并进同一条已认证会话，避免同步一个文件夹
    /// 建立两条 TCP/TLS/LOGIN 连接；`begin` 在首个 FETCH 前执行，可在此时做
    /// UIDVALIDITY 重置等本地动作。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE、SEARCH、FETCH 或消费者钩子失败时返回错误。
    #[allow(clippy::too_many_arguments)]
    pub async fn visit_folder_envelopes(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        kind: ImapAuthKind,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<ImapMailboxStatus> {
        let mut session = self.login(username, secret, kind).await?;
        let mailbox_info = imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let status = ImapMailboxStatus {
            exists: mailbox_info.exists,
            uid_validity: mailbox_info.uid_validity.map(u64::from),
            uid_next: mailbox_info.uid_next.map(u64::from),
            highest_modseq: mailbox_info.highest_modseq,
        };
        let directive = match consumer.begin(&status).await {
            Ok(directive) => directive,
            Err(error) => {
                logout_quietly(session).await;
                return Err(error);
            }
        };
        execute_fetch_directive(
            &mut session,
            mailbox,
            &status,
            batch_limit,
            directive,
            consumer,
            None,
        )
        .await?;
        logout_quietly(session).await;
        Ok(status)
    }
}
