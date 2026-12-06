#[test]
fn round9_edit_keeps_unread_and_unclosed_quote() {
    let parse = |text: &str| mailbox_service::parse_advanced_search_at(text, 2_000_000_000);
    for (input, field, value) in [
        (
            r#"subject:"broken is:unread from:"Alice Smith" tail""#,
            0,
            "bob",
        ),
        (
            r#"subject:"broken is:unread subject:"last" tail""#,
            2,
            "edited",
        ),
    ] {
        let mut form = super::Parts::from_query(input);
        form.fields[field] = value.to_owned();
        let output = form.query();
        let mut expected = parse(input);
        assert_eq!(expected.unread, Some(true), "{input}");
        assert!(!expected.diagnostics.is_empty(), "{input}");
        if field == 0 {
            expected.from = Some(value.to_owned());
        } else {
            expected.subject = Some(value.to_owned());
        }
        assert_eq!(parse(&output).unread, Some(true), "{input} → {output}");
        assert_eq!(parse(&output), expected, "{input} → {output}");
    }
}

#[test]
fn round9_edit_keeps_last_scope_without_delimiter_quotes() {
    let parse = |text: &str| mailbox_service::parse_advanced_search_at(text, 2_000_000_000);
    for (input, field, remainder, name) in [
        (
            r#"in:Inbox in:"Sent Items" subject:review"#,
            9,
            r#""Sent Items""#,
            "Sent Items",
        ),
        (
            r#"account:personal account:"Work Account" subject:review"#,
            8,
            r#""Work Account""#,
            "Work Account",
        ),
    ] {
        let mut form = super::Parts::from_query(input);
        form.fields[field] = remainder.to_owned();
        let output = form.query();
        let result = parse(&output);
        let names = if field == 9 {
            result.folder_names
        } else {
            result.account_names
        };
        assert_eq!(names, [name], "{input} → {output}");
    }
}

#[test]
fn advanced_round_trip_preserves_quoted_scopes_and_incomplete_tokens() {
    let parse = |text: &str| mailbox_service::parse_advanced_search_at(text, 2_000_000_000);
    for input in [
        r#"in:"""Sales"" ""Ops""" subject:review"#,
        r#"account:"""研发"" ""北区""" subject:review"#,
        r#"is:unread 12:"30"#,
        r#"12:"30 is:unread in:"Sent Items""#,
        r#"subject:"broken is:unread in:" Sales ""#,
        r#"12:"30 is:unread "  ""#,
    ] {
        let mut form = super::Parts::from_query(input);
        let original = parse(input);
        assert_eq!(parse(&form.query()), original, "{input}");
        if input.contains("is:unread") {
            assert_eq!(original.unread, Some(true), "{input}");
            assert!(
                original.diagnostics.iter().any(|diagnostic| matches!(
                    diagnostic,
                    mailbox_service::SearchDiagnostic::UnclosedQuote(_)
                )),
                "{input}"
            );
        }
        form.fields[2] = r#"Edited "report" C:\\附件"#.to_owned();
        let mut expected = original;
        expected.subject = Some(form.fields[2].clone());
        assert_eq!(parse(&form.query()), expected, "{input}");
    }
}

#[test]
fn advanced_round_trip_matches_parser_on_seeded_queries() {
    let mut seed = 0x726f_756e_6438_u64;
    let mut next = |upper: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % upper as u64).expect("余数小于 usize 上限")
    };
    let terms = [
        "alpha",
        "OR",
        "oR",
        "12:30",
        "中文",
        r#""主题: 正文""#,
        r#""  ""#,
        "-draft",
        r#"-"old ""draft""""#,
        r"-C:\草稿",
        "is:read",
        "is:unread",
        "is:flagged",
        "has:no-attachment",
        "bad:field",
        "after:bad",
        "newer_than:7d",
        "before:2024-01-01",
        "subject:report",
        r#"from:" A B ""#,
        r#"in:"""Sales"" ""Ops"""#,
        r#"in:"已发送 邮件""#,
        r#"in:"C:\\文件夹""#,
        r#"account:"""研发"" ""北区"""#,
        r#"account:"Work Account""#,
        "account:personal",
        r#"subject:"unclosed"#,
        r#"12:"30"#,
        r#"subject:"C:\\报告 ""Q1""""#,
    ];
    let parse = |text: &str| mailbox_service::parse_advanced_search_at(text, 2_000_000_000);
    for _ in 0..1024 {
        let query = (0..=next(14))
            .map(|_| terms[next(terms.len())])
            .collect::<Vec<_>>()
            .join(" ");
        let mut form = super::Parts::from_query(&query);
        let serialized = form.query();
        let mut expected = parse(&query);
        assert_eq!(parse(&serialized), expected, "{query:?} → {serialized:?}");
        let value = [r#"编辑 "报告""#, r"C:\\草稿", "  前后空白  ", "12:30"][next(4)];
        form.fields[2] = value.to_owned();
        expected.subject = Some(value.to_owned());
        let edited = form.query();
        assert_eq!(parse(&edited), expected, "{query:?} → {edited:?}");
    }
}

#[test]
fn advanced_round_trip_preserves_unrepresented_query_conditions() {
    let parse = |text: &str| mailbox_service::parse_advanced_search_at(text, 2_000_000_000);
    for (input, retained) in [
        ("foo OR bar from:x", "foo OR bar"),
        ("unknown:val alpha", "unknown:val"),
        (
            r#"alpha -"status: waiting" after:invalid subject:review"#,
            "after:invalid",
        ),
    ] {
        let mut form = super::Parts::from_query(input);
        assert_eq!(parse(input), parse(&form.query()), "{input}");
        assert_eq!(form.fields[super::OTHER], retained);
        form.fields[2] = "Edited".to_owned();
        let mut expected = parse(input);
        expected.subject = Some("Edited".to_owned());
        assert_eq!(parse(&form.query()), expected);
    }
}

#[test]
fn editing_advanced_fields_replaces_duplicates_and_relative_date_aliases() {
    let input = r#"subject:first subject:last newer_than:7d after:invalid in:Inbox in:"Sent Items" is:unread is:read alpha OR "release notes" beta"#;
    let mut form = super::Parts::from_query(input);
    assert_eq!(form.fields[2], "last");
    assert_eq!(form.fields[6], "7d");
    let parse = |text: &str| mailbox_service::parse_advanced_search_at(text, 2_000_000_000);
    let original = parse(input);
    let back = parse(&form.query());
    assert_eq!(back.date_after_epoch, original.date_after_epoch);
    assert_eq!(back.folder_names, original.folder_names);
    assert_eq!(back.unread, original.unread);
    form.fields[2] = r#"Edited "report""#.to_owned();
    form.fields[6] = "2024-01-01".to_owned();
    form.fields[9] = "Archive".to_owned();
    let edited = parse(&form.query());
    assert_eq!(edited.subject.as_deref(), Some(r#"Edited "report""#));
    assert_eq!(edited.date_after_epoch, Some(1_704_067_200));
    assert_eq!(edited.folder_names, ["Archive"]);
}

#[test]
fn advanced_fields_preserve_query_conditions() {
    let input = r#"from:wangdz subject:"weekly report" alpha OR beta -"old draft" has:attachment is:unread is:starred after:2024-01-01 in:"Sent Items" account:Work -from:news"#;
    let form = super::Parts::from_query(input);
    assert_eq!(form.fields[2], "weekly report");
    assert_eq!(form.statuses, [1, 1, 1]);
    let parse = |text| mailbox_service::parse_advanced_search_syntax(text);
    assert_eq!(parse(input), parse(&form.query()));
    let form = super::Parts::from_query("from:wangdz after:2024-01-01 has:attachment");
    assert_eq!(form.query(), "from:wangdz after:2024-01-01 has:attachment");

    let mut blank = super::Parts::default();
    blank.fields[0] = "wangdz".into();
    blank.fields[6] = "2024-01-01".into();
    blank.statuses[0] = 1;
    assert_eq!(blank.query(), "from:wangdz has:attachment after:2024-01-01");
}
#[test]
fn round10_free_text_cannot_change_other_search_conditions() {
    use mailbox_service::{SearchAst, SearchToken, SearchWord};

    let original = "to:ops is:unread subject:notice has:attachment in:Inbox";
    for (field, exclude) in [(3, false), (4, true)] {
        for value in ["to:prod", "is:read", "OR", "-draft", "after:2024-01-01"] {
            let mut form = super::Parts::from_query(original);
            form.fields[field] = value.to_owned();
            let word = SearchWord::Term(value.to_owned());
            let mut expected = SearchAst::parse(original);
            expected.tokens.push(if exclude {
                SearchToken::Exclude(word)
            } else {
                SearchToken::Word(word)
            });
            let edited = form.query();
            assert_eq!(SearchAst::parse(&edited), expected, "{value} → {edited}");
            let reopened = super::Parts::from_query(&edited);
            assert_eq!(reopened.statuses, form.statuses, "{edited}");
            assert_eq!(reopened.fields[field], value, "{edited}");
        }
    }
}

#[test]
fn round10_free_text_accepts_literal_words_and_quoted_phrases() {
    use mailbox_service::{SearchAst, SearchToken, SearchWord};

    for (field, token) in [
        (3, SearchToken::Word as fn(SearchWord) -> SearchToken),
        (4, SearchToken::Exclude),
    ] {
        let mut form = super::Parts::from_query("is:unread");
        form.fields[field] = r#"to:prod "is:read retry" OR -draft review*"#.to_owned();
        let mut expected = SearchAst::parse("is:unread");
        expected.tokens.extend([
            token(SearchWord::Term("to:prod".to_owned())),
            token(SearchWord::Phrase("is:read retry".to_owned())),
            token(SearchWord::Term("OR".to_owned())),
            token(SearchWord::Term("-draft".to_owned())),
            token(SearchWord::Phrase("review*".to_owned())),
        ]);
        assert_eq!(SearchAst::parse(&form.query()), expected);
    }
}

#[cfg(feature = "ui-harness")]
#[test]
fn round10_advanced_literal_words_match_mail_text() {
    use mailbox_core::{Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope};
    use mailbox_core::{ProtocolKind, SpecialUse};
    use mailbox_service::ui_harness::MailboxStore;
    use uuid::Uuid;

    let store = MailboxStore::open(":memory:").expect("隔离数据库");
    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();
    store
        .insert_account(&Account {
            id: account_id,
            email: "tester@example.test".to_owned(),
            display_name: "Test".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .unwrap();
    store
        .insert_folder(&Folder {
            id: folder_id,
            account_id,
            name: "Inbox".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        })
        .unwrap();
    let from = "tester@example.test";
    for (id, body, to, seen) in [
        (1, "contains to:prod and is:read", "ops@example.test", false),
        (
            2,
            "to review pending prod and is status read",
            "prod@example.test",
            false,
        ),
        (3, "contains to:prod and is:read", "ops@example.test", true),
    ] {
        let id = Uuid::from_u128(id);
        store
            .insert_message_envelope(&MessageEnvelope {
                id,
                account_id,
                folder_id,
                from: EmailAddress {
                    display_name: None,
                    address: from.to_owned(),
                },
                subject: "notice".to_owned(),
                snippet: String::new(),
                seen,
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
            })
            .unwrap();
        store
            .index_message_content(id, from, to, "notice", body, "")
            .unwrap();
    }
    for (value, field, expected) in [("to:prod", 3, 1), ("is:read", 3, 1), ("to:prod", 4, 2)] {
        let mut form = super::Parts::from_query("is:unread");
        form.fields[field] = value.to_owned();
        let query = mailbox_service::parse_advanced_search_syntax(&form.query());
        let hits = store
            .search_message_results_advanced(&query, 10, 0)
            .unwrap();
        assert_eq!(
            hits.iter().map(|hit| hit.envelope.id).collect::<Vec<_>>(),
            [Uuid::from_u128(expected)],
            "{value}, field {field}"
        );
    }
}
