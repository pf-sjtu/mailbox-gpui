use super::*;

#[async_trait]
impl ImapSource for AsyncImapClient {
    async fn examine(&self, auth: &ImapAuth<'_>, mailbox: &str) -> AppResult<ImapMailboxStatus> {
        self.examine_mailbox(auth.username, auth.secret, mailbox, auth.secret_kind)
            .await
    }

    async fn fetch_uid_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
    ) -> AppResult<Vec<ImapEnvelope>> {
        self.fetch_uid_envelopes(
            auth.username,
            auth.secret,
            mailbox,
            uid_start,
            uid_end,
            auth.secret_kind,
        )
        .await
    }

    async fn fetch_uid_envelope_batch(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
    ) -> AppResult<Vec<ImapEnvelope>> {
        self.fetch_uid_envelopes(
            auth.username,
            auth.secret,
            mailbox,
            uid_start,
            uid_end,
            auth.secret_kind,
        )
        .await
    }

    async fn fetch_uid_list_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uids: &[u32],
    ) -> AppResult<Vec<ImapEnvelope>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let uid_set = format_uid_set(uids);
        self.fetch_uid_set_envelopes(
            auth.username,
            auth.secret,
            mailbox,
            &uid_set,
            auth.secret_kind,
        )
        .await
    }

    async fn uid_search_since(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        since_imap_date: &str,
    ) -> AppResult<Vec<u32>> {
        self.uid_search_since(
            auth.username,
            auth.secret,
            mailbox,
            since_imap_date,
            auth.secret_kind,
        )
        .await
    }

    async fn fetch_uid_flags(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        changed_since: Option<u64>,
    ) -> AppResult<Vec<ImapUidFlags>> {
        self.fetch_uid_flags(
            auth.username,
            auth.secret,
            mailbox,
            uid_start,
            uid_end,
            changed_since,
            auth.secret_kind,
        )
        .await
    }

    async fn fetch_uid_list_flags(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uids: &[u32],
        changed_since: Option<u64>,
    ) -> AppResult<Vec<ImapUidFlags>> {
        self.fetch_uid_list_flags_chunked(
            auth.username,
            auth.secret,
            mailbox,
            uids,
            changed_since,
            200,
            auth.secret_kind,
        )
        .await
    }

    async fn search_since_and_fetch_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        since_imap_date: &str,
        batch_limit: u32,
        max_uids: Option<usize>,
    ) -> AppResult<(ImapMailboxStatus, Vec<ImapEnvelope>)> {
        self.search_since_and_fetch_envelopes_limited(
            auth.username,
            auth.secret,
            mailbox,
            since_imap_date,
            batch_limit,
            max_uids,
            auth.secret_kind,
        )
        .await
    }

    async fn fetch_uid_range_envelopes_chunked(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        batch_limit: u32,
    ) -> AppResult<Vec<ImapEnvelope>> {
        self.fetch_uid_range_envelopes_chunked(
            auth.username,
            auth.secret,
            mailbox,
            uid_start,
            uid_end,
            batch_limit,
            auth.secret_kind,
        )
        .await
    }

    async fn visit_uid_range_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<()> {
        self.visit_uid_range_envelopes(
            auth.username,
            auth.secret,
            mailbox,
            uid_start,
            uid_end,
            batch_limit,
            auth.secret_kind,
            consumer,
        )
        .await
    }

    async fn visit_search_since_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        since_imap_date: &str,
        batch_limit: u32,
        max_uids: Option<usize>,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<ImapMailboxStatus> {
        self.visit_search_since_envelopes(
            auth.username,
            auth.secret,
            mailbox,
            since_imap_date,
            batch_limit,
            max_uids,
            auth.secret_kind,
            consumer,
        )
        .await
    }

    async fn visit_folder_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<ImapMailboxStatus> {
        // 生产实现：单连接 EXAMINE+拉取（见 AsyncImapClient::visit_folder_envelopes）。
        AsyncImapClient::visit_folder_envelopes(
            self,
            auth.username,
            auth.secret,
            mailbox,
            auth.secret_kind,
            batch_limit,
            consumer,
        )
        .await
    }

    async fn visit_folder_cycle(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<FolderCycleOutcome> {
        // 生产实现：单会话 EXAMINE+信封+FLAGS 对账回拉（见 AsyncImapClient::visit_folder_cycle）。
        AsyncImapClient::visit_folder_cycle(
            self,
            auth.username,
            auth.secret,
            mailbox,
            auth.secret_kind,
            batch_limit,
            consumer,
        )
        .await
    }

    async fn reconcile_uid_list_flags(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uids: &[u32],
        changed_since: Option<u64>,
        batch_limit: u32,
    ) -> AppResult<(Vec<ImapUidFlags>, Option<Vec<ImapUidFlags>>)> {
        AsyncImapClient::reconcile_uid_list_flags(
            self,
            auth.username,
            auth.secret,
            mailbox,
            uids,
            changed_since,
            batch_limit,
            auth.secret_kind,
        )
        .await
    }
}
