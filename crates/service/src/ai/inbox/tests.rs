use super::*;

#[tokio::test]
async fn batch_retry_skips_successful_siblings_including_later_results() {
    let mut outputs = [None, None, None];
    let mut requests = Vec::new();
    for round in 0..2 {
        let result = batches::run_batch_waves(
            &mut outputs,
            |_| Ok(()),
            |index| {
                requests.push(index);
                async move {
                    if round == 0 && index == 1 {
                        return Err("simulated provider error".to_owned());
                    }
                    Ok(LlmSummaryPayload {
                        overview: format!("batch {index}"),
                        items: Vec::new(),
                    })
                }
            },
        )
        .await;
        assert_eq!(result.is_ok(), round == 1);
    }
    assert!(outputs.iter().all(Option::is_some));
    assert_eq!(requests, [0, 1, 2, 1]);
}

#[tokio::test]
async fn merge_failure_reuses_every_completed_batch() {
    let mut outputs = [None, None];
    let mut requests = Vec::new();
    for round in 0..2 {
        let result = batches::summarize_batch_waves(
            &mut outputs,
            |_| Ok(()),
            |index| {
                requests.push(index);
                async move {
                    Ok(LlmSummaryPayload {
                        overview: format!("batch {index}"),
                        items: Vec::new(),
                    })
                }
            },
            |completed| async move {
                let ordered: Vec<_> = completed
                    .iter()
                    .map(|batch| batch.overview.as_str())
                    .collect();
                assert_eq!(ordered, ["batch 0", "batch 1"]);
                if round == 0 {
                    return Err("simulated merge error".to_owned());
                }
                Ok(LlmSummaryPayload {
                    overview: ordered.join(" / "),
                    items: Vec::new(),
                })
            },
        )
        .await;
        if round == 0 {
            assert_eq!(result.unwrap_err(), "simulated merge error");
            assert!(outputs.iter().all(Option::is_some));
        } else {
            assert_eq!(result.unwrap().overview, "batch 0 / batch 1");
        }
    }
    assert_eq!(requests, [0, 1]);
}

#[test]
fn strip_html_removes_tags() {
    let text = strip_html_to_plain("<p>你好</p><br>世界");
    assert!(text.contains("你好"));
    assert!(text.contains("世界"));
    assert!(!text.contains('<'));
}

#[test]
fn sanitize_drops_unknown_refs() {
    let mut allowed = HashSet::new();
    allowed.insert("m1".to_owned());
    let items = sanitize_items(
        vec![LlmSummaryItem {
            title: "A".to_owned(),
            detail: "d".to_owned(),
            refs: vec!["m1".to_owned(), "m99".to_owned()],
        }],
        &allowed,
    );
    assert_eq!(items[0].refs, vec!["m1".to_owned()]);
}

#[test]
fn normalize_llm_prose_escapes_restores_newlines() {
    assert_eq!(normalize_llm_prose_escapes("甲\\n乙"), "甲\n乙");
    assert_eq!(normalize_llm_prose_escapes("甲\\r\\n乙"), "甲\n乙");
    assert_eq!(normalize_llm_prose_escapes("甲\\n\\n乙"), "甲\n\n乙");
    assert_eq!(normalize_llm_prose_escapes("甲\n乙"), "甲\n乙");
    let items = sanitize_items(
        vec![LlmSummaryItem {
            title: "待办\\n风险".to_owned(),
            detail: "富途\\n- OpenAI".to_owned(),
            refs: vec![],
        }],
        &HashSet::new(),
    );
    assert_eq!(items[0].title, "待办\n风险");
    assert_eq!(items[0].detail, "富途\n- OpenAI");
}

#[test]
fn format_mail_local_timestamp_applies_offset() {
    // 2026-07-10 10:53:15 UTC + 8h => 260710-18:53:15
    let epoch = 1_783_670_000i64; // approximate; use known civil
    // 1970-01-01 00:00:00 UTC + 8h => 700101-08:00:00
    assert_eq!(format_mail_local_timestamp(0, 8 * 3600), "700101-08:00:00");
    // 固定：epoch 0 UTC
    let _ = epoch;
}

#[test]
fn format_message_block_includes_required_fields() {
    use mailbox_core::{EmailAddress, MessageEnvelope};
    use uuid::Uuid;
    let msg = PreparedMessage {
        r#ref: "m1".to_owned(),
        envelope: MessageEnvelope {
            id: Uuid::nil(),
            account_id: Uuid::nil(),
            folder_id: Uuid::nil(),
            from: EmailAddress {
                display_name: Some("OpenAI Support".to_owned()),
                address: "notify@example.com".to_owned(),
            },
            subject: "Hello".to_owned(),
            snippet: String::new(),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: false,
            date_epoch: Some(0),
            thread_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            snoozed_until_epoch: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            is_vip: false,
        },
        plain: "body text".to_owned(),
        utc_offset_secs: 8 * 3600,
        block_redacted: None,
    };
    let block = format_message_block(&msg);
    assert!(
        block.contains("时间：700101-08:00:00"),
        "unexpected block:\n{block}"
    );
    assert!(block.contains("[m1]"));
    assert!(block.contains("标题：Hello"));
    assert!(block.contains("发信人：notify@example.com"));
    assert!(block.contains("昵称：OpenAI Support"));
    assert!(block.contains("正文：\nbody text"));
}
