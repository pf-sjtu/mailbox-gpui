use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_service::{SearchAst, SearchField, SearchScope, SearchToken, message as mail};
use mailbox_storage::MailboxStore;
use serde_json::json;

#[tokio::test]
async fn round9_ast_scopes_match_single_remaining_and_literal_quoted_names() {
    let Some(paths) = isolated_profile(
        "search_ast::round9_ast_scopes_match_single_remaining_and_literal_quoted_names",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let work = account(&store, "work@example.test", ProtocolKind::ImapSmtp);
    let personal = account(&store, "personal@example.test", ProtocolKind::ImapSmtp);
    let sent = folder(&store, &work, "Sent Items", None, None);
    let personal_sent = folder(&store, &personal, "Sent Items", None, None);
    let inbox = folder(&store, &work, "INBOX", Some(SpecialUse::Inbox), None);
    let quoted = folder(&store, &work, r#""Sales" "Ops""#, None, None);
    let sent_id = message(&store, &sent, "review", 1).to_string();
    let quoted_id = message(&store, &quoted, "review", 2).to_string();
    message(&store, &personal_sent, "review", 3);
    message(&store, &inbox, "review", 4);
    message(&store, &sent, "unrelated", 5);

    for (name, expected) in [("Sent Items", &sent_id), (r#""Sales" "Ops""#, &quoted_id)] {
        let mut ast = SearchAst::parse(
            r#"in:Inbox in:"Sent Items" in:"""Sales"" ""Ops""" account:personal account:work subject:review"#,
        );
        ast.tokens.retain(|token| match token {
            SearchToken::Scope(SearchScope::In, values) => values == &[name],
            SearchToken::Scope(SearchScope::Account, values) => values == &["work"],
            _ => true,
        });
        let query = ast.serialize();
        assert_eq!(SearchAst::parse(&query).to_query(0).folder_names, [name]);
        let rows = mail::search_query(request(json!({"query": query, "limit": 10, "offset": 0})))
            .await
            .unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| &row.message.message_id)
                .collect::<Vec<_>>(),
            [expected],
            "{query}"
        );
    }
}

#[tokio::test]
async fn round9_ast_field_edits_keep_unread_filter_in_service() {
    let Some(paths) =
        isolated_profile("search_ast::round9_ast_field_edits_keep_unread_filter_in_service")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let work = account(&store, "work@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &work, "INBOX", Some(SpecialUse::Inbox), None);
    let expected = message(&store, &inbox, "edited tail", 1);
    let read = message(&store, &inbox, "edited tail", 2);
    store.update_message_flags(read, Some(true), None).unwrap();
    for id in [expected, read] {
        store
            .index_message_content(id, "Fixture Sender", "", "edited tail", "", "")
            .unwrap();
    }
    for (input, field, replacement) in [
        (
            r#"subject:"broken is:unread from:"Alice Smith" tail""#,
            SearchField::From,
            "Fixture Sender",
        ),
        (
            r#"subject:"broken is:unread subject:"last" tail""#,
            SearchField::Subject,
            "edited",
        ),
    ] {
        let mut ast = SearchAst::parse(input);
        let value = ast
            .tokens
            .iter_mut()
            .find_map(|token| match token {
                SearchToken::Field {
                    name,
                    value,
                    negated: false,
                } if *name == field => Some(value),
                _ => None,
            })
            .unwrap();
        *value = replacement.into();
        let query = ast.serialize();
        assert!(!SearchAst::parse(&query).to_query(0).diagnostics.is_empty());
        let rows = mail::search_query(request(json!({"query": query, "limit": 10, "offset": 0})))
            .await
            .unwrap();
        assert_eq!(
            rows.into_iter()
                .map(|row| row.message.message_id)
                .collect::<Vec<_>>(),
            [expected.to_string()],
            "{query}"
        );
    }
}
