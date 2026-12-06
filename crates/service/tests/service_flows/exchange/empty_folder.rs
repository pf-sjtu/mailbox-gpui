use super::{
    Arc, Mutex, Router, State, StatusCode, configure_account, isolated_profile, post, soap,
};
use mailbox_backends::ews::{EwsAuth, EwsClient, EwsConnectionConfig};

async fn fixture(
    State(requests): State<Arc<Mutex<Vec<String>>>>,
    xml: String,
) -> (StatusCode, String) {
    if xml.trim().is_empty() {
        return (StatusCode::UNAUTHORIZED, String::new());
    }
    if xml.contains("<m:GetFolder>") {
        let mut requests = requests.lock().unwrap();
        let previous = requests.iter().filter(|request| *request == &xml).count();
        let root_requested = xml.contains(r#"Id="msgfolderroot""#);
        let ids = [
            "renamed",
            "moved",
            "removed",
            "changed-count",
            "missing-count",
            "deleteditems",
            "junkemail",
        ];
        let id = ids
            .into_iter()
            .find(|id| xml.contains(&format!("Id=\"{id}\"")))
            .unwrap_or("folder&amp;trash");
        let shape = if id == "removed" && previous > 0 {
            soap("GetFolder", "")
                .replace(r#"ResponseClass="Success""#, r#"ResponseClass="Error""#)
                .replace("NoError", "ErrorFolderNotFound")
        } else {
            let name = if id == "renamed" && previous > 0 {
                "Old Trash Renamed"
            } else {
                "Trash"
            };
            let parent = if id == "moved" && previous > 0 {
                "different-parent"
            } else {
                "mail-root"
            };
            let root = if root_requested {
                r#"<t:Folder><t:FolderId Id="mail-root"/><t:DisplayName>Mailbox Root</t:DisplayName></t:Folder>"#
            } else {
                ""
            };
            let count = match (id, previous) {
                ("missing-count", _) => "",
                ("changed-count", 1..) => "<t:TotalCount>4</t:TotalCount>",
                _ => "<t:TotalCount>3</t:TotalCount>",
            };
            soap(
                "GetFolder",
                &format!(
                    r#"<m:Folders><t:Folder><t:FolderId Id="{id}"/><t:DisplayName>{name}</t:DisplayName><t:ParentFolderId Id="{parent}"/>{count}</t:Folder>{root}</m:Folders>"#,
                ),
            )
        };
        requests.push(xml);
        return (StatusCode::OK, shape);
    }
    let move_folder = xml.contains("<m:MoveFolder>");
    let success = if move_folder {
        xml.contains(r#"Id="allowed-parent""#)
    } else {
        [
            "deleteditems",
            "folder&amp;trash",
            "renamed",
            "moved",
            "removed",
        ]
        .iter()
        .any(|id| xml.contains(&format!("Id=\"{id}\"")))
    };
    requests.lock().unwrap().push(xml);
    let response = soap(
        if move_folder {
            "MoveFolder"
        } else {
            "EmptyFolder"
        },
        "",
    );
    (
        StatusCode::OK,
        if success {
            response
        } else {
            response
                .replace(r#"ResponseClass="Success""#, r#"ResponseClass="Error""#)
                .replace("NoError", "ErrorAccessDenied")
        },
    )
}

#[tokio::test]
async fn ews_explicit_empty_role_rechecks_rename_move_and_removal_before_writing() {
    use super::{AppHost, SpecialUse, folder, message};
    use mailbox_service::message::{messages_empty_folder, messages_prepare_empty_folder};
    let Some(paths) = isolated_profile(
        "exchange::empty_folder::ews_explicit_empty_role_rechecks_rename_move_and_removal_before_writing",
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(fixture))
        .with_state(requests.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    mailbox_service::start_services(AppHost::headless(), true);
    for (remote, accepted) in [
        ("renamed", false),
        ("moved", false),
        ("removed", false),
        ("folder&trash", true),
        ("changed-count", false),
        ("missing-count", false),
    ] {
        let mut chosen = folder(&store, &owner, &format!("ews:{remote}"), None, None);
        chosen.name = "Trash".to_owned();
        store.upsert_folder(&chosen).unwrap();
        let cached = message(&store, &chosen, "Empty folder identity fixture", 100);
        mailbox_service::folder::folder_set_empty_role(
            chosen.id.to_string(),
            Some(SpecialUse::Trash),
        )
        .await
        .unwrap();
        let id = chosen.id;
        let plan = messages_prepare_empty_folder(&id.to_string())
            .await
            .unwrap();
        assert_eq!(
            plan.confirmed_count(),
            (remote != "missing-count").then_some(3)
        );
        let result = messages_empty_folder(plan).await;
        assert_eq!(result.is_ok(), accepted, "{remote}: {result:?}");
        assert_eq!(store.message_envelope(cached).is_err(), accepted);
        if !accepted {
            let reason = match remote {
                "changed-count" => "EMPTY_FOLDER_COUNT_CHANGED",
                "missing-count" => "EWS_EMPTY_COUNT_UNAVAILABLE",
                _ => "EWS_EMPTY_IDENTITY_CHANGED",
            };
            assert!(result.unwrap_err().contains(reason));
            assert_eq!(
                store.user_empty_folder_role(&chosen).unwrap().is_some(),
                matches!(remote, "changed-count" | "missing-count")
            );
        }
    }
    let request_log = requests.lock().unwrap();
    assert_eq!(
        request_log
            .iter()
            .filter(|xml| xml.contains("<m:GetFolder>"))
            .count(),
        11
    );
    let deletes: Vec<_> = request_log
        .iter()
        .filter(|xml| xml.contains("<m:EmptyFolder"))
        .collect();
    assert_eq!(deletes.len(), 1);
    assert!(deletes[0].contains(r#"Id="folder&amp;trash""#));
    server.abort();
}

#[tokio::test]
async fn exchange_folder_writes_change_local_state_only_as_confirmed() {
    use super::{AppHost, SpecialUse, folder, message, outbox_worker};
    use mailbox_service::message::{
        EmptyFolderOutcome, messages_empty_folder, messages_prepare_empty_folder,
    };
    let Some(paths) = isolated_profile(
        "exchange::empty_folder::exchange_folder_writes_change_local_state_only_as_confirmed",
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let trash = folder(
        &store,
        &owner,
        "deleteditems",
        Some(SpecialUse::Trash),
        None,
    );
    let junk = folder(&store, &owner, "junkemail", Some(SpecialUse::Junk), None);
    let ordinary = folder(
        &store,
        &owner,
        "ews:folder&trash",
        Some(SpecialUse::Trash),
        None,
    );
    let moving = folder(&store, &owner, "ews:moving", None, None);
    let allowed = folder(&store, &owner, "ews:allowed-parent", None, None);
    let denied = folder(&store, &owner, "ews:forbidden-parent", None, None);
    let trash_mail = message(&store, &trash, "Fixture trash", 100);
    let junk_mail = message(&store, &junk, "Fixture junk", 100);

    let requests = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(fixture))
        .with_state(requests.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    mailbox_service::start_services(AppHost::headless(), true);

    let prepare =
        |id: uuid::Uuid| async move { messages_prepare_empty_folder(&id.to_string()).await };
    assert!(prepare(ordinary.id).await.is_err());
    let plan = prepare(trash.id).await.unwrap();
    assert_eq!(plan.local_count(), None);
    assert_eq!(plan.confirmed_count(), Some(3));
    assert!(matches!(
        messages_empty_folder(plan).await.unwrap(),
        EmptyFolderOutcome::Server
    ));
    assert!(store.message_envelope(trash_mail).is_err());
    let plan = prepare(junk.id).await.unwrap();
    assert!(
        messages_empty_folder(plan)
            .await
            .unwrap_err()
            .contains("ErrorAccessDenied")
    );
    assert!(store.message_envelope(junk_mail).is_ok());

    for (parent, expected) in [(allowed.id, allowed.id), (denied.id, allowed.id)] {
        let payload =
            super::request(serde_json::json!({"folder_id": moving.id, "new_parent_id": parent}));
        let _change =
            tokio::task::spawn_blocking(move || mailbox_service::folder::folder_move(payload))
                .await
                .unwrap()
                .unwrap();
        outbox_worker::outbox_replay_now().await.unwrap();
        assert_eq!(
            store.folder_by_id(moving.id).unwrap().parent_id,
            Some(expected)
        );
    }
    assert_eq!(requests.lock().unwrap().len(), 8);
    server.abort();
}

#[tokio::test]
async fn ews_empty_folder_confirms_server_scope_and_propagates_rejection() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!(
        "http://{}/EWS/Exchange.asmx",
        listener.local_addr().unwrap()
    );
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(fixture))
        .with_state(requests.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    let client = EwsClient::new(EwsConnectionConfig::new(endpoint), http);
    let auth = EwsAuth::Bearer {
        access_token: "fixture-only".to_owned(),
    };
    client
        .empty_folder(&auth, None, Some("folder&trash"))
        .await
        .unwrap();
    let error = client
        .empty_folder(&auth, Some("junkemail"), None)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("ErrorAccessDenied"));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for xml in requests.iter() {
        assert!(
            xml.contains(r#"<m:EmptyFolder DeleteType="HardDelete" DeleteSubFolders="false">"#)
        );
    }
    assert!(requests[1].contains(r#"<t:DistinguishedFolderId Id="junkemail"/>"#));
    server.abort();
}
