use super::*;
use crate::{
    platform::AppHost,
    tests::{account_for_test, attach_rfc822_body, folder_for_test, message_for_test},
};
use mailbox_core::{Identity, SpecialUse};
use mailbox_storage::MailboxStore;

const FIXTURE_FLAG: &str = "MAILBOX_AGENT_API_TEST_PROFILE";

#[test]
fn api_uses_real_mailbox_storage_in_an_isolated_process() {
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join(".agent-api-test"), b"isolated").unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "agent_api::transport::profile_tests::isolated_mailbox_fixture",
            "--nocapture",
            "--ignored",
        ])
        .env("USERPROFILE", profile.path())
        .env(FIXTURE_FLAG, profile.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

async fn dispatch(listener: &Listener, method: &str, params: Value) -> Reply {
    methods::dispatch(&listener.api, methods::find(method).unwrap(), params).await
}

#[tokio::test]
#[ignore = "由隔离服务用例以临时 USERPROFILE 启动"]
#[allow(clippy::too_many_lines, reason = "用同一隔离资料逐项验证真实邮件操作")]
async fn isolated_mailbox_fixture() {
    let root = std::env::var_os(FIXTURE_FLAG)
        .map(PathBuf::from)
        .expect("isolated test launcher");
    assert!(root.join(".agent-api-test").is_file());
    let paths = AppPaths::default_paths().unwrap();
    assert_eq!(paths, AppPaths::from_home_dir(&root));
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = account_for_test("owner@example.test");
    store.insert_account(&account).unwrap();
    let inbox = folder_for_test(account.id, "INBOX", SpecialUse::Inbox);
    let drafts = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let trash = folder_for_test(account.id, "Trash", SpecialUse::Trash);
    for folder in [&inbox, &drafts, &archive, &trash] {
        store.insert_folder(folder).unwrap();
    }
    store
        .insert_identity(&Identity {
            id: Uuid::new_v4(),
            account_id: account.id,
            display_name: "Owner".into(),
            reply_to: None,
            signature_id: None,
            is_default: true,
        })
        .unwrap();
    let mut envelope = message_for_test(account.id, inbox.id, "Agent fixture");
    envelope.rfc_message_id = Some("<original@example.test>".into());
    envelope.has_attachment = true;
    envelope.date_epoch = Some(100);
    store.insert_message_envelope(&envelope).unwrap();
    attach_rfc822_body(
        &store,
        &paths,
        envelope.id,
        concat!(
            "From: Alice <alice@example.com>\r\nTo: owner@example.test\r\n",
            "Reply-To: reply@example.test\r\nSubject: Agent fixture\r\n",
            "Message-ID: <original@example.test>\r\nMIME-Version: 1.0\r\n",
            "Content-Type: multipart/mixed; boundary=x\r\n\r\n",
            "--x\r\nContent-Type: text/plain\r\n\r\nHello from the fixture.\r\n",
            "--x\r\nContent-Type: text/plain; name=note.txt\r\n",
            "Content-Disposition: attachment; filename=note.txt\r\n\r\nAttachment text\r\n--x--\r\n"
        ),
    );
    let mut seen = message_for_test(account.id, inbox.id, "Already read");
    seen.seen = true;
    seen.date_epoch = Some(200);
    store.insert_message_envelope(&seen).unwrap();
    let listener = Listener::start(paths.clone(), AppHost::headless(), false).unwrap();
    let accounts = dispatch(&listener, "accounts.list", json!({}))
        .await
        .unwrap();
    assert_eq!(accounts[0]["address"], "owner@example.test");
    let folders = dispatch(
        &listener,
        "folders.list",
        json!({"accountId":account.id,"locale":"en-US"}),
    )
    .await
    .unwrap();
    assert!(
        folders
            .as_array()
            .unwrap()
            .iter()
            .any(|folder| folder["displayName"] == "Inbox" && folder["unread"] == 1)
    );
    let unread = dispatch(
        &listener,
        "messages.list",
        json!({"unified":true,"unreadOnly":true,"limit":1}),
    )
    .await
    .unwrap();
    assert_eq!(unread[0]["id"], envelope.id.to_string());
    let hits = dispatch(
        &listener,
        "messages.search",
        json!({"query":"subject:fixture","accountId":account.id}),
    )
    .await
    .unwrap();
    assert_eq!(hits[0]["id"], envelope.id.to_string());
    let thread = dispatch(
        &listener,
        "messages.thread",
        json!({"threadId":unread[0]["threadId"]}),
    )
    .await
    .unwrap();
    assert!(
        thread
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == envelope.id.to_string())
    );
    for (format, key) in [("both", "text"), ("html", "html")] {
        let body = dispatch(
            &listener,
            "messages.get",
            json!({"messageId":envelope.id,"format":format,"maxChars":5}),
        )
        .await
        .unwrap();
        assert!(
            body[key]
                .as_str()
                .is_some_and(|text| text.chars().count() == 5)
        );
        assert_eq!(body["truncated"], true);
        assert_eq!(body["attachments"][0]["filename"], "note.txt");
    }
    assert!(!store.message_envelope(envelope.id).unwrap().seen);
    let path = root.join("note.txt");
    let params = json!({"messageId":envelope.id,"attachmentId":0,"path":path});
    dispatch(&listener, "attachments.save", params.clone())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap().trim(),
        "Attachment text"
    );
    std::fs::write(&path, "keep").unwrap();
    assert!(
        dispatch(&listener, "attachments.save", params)
            .await
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
    let draft = dispatch(
        &listener,
        "drafts.save",
        json!({
            "accountId":account.id,"replyToMessageId":envelope.id,"textBody":"My reply",
        }),
    )
    .await
    .unwrap();
    let draft_id = Uuid::parse_str(draft["draftId"].as_str().unwrap()).unwrap();
    let doc = crate::rebuild_outbound_from_draft(&store, &paths, draft_id).unwrap();
    assert_eq!(doc.to[0].address, "reply@example.test");
    assert!(doc.text_body.contains("> Hello from the fixture."));
    assert!(
        doc.extra_headers
            .iter()
            .any(|(key, value)| key == "In-Reply-To" && value == "<original@example.test>")
    );
    let mut events = listener.api.host.subscribe();
    let save = async {
        tokio::join!(
            dispatch(
                &listener,
                "messages.send",
                json!({"draftId":draft_id,"requestId":"save-fixture-draft"})
            ),
            async {
                loop {
                    if let AppEvent::AgentConfirmRequested(id) = events.recv().await.unwrap() {
                        assert!(
                            listener.resolve(id, crate::agent_api::ConfirmationDecision::SaveDraft)
                        );
                        break;
                    }
                }
            }
        )
    };
    let (save_confirmation, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), save)
        .await
        .unwrap();
    assert_eq!(save_confirmation.unwrap()["status"], "saved_draft");
    let updated = dispatch(
        &listener,
        "drafts.save",
        json!({"draftId":draft_id,"subject":"Updated"}),
    )
    .await
    .unwrap();
    assert_eq!(updated["draftId"], draft_id.to_string());
    assert_eq!(
        dispatch(&listener, "drafts.list", json!({})).await.unwrap()[0]["subject"],
        "Updated"
    );
    assert_eq!(
        dispatch(
            &listener,
            "messages.mark",
            json!({"messageIds":[envelope.id],"flagged":true})
        )
        .await
        .unwrap()[0]["ok"],
        true
    );
    assert!(store.message_envelope(envelope.id).unwrap().flagged);
    assert_eq!(
        dispatch(
            &listener,
            "messages.label",
            json!({"messageIds":[envelope.id],"add":["new"]})
        )
        .await
        .unwrap()[0]["ok"],
        true
    );
    assert_eq!(store.message_labels(envelope.id).unwrap(), ["new"]);
    assert_eq!(
        dispatch(
            &listener,
            "messages.move",
            json!({"messageIds":[envelope.id],"targetFolderId":trash.id})
        )
        .await
        .unwrap_err()
        .code,
        "CONFIRMATION_REQUIRED"
    );
    assert_eq!(
        dispatch(
            &listener,
            "messages.archive",
            json!({"messageIds":[envelope.id]})
        )
        .await
        .unwrap()[0]["ok"],
        true
    );
    assert_eq!(
        store.message_envelope(envelope.id).unwrap().folder_id,
        archive.id
    );
    assert_eq!(
        dispatch(
            &listener,
            "messages.move",
            json!({"messageIds":[envelope.id],"targetFolderId":inbox.id})
        )
        .await
        .unwrap()[0]["ok"],
        true
    );
    let (removed, ()) = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        tokio::join!(
            dispatch(
                &listener,
                "messages.delete",
                json!({"messageIds":[envelope.id]})
            ),
            decide(&listener, crate::agent_api::ConfirmationDecision::Approve),
        )
    })
    .await
    .unwrap();
    assert_eq!(removed.unwrap()["items"][0]["ok"], true);
    assert_eq!(
        store.message_envelope(envelope.id).unwrap().folder_id,
        trash.id
    );

    let blocked_send = async {
        tokio::join!(
            dispatch(
                &listener,
                "messages.send",
                json!({"draftId":draft_id,"requestId":"disabled-fixture-account"})
            ),
            async {
                let mut events = listener.api.host.subscribe();
                loop {
                    if let AppEvent::AgentConfirmRequested(id) = events.recv().await.unwrap() {
                        store
                            .update_account_status(
                                account.id,
                                mailbox_core::AccountStatus::Disabled,
                            )
                            .unwrap();
                        assert!(
                            listener.resolve(id, crate::agent_api::ConfirmationDecision::Approve)
                        );
                        break;
                    }
                }
            },
        )
    };
    let (denied, ()) = tokio::time::timeout(std::time::Duration::from_secs(8), blocked_send)
        .await
        .unwrap();
    assert!(denied.is_err());
    drop(listener);
    desktop_lifecycle(&root, &paths).await;
}

async fn decide(listener: &Listener, decision: crate::agent_api::ConfirmationDecision) {
    let mut events = listener.api.host.subscribe();
    loop {
        if let AppEvent::AgentConfirmRequested(id) = events.recv().await.unwrap() {
            assert!(listener.resolve(id, decision));
            break;
        }
    }
}

async fn desktop_lifecycle(root: &Path, paths: &AppPaths) {
    use crate::agent_api;
    let own_skill = root.join("custom");
    std::fs::create_dir(&own_skill).unwrap();
    agent_api::skills::set_custom(&own_skill, true).unwrap();
    assert_eq!(
        agent_api::skills::SkillManager::current()
            .unwrap()
            .targets()[0]
            .path,
        own_skill
    );
    agent_api::skills::set_custom(&own_skill, false).unwrap();
    assert!(
        agent_api::skills::SkillManager::current()
            .unwrap()
            .targets()
            .is_empty()
    );
    assert!(agent_api::skills::set_custom(Path::new("relative"), true).is_err());
    assert_eq!(agent_api::cli_path().file_stem().unwrap(), "mailbox-agent");

    agent_api::initialize(AppHost::headless(), false);
    assert_eq!(agent_api::status(), (false, None));
    assert!(agent_api::rotate_token().is_err());
    agent_api::set_enabled(true).unwrap();
    let port = agent_api::status().1.unwrap();
    let endpoint = endpoint_path(paths);
    let before = std::fs::read(&endpoint).unwrap();
    agent_api::rotate_token().unwrap();
    assert_ne!(before, std::fs::read(&endpoint).unwrap());

    let api = lock(agent_api::desktop())
        .listener
        .as_ref()
        .unwrap()
        .api
        .clone();
    let token = lock(&api.token).clone();
    for index in 0..201 {
        let method = if index == 200 { "missing" } else { "methods" };
        let req = Request::builder()
            .header(header::HOST, format!("localhost:{port}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(json!({"method":method}).to_string()))
            .unwrap();
        assert_eq!(call(State(api.clone()), req).await.status(), StatusCode::OK);
    }
    let audit = agent_api::audit();
    assert_eq!(audit.len(), 200);
    assert_eq!(audit[0].error_code, Some("METHOD_NOT_FOUND"));
    assert_eq!(audit[1].method, "methods");
    assert!(audit[1].ok);
    agent_api::on_lock();
    assert!(agent_api::pending_confirmation().is_none());
    assert!(!agent_api::resolve(
        Uuid::nil(),
        crate::agent_api::ConfirmationDecision::Approve
    ));
    agent_api::set_enabled(false).unwrap();
    assert!(!endpoint.exists());
    agent_api::shutdown();
}
