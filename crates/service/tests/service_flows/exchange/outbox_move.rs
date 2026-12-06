use super::*;

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "同一隔离账户按顺序覆盖五种协议核对结果"
)]
async fn finds_changed_item_id_without_reissuing_move() {
    let Some(paths) =
        isolated_profile("exchange::outbox_move::finds_changed_item_id_without_reissuing_move")
    else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let calls = Calls::default();
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(fixture))
        .with_state(calls.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    mailbox_service::start_services(AppHost::headless(), true);
    let inbox = folder(
        &store,
        &owner,
        "ews:folder-inbox",
        Some(SpecialUse::Inbox),
        None,
    );
    let target = folder(&store, &owner, "ews:folder-projects", None, None);
    for (old_id, rfc_id, expected) in [
        ("item-lost", "<moved@example.test>", None),
        (
            "item-absent",
            "<absent@example.test>",
            Some("EWS_ITEM_NOT_FOUND"),
        ),
        (
            "item-other",
            "<other@example.test>",
            Some("EWS_MOVE_PARENT_MISMATCH"),
        ),
        (
            "item-source",
            "<still-in-source@example.test>",
            Some("EWS_MOVE_STILL_IN_SOURCE"),
        ),
        ("item-prior", "<recorded@example.test>", None),
    ] {
        let initial = message(&store, &inbox, old_id, 100);
        let mut envelope = store.message_envelope(initial).unwrap();
        store.delete_message(initial).unwrap();
        let id = Uuid::new_v4();
        envelope.id = id;
        envelope.rfc_message_id = Some(rfc_id.to_owned());
        store.insert_message_envelope(&envelope).unwrap();
        store.set_ews_item_id(id, old_id).unwrap();
        let target_id = target.id;
        let moved = tokio::task::spawn_blocking(move || {
            mail::message_move(request(
                json!({"message_id": id, "target_folder_id": target_id}),
            ))
        })
        .await
        .unwrap()
        .unwrap();
        let operation = Uuid::parse_str(&moved.queued_sync_operation_id.unwrap()).unwrap();
        if old_id == "item-prior" {
            assert!(
                store
                    .claim_due_outbox_operation(operation, "fixture", i64::MAX)
                    .unwrap()
            );
            store
                .record_outbox_ews_move_identity(operation, owner.id, "item-recorded")
                .unwrap();
        }
        if old_id != "item-lost" {
            store
                .require_outbox_operation_remote_verification(
                    operation,
                    r#"{"code":"EWS_WRITE_OUTCOME_UNKNOWN"}"#,
                )
                .unwrap();
        }
        outbox_worker::outbox_replay_now().await.unwrap();
        let waiting = store
            .list_outbox_operations_requiring_verification(10)
            .unwrap();
        if let Some(code) = expected {
            let row = waiting.iter().find(|entry| entry.id == operation).unwrap();
            assert_eq!(row.last_error_json, Some(json!({"code":code}).to_string()));
        } else {
            assert!(
                !waiting.iter().any(|entry| entry.id == operation),
                "{old_id} remained pending: {:?}; SOAP calls: {:?}",
                waiting
                    .iter()
                    .find(|entry| entry.id == operation)
                    .and_then(|entry| entry.last_error_json.as_deref()),
                calls.lock().unwrap(),
            );
            let expected_id = if old_id == "item-prior" {
                "item-recorded"
            } else {
                "item-new"
            };
            assert_eq!(store.ews_item_id(id).unwrap().as_deref(), Some(expected_id));
            assert!(
                !store
                    .active_compose_outbox_entries(owner.id)
                    .unwrap()
                    .iter()
                    .any(|entry| entry.id == operation.to_string())
            );
        }
    }
    assert_eq!(
        *calls.lock().unwrap(),
        [
            "GetItem", "MoveItem", "GetItem", "FindItem", "GetItem", "FindItem", "GetItem",
            "GetItem", "GetItem"
        ]
    );
    mailbox_service::shutdown_services();
    server.abort();
}

async fn fixture(State(calls): State<Calls>, headers: HeaderMap, xml: String) -> Response {
    if xml.contains("<m:MoveItem") {
        assert!(xml.contains("item-lost") && xml.contains("folder-projects"));
        calls.lock().unwrap().push("MoveItem");
        return soap("MoveItem", "").into_response();
    }
    if xml.contains("<m:GetItem") && !xml.contains("item:ParentFolderId") {
        assert!(xml.contains("item-lost"));
        calls.lock().unwrap().push("GetItem");
        return soap("GetItem", r#"<m:Items><t:Message><t:ItemId Id="item-lost" ChangeKey="key"/></t:Message></m:Items>"#).into_response();
    }
    if xml.contains("<m:GetItem") && (xml.contains("item-source") || xml.contains("item-recorded"))
    {
        assert!(!xml.contains("item-prior"));
        let (id, parent) = if xml.contains("item-source") {
            ("item-source", "folder-inbox")
        } else {
            ("item-recorded", "folder-projects")
        };
        calls.lock().unwrap().push("GetItem");
        return soap("GetItem", &format!(r#"<m:Items><t:Message><t:ItemId Id="{id}" ChangeKey="key"/><t:ParentFolderId Id="{parent}"/></t:Message></m:Items>"#)).into_response();
    }
    if xml.contains("<m:GetItem") && !xml.contains("item-other") {
        calls.lock().unwrap().push("GetItem");
        return r#"<m:GetItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:GetItemResponseMessage>"#.into_response();
    }
    if xml.contains("<m:GetItem") && xml.contains("item-other") {
        calls.lock().unwrap().push("GetItem");
        return soap("GetItem", r#"<m:Items><t:Message><t:ItemId Id="item-other" ChangeKey="key"/><t:ParentFolderId Id="folder-elsewhere"/></t:Message></m:Items>"#).into_response();
    }
    if xml.contains("<m:FindItem") {
        assert!(xml.contains("folder-projects") && xml.contains("message:InternetMessageId"));
        calls.lock().unwrap().push("FindItem");
        let items = if xml.contains("&lt;moved@example.test&gt;") {
            r#"<t:Message><t:ItemId Id="item-new"/><t:InternetMessageId>&lt;moved@example.test&gt;</t:InternetMessageId></t:Message>"#
        } else {
            ""
        };
        let total = usize::from(!items.is_empty());
        return soap("FindItem", &format!(r#"<m:RootFolder IncludesLastItemInRange="true" TotalItemsInView="{total}"><t:Items>{items}</t:Items></m:RootFolder>"#)).into_response();
    }
    assert!(
        xml.is_empty(),
        "verification sent an unexpected SOAP request"
    );
    exchange_fixture(State(calls), headers, xml).await
}
