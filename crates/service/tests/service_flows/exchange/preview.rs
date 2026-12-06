use super::{Arc, MESSAGE, Mutex, Router, State, StatusCode, post, soap};
use mailbox_backends::ews::{EwsAuth, EwsClient, EwsConnectionConfig, EwsFolderChange};

#[derive(Clone, Default)]
struct PreviewFixture {
    requests: Arc<Mutex<Vec<String>>>,
    reject: bool,
}

async fn fixture(State(state): State<PreviewFixture>, xml: String) -> (StatusCode, String) {
    let find = xml.contains("<m:FindItem");
    let operation = if find { "FindItem" } else { "SyncFolderItems" };
    let asks_preview = xml.contains(r#"FieldURI="item:Preview""#);
    state.requests.lock().unwrap().push(xml);
    if asks_preview && state.reject {
        let code = if find {
            "ErrorSchemaValidation"
        } else {
            "ErrorInvalidPropertyForOperation"
        };
        return (
            if find {
                StatusCode::INTERNAL_SERVER_ERROR
            } else {
                StatusCode::OK
            },
            format!(
                r#"<m:ResponseMessage ResponseClass="Error"><m:ResponseCode>{code}</m:ResponseCode><m:MessageText>item:Preview is unavailable</m:MessageText></m:ResponseMessage>"#
            ),
        );
    }
    let item = if asks_preview {
        MESSAGE.replace(
            "</t:Message>",
            "<t:Preview>first &amp; second</t:Preview></t:Message>",
        )
    } else {
        MESSAGE.to_owned()
    };
    let payload = if find {
        format!("<m:RootFolder><t:Items>{item}</t:Items></m:RootFolder>")
    } else {
        format!(
            "<m:SyncState>next&amp;cursor</m:SyncState><m:IncludesLastItemInRange>false</m:IncludesLastItemInRange><m:Changes><t:Create>{item}</t:Create></m:Changes>"
        )
    };
    (StatusCode::OK, soap(operation, &payload))
}

#[tokio::test]
async fn ews_preview_negotiates_both_operations_without_changing_paging() {
    const PREVIEW_FIELD: &str = r#"<t:FieldURI FieldURI="item:Preview"/>"#;
    const PREVIEW: &str =
        r#"<t:AdditionalProperties><t:FieldURI FieldURI="item:Preview"/></t:AdditionalProperties>"#;
    for reject in [false, true] {
        let state = PreviewFixture {
            reject,
            ..PreviewFixture::default()
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!(
            "http://{}/EWS/Exchange.asmx",
            listener.local_addr().unwrap()
        );
        let app = Router::new()
            .route("/EWS/Exchange.asmx", post(fixture))
            .with_state(state.clone());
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
        let expected = (!reject).then_some("first & second");
        let items = client
            .find_items_by_folder_id(&auth, "folder&projects", 25, 75)
            .await
            .unwrap();
        assert_eq!(items[0].preview.as_deref(), expected);
        let page = client
            .sync_folder_items(&auth, "inbox", true, Some("last&cursor"), 8)
            .await
            .unwrap();
        assert_eq!(page.state, "next&cursor");
        assert!(!page.complete);
        assert!(
            matches!(&page.changes[..], [EwsFolderChange::Upsert(item)] if item.preview.as_deref() == expected)
        );
        client.find_items(&auth, "inbox", 25, 100).await.unwrap();
        let requests = state.requests.lock().unwrap();
        if reject {
            assert_eq!(requests.len(), 5);
            assert_eq!(requests[0].replace(PREVIEW_FIELD, ""), requests[1]);
            assert_eq!(requests[2].replace(PREVIEW, ""), requests[3]);
            assert!(!requests[4].contains(PREVIEW_FIELD));
            assert!(requests[4].contains(r#"FieldURI="item:DateTimeReceived""#));
        } else {
            assert_eq!(requests.len(), 3);
            assert!(
                requests
                    .iter()
                    .all(|request| request.contains(PREVIEW_FIELD))
            );
        }
        assert!(requests[0].contains(r#"MaxEntriesReturned="25" Offset="75""#));
        assert!(
            requests[usize::from(reject) + 1]
                .contains("<m:SyncState>last&amp;cursor</m:SyncState>")
        );
        server.abort();
    }
}
