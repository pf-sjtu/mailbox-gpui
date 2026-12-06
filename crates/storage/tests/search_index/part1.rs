use super::*;

#[test]
fn indexes_and_searches_new_message_content_incrementally() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder, message) = seed_message(&store, "发票", "一张 PDF 发票");

    store
        .index_message_content(
            message.id,
            "alice@example.com",
            "user@example.com",
            "发票",
            "请查收本月 PDF 发票",
            "invoice.pdf",
        )
        .expect("content indexes");

    let hits = store.search_messages("发票").expect("search succeeds");
    assert_eq!(hits, vec![message.id]);

    drop((account, folder));
}

#[test]
fn removes_index_when_message_is_deleted() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (_account, _folder, message) = seed_message(&store, "Receipt", "Indexed body");
    store
        .index_message_content(
            message.id,
            "alice@example.com",
            "user@example.com",
            "Receipt",
            "Indexed body",
            "",
        )
        .expect("content indexes");

    store.delete_message(message.id).expect("message deletes");

    assert!(
        store
            .search_messages("Receipt")
            .expect("search succeeds")
            .is_empty()
    );
}

#[test]
fn searches_chinese_terms_inside_long_sentences() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (_account, _folder, message) = seed_message(&store, "账单提醒", "请查收本月电子发票");

    store
        .index_message_content(
            message.id,
            "billing@example.com",
            "user@example.com",
            "账单提醒",
            "请查收本月电子发票，PDF 文件已经附上",
            "六月账单.pdf",
        )
        .expect("content indexes");

    assert_eq!(
        store.search_messages("发票").expect("search succeeds"),
        vec![message.id]
    );
}

#[test]
fn searches_mixed_english_and_chinese_terms() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (_account, _folder, message) = seed_message(&store, "Invoice", "PDF 电子发票");

    store
        .index_message_content(
            message.id,
            "billing@example.com",
            "user@example.com",
            "Invoice",
            "本月 PDF 电子发票已经生成",
            "invoice.pdf",
        )
        .expect("content indexes");

    assert_eq!(
        store.search_messages("PDF 发票").expect("search succeeds"),
        vec![message.id]
    );
}

#[test]
fn falls_back_to_character_tokens_for_unknown_chinese_terms() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (_account, _folder, message) = seed_message(&store, "项目更新", "星舰票据已归档");

    store
        .index_message_content(
            message.id,
            "ops@example.com",
            "user@example.com",
            "项目更新",
            "星舰票据已经归档，请稍后核对",
            "",
        )
        .expect("content indexes");

    assert_eq!(
        store.search_messages("星舰票据").expect("search succeeds"),
        vec![message.id]
    );
}

#[test]
fn searches_english_prefix_terms() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (_account, _folder, message) = seed_message(&store, "Invoice ready", "billing notice");

    store
        .index_message_content(
            message.id,
            "billing@example.com",
            "user@example.com",
            "Invoice ready",
            "The invoice document is attached",
            "invoice.pdf",
        )
        .expect("content indexes");

    assert_eq!(
        store.search_messages("invo*").expect("search succeeds"),
        vec![message.id]
    );
}

#[test]
fn search_results_page_envelopes_with_hit_fields_and_highlights() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (_account, _folder, first) = seed_message(&store, "PDF 发票 ready", "请查收发票");
    let (_account, _folder, second) = seed_message(&store, "Other", "No invoice here");
    store
        .index_message_content(
            first.id,
            "Alice <alice@example.com>",
            "User <user@example.com>",
            "PDF 发票 ready",
            "正文包含报销发票",
            "invoice.pdf",
        )
        .expect("first content indexes");
    store
        .index_message_content(
            second.id,
            "Bob <bob@example.com>",
            "User <user@example.com>",
            "Other",
            "No invoice here",
            "receipt.txt",
        )
        .expect("second content indexes");

    let results = store
        .search_message_results("PDF 发票", 10, 0)
        .expect("search results");

    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!(result.envelope.id, first.id);
    assert!(result.hit_fields.contains(&SearchHitField::Subject));
    assert!(result.hit_fields.contains(&SearchHitField::Body));
    assert!(result.hit_fields.contains(&SearchHitField::AttachmentName));
    assert!(
        result
            .subject_highlight
            .iter()
            .any(|span| span.highlighted && span.text == "PDF")
    );
    assert!(
        result
            .subject_highlight
            .iter()
            .any(|span| span.highlighted && span.text == "发票")
    );
    assert!(
        result
            .snippet_highlight
            .iter()
            .any(|span| span.highlighted && span.text == "发票")
    );
}

#[test]
fn search_results_support_pagination_and_empty_queries() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (_account, _folder, first) = seed_message(&store, "Invoice A", "first");
    let (_account, _folder, second) = seed_message(&store, "Invoice B", "second");
    for message in [&first, &second] {
        store
            .index_message_content(
                message.id,
                "billing@example.com",
                "user@example.com",
                &message.subject,
                &message.snippet,
                "",
            )
            .expect("content indexes");
    }

    let first_page = store
        .search_message_results("Invoice", 1, 0)
        .expect("first page");
    let second_page = store
        .search_message_results("Invoice", 1, 1)
        .expect("second page");

    assert_eq!(first_page.len(), 1);
    assert_eq!(second_page.len(), 1);
    assert_ne!(first_page[0].envelope.id, second_page[0].envelope.id);
    assert!(
        store
            .search_message_results("***", 10, 0)
            .expect("empty query")
            .is_empty()
    );
}

#[test]
fn validates_chinese_segmentation_search_matrix() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (_account, _folder, invoice) = seed_message(&store, "增值税电子发票", "PDF发票已生成");
    let (_account, _folder, approval) = seed_message(&store, "报销审批通过", "请归档付款凭证");
    let (_account, _folder, project) = seed_message(&store, "星舰票据复核", "专有名词回退测试");
    let documents = [
        (
            invoice.id,
            "finance@example.com",
            "user@example.com",
            "增值税电子发票",
            "本月PDF发票已经生成，请查收附件",
            "六月电子发票.pdf",
        ),
        (
            approval.id,
            "approver@example.com",
            "user@example.com",
            "报销审批通过",
            "差旅报销审批已经通过，付款凭证已归档",
            "付款凭证.docx",
        ),
        (
            project.id,
            "ops@example.com",
            "user@example.com",
            "星舰票据复核",
            "星舰票据已经归档，请稍后核对",
            "",
        ),
    ];
    for (message_id, sender, recipients, subject, body, attachment_name) in documents {
        store
            .index_message_content(
                message_id,
                sender,
                recipients,
                subject,
                body,
                attachment_name,
            )
            .expect("content indexes");
    }

    assert_search_ids(&store, "电子发票", &[invoice.id]);
    assert_search_ids(&store, "PDF发票", &[invoice.id]);
    assert_search_ids(&store, "报销 审批", &[approval.id]);
    assert_search_ids(&store, "星舰票据", &[project.id]);
    assert_search_ids(&store, "付款凭证", &[approval.id]);
    assert_search_ids(&store, "不存在词", &[]);

    let hits = store
        .search_message_results("六月 发票", 10, 0)
        .expect("search results");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].envelope.id, invoice.id);
    assert!(hits[0].hit_fields.contains(&SearchHitField::AttachmentName));
}

#[test]
fn parses_advanced_search_field_syntax() {
    let query = parse_advanced_search_syntax(
        "from:alice subject:报销 has:attachment is:unread is:starred 发票",
    );

    assert_eq!(query.text, "发票");
    assert_eq!(query.from.as_deref(), Some("alice"));
    assert_eq!(query.subject.as_deref(), Some("报销"));
    assert_eq!(query.has_attachment, Some(true));
    assert_eq!(query.unread, Some(true));
    assert_eq!(query.flagged, Some(true));
}

#[test]
fn parses_extended_search_operators() {
    let query = parse_advanced_search_syntax(
        r#"from:alice to:bob subject:"月度 报销" filename:pdf has:attachment is:unread after:2024-01-01 before:2024-12-31 发票 OR 收据 -广告 -from:spam"#,
    );

    assert!(query.text.contains("发票"));
    assert!(query.text.contains("OR"));
    assert!(query.text.contains("收据"));
    assert_eq!(query.from.as_deref(), Some("alice"));
    assert_eq!(query.to.as_deref(), Some("bob"));
    assert_eq!(query.subject.as_deref(), Some("月度 报销"));
    assert_eq!(query.filename.as_deref(), Some("pdf"));
    assert_eq!(query.has_attachment, Some(true));
    assert_eq!(query.unread, Some(true));
    assert_eq!(query.exclude_from.as_deref(), Some("spam"));
    assert!(query.exclude_terms.iter().any(|t| t == "广告"));
    assert_eq!(query.date_after_epoch, Some(1_704_067_200)); // 2024-01-01 UTC
    assert_eq!(query.date_before_epoch, Some(1_735_689_599)); // 2024-12-31 end

    let relative = parse_advanced_search_syntax("newer_than:7d older_than:1y report");
    assert!(relative.date_after_epoch.is_some());
    assert!(relative.date_before_epoch.is_some());
    assert_eq!(relative.text, "report");
    assert!(
        relative.date_after_epoch.unwrap() > relative.date_before_epoch.unwrap(),
        "7d 下界应晚于 1y 上界"
    );
}
