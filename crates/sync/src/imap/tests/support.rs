use super::*;
use mailbox_backends::ImapTextBodyFetch;

pub(crate) struct FakeImapSource {
    pub(crate) status: ImapMailboxStatus,
    pub(crate) envelopes: Vec<ImapEnvelope>,
    pub(crate) flags: Vec<ImapUidFlags>,
    pub(crate) ranges: Mutex<Vec<(u32, u32)>>,
    pub(crate) history_fetches: Mutex<Vec<Vec<u32>>>,
    pub(crate) flag_ranges: Mutex<Vec<(u32, u32, Option<u64>)>>,
}

#[derive(Clone, Default)]
pub(crate) struct FakeBackendSource {
    pub(crate) body: Arc<Mutex<Vec<u8>>>,
    pub(crate) body_requests: Arc<Mutex<Vec<BodyRequest>>>,
    pub(crate) flag_requests: Arc<Mutex<Vec<FlagRequest>>>,
    pub(crate) move_requests: Arc<Mutex<Vec<MoveRequest>>>,
    pub(crate) move_new_uid: Arc<Mutex<Option<(u32, u64)>>>,
    remote_validities: Arc<Mutex<HashMap<String, u64>>>,
    body_remap: Arc<Mutex<Option<BodyRemap>>>,
}

type BodyRequest = (String, u32, u64);
type FlagRequest = (String, u32, String, bool, u64);
type MoveRequest = (String, u32, String);

struct BodyRemap {
    store: Arc<Mutex<MailboxStore>>,
    mapping: ImapMessageUid,
}

fn cloned<T: Clone>(lock: &Mutex<T>) -> T {
    lock.lock().expect("test lock").clone()
}

impl FakeBackendSource {
    pub(crate) fn set_body_bytes(&self, body: &[u8]) {
        *self.body.lock().expect("body lock") = body.to_vec();
    }

    pub(crate) fn body_requests(&self) -> Vec<BodyRequest> {
        cloned(&self.body_requests)
    }

    pub(crate) fn flag_requests(&self) -> Vec<FlagRequest> {
        cloned(&self.flag_requests)
    }

    pub(crate) fn move_requests(&self) -> Vec<MoveRequest> {
        cloned(&self.move_requests)
    }

    pub(crate) fn set_move_new_uid(&self, uid: u32, uid_validity: u64) {
        *self.move_new_uid.lock().expect("move uid lock") = Some((uid, uid_validity));
    }

    pub(crate) fn set_remote_uid_validity(&self, mailbox: &str, uid_validity: u64) {
        self.remote_validities
            .lock()
            .unwrap()
            .insert(mailbox.to_owned(), uid_validity);
    }

    pub(crate) fn remap_during_body_fetch(
        &self,
        store: Arc<Mutex<MailboxStore>>,
        mapping: ImapMessageUid,
    ) {
        *self.body_remap.lock().unwrap() = Some(BodyRemap { store, mapping });
    }

    fn verify_uid_validity(&self, mailbox: &str, expected: u64) -> AppResult<()> {
        if self
            .remote_validities
            .lock()
            .unwrap()
            .get(mailbox)
            .is_some_and(|actual| *actual != expected)
        {
            return Err(AppError::Network {
                code: "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC".to_owned(),
                message: "fixture UIDVALIDITY has changed".to_owned(),
                retryable: true,
            });
        }
        Ok(())
    }
}

#[async_trait]
impl ImapBackendSource for FakeBackendSource {
    async fn fetch_message_body(
        &self,
        _auth: &ImapBackendAuth,
        mailbox: &str,
        uid: u32,
        expected_uid_validity: u64,
    ) -> AppResult<Vec<u8>> {
        self.verify_uid_validity(mailbox, expected_uid_validity)?;
        self.body_requests
            .lock()
            .expect("body requests lock")
            .push((mailbox.to_owned(), uid, expected_uid_validity));
        if let Some(remap) = self.body_remap.lock().unwrap().take() {
            remap
                .store
                .lock()
                .unwrap()
                .upsert_imap_message_uid(&remap.mapping)?;
        }
        Ok(self.body.lock().expect("body lock").clone())
    }

    async fn set_flag(
        &self,
        _auth: &ImapBackendAuth,
        mailbox: &str,
        uid: u32,
        flag: &str,
        enabled: bool,
        expected_uid_validity: u64,
    ) -> AppResult<()> {
        self.verify_uid_validity(mailbox, expected_uid_validity)?;
        self.flag_requests
            .lock()
            .expect("flag requests lock")
            .push((
                mailbox.to_owned(),
                uid,
                flag.to_owned(),
                enabled,
                expected_uid_validity,
            ));
        Ok(())
    }

    async fn fetch_text_bodies(
        &self,
        _auth: &ImapBackendAuth,
        mailbox: &str,
        uids: &[u32],
        expected_uid_validity: u64,
    ) -> AppResult<Vec<ImapTextBodyFetch>> {
        self.verify_uid_validity(mailbox, expected_uid_validity)?;
        Ok(uids
            .iter()
            .map(|uid| ImapTextBodyFetch {
                uid: *uid,
                wire_size: None,
                raw: Some(b"remote text".to_vec()),
                partial: true,
                has_attachment: false,
                error: None,
            })
            .collect())
    }

    async fn move_uid_message(
        &self,
        _auth: &ImapBackendAuth,
        source_mailbox: &str,
        uid: u32,
        target_mailbox: &str,
    ) -> AppResult<ImapMoveOutcome> {
        self.move_requests
            .lock()
            .expect("move requests lock")
            .push((source_mailbox.to_owned(), uid, target_mailbox.to_owned()));
        let mapped = *self.move_new_uid.lock().expect("move uid lock");
        Ok(ImapMoveOutcome {
            method: mailbox_backends::ImapMoveMethod::UidMove,
            new_uid: mapped.map(|(uid, _)| u64::from(uid)),
            uid_validity: mapped.map(|(_, validity)| validity),
        })
    }
}

impl FakeImapSource {
    pub(crate) fn new(status: ImapMailboxStatus, envelopes: Vec<ImapEnvelope>) -> Self {
        Self {
            status,
            envelopes,
            flags: Vec::new(),
            ranges: Mutex::new(Vec::new()),
            history_fetches: Mutex::new(Vec::new()),
            flag_ranges: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn with_flags(status: ImapMailboxStatus, flags: Vec<ImapUidFlags>) -> Self {
        Self {
            status,
            envelopes: Vec::new(),
            flags,
            ranges: Mutex::new(Vec::new()),
            history_fetches: Mutex::new(Vec::new()),
            flag_ranges: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn ranges(&self) -> Vec<(u32, u32)> {
        self.ranges.lock().expect("ranges lock").clone()
    }

    pub(crate) fn flag_ranges(&self) -> Vec<(u32, u32, Option<u64>)> {
        self.flag_ranges.lock().expect("flag ranges lock").clone()
    }
}

#[async_trait]
impl ImapSource for FakeImapSource {
    async fn examine(&self, _auth: &ImapAuth<'_>, _mailbox: &str) -> AppResult<ImapMailboxStatus> {
        Ok(self.status.clone())
    }

    async fn fetch_uid_envelopes(
        &self,
        _auth: &ImapAuth<'_>,
        _mailbox: &str,
        uid_start: u32,
        uid_end: u32,
    ) -> AppResult<Vec<ImapEnvelope>> {
        self.ranges
            .lock()
            .expect("ranges lock")
            .push((uid_start, uid_end));
        Ok(self
            .envelopes
            .iter()
            .filter(|envelope| envelope.uid >= uid_start && envelope.uid <= uid_end)
            .cloned()
            .collect())
    }

    async fn fetch_uid_list_envelopes(
        &self,
        _auth: &ImapAuth<'_>,
        _mailbox: &str,
        uids: &[u32],
    ) -> AppResult<Vec<ImapEnvelope>> {
        self.history_fetches
            .lock()
            .expect("history fetches")
            .push(uids.to_vec());
        let set: HashSet<u32> = uids.iter().copied().collect();
        Ok(self
            .envelopes
            .iter()
            .filter(|envelope| set.contains(&envelope.uid))
            .cloned()
            .collect())
    }

    async fn uid_search_since(
        &self,
        _auth: &ImapAuth<'_>,
        _mailbox: &str,
        _since_imap_date: &str,
    ) -> AppResult<Vec<u32>> {
        // Fake：有 date 则按「近似」返回全部信封 UID（测试不依赖真实日历）。
        Ok(self.envelopes.iter().map(|e| e.uid).collect())
    }

    async fn fetch_uid_flags(
        &self,
        _auth: &ImapAuth<'_>,
        _mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        changed_since: Option<u64>,
    ) -> AppResult<Vec<ImapUidFlags>> {
        self.flag_ranges.lock().expect("flag ranges lock").push((
            uid_start,
            uid_end,
            changed_since,
        ));
        Ok(self
            .flags
            .iter()
            .filter(|flags| flags.uid >= uid_start && flags.uid <= uid_end)
            .cloned()
            .collect())
    }

    async fn fetch_uid_list_flags(
        &self,
        _auth: &ImapAuth<'_>,
        _mailbox: &str,
        uids: &[u32],
        changed_since: Option<u64>,
    ) -> AppResult<Vec<ImapUidFlags>> {
        if let (Some(&lo), Some(&hi)) = (uids.iter().min(), uids.iter().max()) {
            self.flag_ranges
                .lock()
                .expect("flag ranges lock")
                .push((lo, hi, changed_since));
        }
        let set: HashSet<u32> = uids.iter().copied().collect();
        Ok(self
            .flags
            .iter()
            .filter(|flags| set.contains(&flags.uid))
            .cloned()
            .collect())
    }

    async fn search_since_and_fetch_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        since_imap_date: &str,
        _batch_limit: u32,
        max_uids: Option<usize>,
    ) -> AppResult<(ImapMailboxStatus, Vec<ImapEnvelope>)> {
        let status = self.examine(auth, mailbox).await?;
        let mut uids = self
            .uid_search_since(auth, mailbox, since_imap_date)
            .await?;
        uids.sort_unstable();
        if let Some(max) = max_uids.filter(|n| *n > 0)
            && uids.len() > max
        {
            uids = uids.split_off(uids.len() - max);
        }
        let envelopes = self.fetch_uid_list_envelopes(auth, mailbox, &uids).await?;
        Ok((status, envelopes))
    }

    async fn fetch_uid_range_envelopes_chunked(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        batch_limit: u32,
    ) -> AppResult<Vec<ImapEnvelope>> {
        let mut all = Vec::new();
        let mut next = uid_start;
        while next <= uid_end {
            let end = next
                .saturating_add(batch_limit)
                .saturating_sub(1)
                .min(uid_end);
            all.extend(self.fetch_uid_envelopes(auth, mailbox, next, end).await?);
            if end == u32::MAX {
                break;
            }
            next = end.saturating_add(1);
        }
        Ok(all)
    }
}

pub(crate) fn seed_account_folder(store: &MailboxStore) -> (Account, Folder) {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    (account, folder)
}

pub(crate) fn request(
    account_id: AccountId,
    folder: &Folder,
    batch_limit: u32,
) -> ImapFolderSyncRequest<'_> {
    ImapFolderSyncRequest {
        account_id,
        folder,
        auth: ImapAuth {
            username: "user@example.com",
            secret: "secret",
            secret_kind: ImapAuthKind::Password,
        },
        batch_limit,
        initial_lookback_days: None,
        blob_dir: None,
        history_backfill: false,
        cancelled: None,
    }
}

pub(crate) fn backend(
    account_id: AccountId,
    store: MailboxStore,
    source: FakeBackendSource,
) -> ImapMailboxBackend {
    ImapMailboxBackend::new(
        account_id,
        Arc::new(Mutex::new(store)),
        Arc::new(source),
        ImapBackendAuth {
            username: "user@example.com".to_owned(),
            secret: "secret".to_owned(),
            secret_kind: ImapAuthKind::Password,
        },
    )
}

pub(crate) fn seed_message_mapping(
    store: &MailboxStore,
    account_id: AccountId,
    folder_id: mailbox_core::FolderId,
    uid: u32,
) -> MessageId {
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: None,
            address: "sender@example.com".to_owned(),
        },
        subject: "mapped".to_owned(),
        snippet: "mapped".to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: None,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .upsert_imap_message_uid(&ImapMessageUid {
            account_id,
            folder_id,
            message_id: message.id,
            uid_validity: 9,
            uid,
        })
        .expect("mapping inserts");
    message.id
}

pub(crate) fn envelope(mailbox: &str, uid: u32, subject: &str) -> ImapEnvelope {
    ImapEnvelope {
        mailbox: mailbox.to_owned(),
        uid,
        seen: false,
        flagged: false,
        subject: Some(subject.to_owned()),
        from_display_name: None,
        from_address: None,
        has_attachment: false,
        wire_size: None,
        date_epoch: None,
        rfc_message_id: None,
        in_reply_to: None,
    }
}

pub(crate) fn uid_flags(mailbox: &str, uid: u32, seen: bool, flagged: bool) -> ImapUidFlags {
    ImapUidFlags {
        mailbox: mailbox.to_owned(),
        uid,
        seen,
        flagged,
    }
}
