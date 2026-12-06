use super::{
    MailboxStore, Router, State, Uuid, configure_account, folder, isolated_profile, post, soap,
    sync_commands,
};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mailbox_core::{
    Account, AccountStatus, AppConfig, AppPaths, EmailAddress, MessageEnvelope, SpecialUse,
};
use mailbox_storage::BlobStore;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const LEGACY: &str = "Content-Type: text/html; charset=utf-8\r\n\r\n<p>Fixture ����</p>";
const RAW: &[u8] = b"MIME-Version: 1.0\r\nContent-Type: text/html\r\n\r\n<meta charset=gb2312><p>\xd6\xd0\xce\xc4\xd2\xb3\xbd\xc5</p>";

#[derive(Clone, Default)]
struct Fixture {
    calls: Arc<AtomicUsize>,
    move_during_fetch: Option<(AppPaths, Uuid)>,
    withhold_mime: bool,
}

async fn mime(State(fixture): State<Fixture>, headers: HeaderMap, xml: String) -> Response {
    if headers["authorization"]
        .to_str()
        .unwrap()
        .starts_with("NTLM ")
    {
        assert!(xml.is_empty());
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Basic realm=\"fixture\"")],
        )
            .into_response();
    }
    assert!(xml.contains("<m:GetItem"));
    assert!(xml.contains("<t:IncludeMimeContent>true</t:IncludeMimeContent>"));
    assert!(xml.contains(r#"Id="fixture-item""#));
    fixture.calls.fetch_add(1, Ordering::Relaxed);
    if let Some((paths, id)) = fixture.move_during_fetch {
        MailboxStore::open_app_database(&paths)
            .unwrap()
            .set_ews_item_id(id, "moved-item")
            .unwrap();
    }
    let content = if fixture.withhold_mime {
        String::new()
    } else {
        let item = STANDARD.encode(RAW);
        format!("<t:MimeContent>{item}</t:MimeContent>")
    };
    soap(
        "GetItem",
        &format!("<m:Items><t:Message>{content}</t:Message></m:Items>"),
    )
    .into_response()
}

fn seed(
    store: &MailboxStore,
    blobs: &BlobStore,
    account: &Account,
    raw: Option<&[u8]>,
    has_attachment: bool,
) -> Uuid {
    let inbox = folder(store, account, "Inbox", Some(SpecialUse::Inbox), None);
    let envelope = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: inbox.id,
        from: EmailAddress {
            address: "sender@example.test".to_owned(),
            display_name: None,
        },
        subject: "Fixture".to_owned(),
        snippet: "Fixture ����".to_owned(),
        date_epoch: Some(0),
        has_attachment,
        seen: false,
        flagged: false,
        pinned: false,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store.insert_message_envelope(&envelope).unwrap();
    store
        .upsert_search_document_full(account.id, envelope.id, "", "legacyfooter ����", "")
        .unwrap();
    store.set_ews_item_id(envelope.id, "fixture-item").unwrap();
    if let Some(raw) = raw {
        let reference = blobs.put_message_body(envelope.id, raw).unwrap();
        store.set_message_body_ref(envelope.id, &reference).unwrap();
    }
    envelope.id
}

async fn open(id: Uuid) -> sync_commands::ReaderBodyResult {
    sync_commands::message_open_reader(sync_commands::MessageBodyRequestDto {
        message_id: id.to_string(),
        request_id: Some(Uuid::new_v4()),
    })
    .await
    .unwrap()
}

struct Case {
    store: MailboxStore,
    blobs: BlobStore,
    account: Account,
    listener: tokio::net::TcpListener,
}

impl Case {
    async fn new(paths: &AppPaths) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (store, account) = configure_account(paths, listener.local_addr().unwrap());
        let blobs = BlobStore::open_app_blobs(paths).unwrap();
        Self {
            store,
            blobs,
            account,
            listener,
        }
    }

    fn seed(&self, raw: Option<&[u8]>) -> Uuid {
        seed(&self.store, &self.blobs, &self.account, raw, false)
    }

    fn listen(self, fixture: Fixture) -> (MailboxStore, BlobStore, Arc<AtomicUsize>) {
        let Self {
            store,
            blobs,
            listener,
            ..
        } = self;
        let calls = fixture.calls.clone();
        let router = Router::new()
            .route("/EWS/Exchange.asmx", post(mime))
            .with_state(fixture);
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (store, blobs, calls)
    }
}

fn full(result: sync_commands::ReaderBodyResult) -> sync_commands::MessageBodyDto {
    let sync_commands::ReaderBodyResult::Body { body } = result else {
        panic!("expected full body")
    };
    body
}

#[tokio::test]
async fn exchange_reader_repairs_legacy_charset_cache_once() {
    let Some(paths) = isolated_profile(
        "exchange::charset_repair::exchange_reader_repairs_legacy_charset_cache_once",
    ) else {
        return;
    };
    let case = Case::new(&paths).await;
    let id = seed(
        &case.store,
        &case.blobs,
        &case.account,
        Some(LEGACY.as_bytes()),
        true,
    );
    let (store, blobs, calls) = case.listen(Fixture::default());
    assert_eq!(store.search_messages("legacyfooter").unwrap(), [id]);

    for downloaded in [true, false] {
        let body = full(open(id).await);
        assert!(body.text.contains("中文页脚"), "{}", body.text);
        assert_eq!(body.downloaded, downloaded);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
    assert_eq!(store.message_envelope(id).unwrap().snippet, "中文页脚");
    assert_eq!(store.search_messages("页脚").unwrap(), [id]);
    assert!(store.search_messages("legacyfooter").unwrap().is_empty());
    let reference = store.complete_body_state(id).unwrap().reference.unwrap();
    assert_eq!(blobs.read(&reference).unwrap(), RAW);
}

#[tokio::test]
async fn exchange_reader_uses_cached_mime_without_request() {
    let Some(paths) = isolated_profile(
        "exchange::charset_repair::exchange_reader_uses_cached_mime_without_request",
    ) else {
        return;
    };
    let case = Case::new(&paths).await;
    let id = case.seed(Some(RAW));
    let (store, _, calls) = case.listen(Fixture::default());

    let body = full(open(id).await);
    assert!(body.text.contains("中文页脚"));
    assert!(!body.downloaded);
    assert_eq!(store.message_envelope(id).unwrap().snippet, "中文页脚");
    assert_eq!(store.search_messages("页脚").unwrap(), [id]);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[cfg(not(feature = "ui-harness"))]
#[tokio::test]
async fn exchange_reader_concurrent_opens_repair_missing_mime_once() {
    let Some(paths) = isolated_profile(
        "exchange::charset_repair::exchange_reader_concurrent_opens_repair_missing_mime_once",
    ) else {
        return;
    };
    let case = Case::new(&paths).await;
    let id = case.seed(None);
    let (_, _, calls) = case.listen(Fixture::default());
    let (first, second) = tokio::join!(open(id), open(id));
    let first = full(first);
    let second = full(second);
    assert!(first.text.contains("中文页脚"));
    assert_eq!(first.text, second.text);
    assert_ne!(first.downloaded, second.downloaded);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

fn hint(body: &sync_commands::MessageBodyDto, expected: &str) {
    assert!(body.text.contains("����"), "{}", body.text);
    assert_eq!(
        serde_json::to_value(body).unwrap()["charset_repair_failure"],
        expected
    );
}

#[tokio::test]
async fn exchange_reader_skips_refetch_for_read_only_and_inactive_accounts() {
    let Some(paths) = isolated_profile(
        "exchange::charset_repair::exchange_reader_skips_refetch_for_read_only_and_inactive_accounts",
    ) else {
        return;
    };
    let case = Case::new(&paths).await;
    let id = case.seed(Some(LEGACY.as_bytes()));
    let owner = case.account.clone();
    let (store, _, calls) = case.listen(Fixture::default());
    let mut config = AppConfig::load_from_paths(&paths).unwrap();
    config.account_policies.insert(
        owner.email,
        super::request(serde_json::json!({"read_only": true})),
    );
    config.save_to_paths(&paths).unwrap();
    hint(&full(open(id).await), "read_only");

    config.account_policies.clear();
    config.save_to_paths(&paths).unwrap();
    store
        .update_account_status(owner.id, AccountStatus::Disabled)
        .unwrap();
    hint(&full(open(id).await), "account_unavailable");
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[cfg(feature = "ui-harness")]
#[tokio::test]
async fn exchange_reader_skips_refetch_when_offline() {
    let Some(paths) =
        isolated_profile("exchange::charset_repair::exchange_reader_skips_refetch_when_offline")
    else {
        return;
    };
    mailbox_service::ui_harness::AppSecretStore::install().unwrap();
    let case = Case::new(&paths).await;
    let id = case.seed(None);
    let (_, _, calls) = case.listen(Fixture::default());
    hint(&full(open(id).await), "offline");
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn exchange_reader_rejects_stale_item_id_during_charset_refetch() {
    let Some(paths) = isolated_profile(
        "exchange::charset_repair::exchange_reader_rejects_stale_item_id_during_charset_refetch",
    ) else {
        return;
    };
    let case = Case::new(&paths).await;
    let id = case.seed(Some(LEGACY.as_bytes()));
    let before = case.store.complete_body_state(id).unwrap().reference;
    let (store, blobs, calls) = case.listen(Fixture {
        move_during_fetch: Some((paths, id)),
        ..Fixture::default()
    });
    hint(&full(open(id).await), "failed");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let after = store.complete_body_state(id).unwrap();
    assert_eq!(after.ews_item_id.as_deref(), Some("moved-item"));
    assert_eq!(after.reference, before);
    assert_eq!(
        blobs.read(after.reference.as_deref().unwrap()).unwrap(),
        LEGACY.as_bytes()
    );
    assert_eq!(store.message_envelope(id).unwrap().snippet, "Fixture ����");
    assert!(store.search_messages("页脚").unwrap().is_empty());
}

#[tokio::test]
async fn exchange_reader_backs_off_after_failed_charset_refetch() {
    let Some(paths) = isolated_profile(
        "exchange::charset_repair::exchange_reader_backs_off_after_failed_charset_refetch",
    ) else {
        return;
    };
    let case = Case::new(&paths).await;
    let id = case.seed(Some(LEGACY.as_bytes()));
    let (_, _, calls) = case.listen(Fixture {
        withhold_mime: true,
        ..Fixture::default()
    });
    hint(&full(open(id).await), "failed");
    hint(&full(open(id).await), "retry_later");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}
