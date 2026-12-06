use super::*;

#[test]
fn thread_summary_request_includes_skipped_count() {
    let config = AppConfig::default();
    let request = build_thread_summary_request("邮件正文", "mailbox-test", &config, 2);

    assert_eq!(request.model, "mailbox-test");
    assert_eq!(request.messages.len(), 2);
    assert!(request.messages[1].content.contains("被跳过邮件数量：2"));
}

#[test]
fn draft_reply_request_requires_prompt_and_never_auto_sends() {
    let empty = AiDraftReplyRequestDto {
        message_id: None,
        prompt: "  ".to_owned(),
        tone: None,
    };
    assert!(matches!(
        validate_ai_draft_request(&empty),
        Err(AppError::Validation { code, .. }) if code == "AI_DRAFT_PROMPT_EMPTY"
    ));

    let config = AppConfig::default();
    let request = AiDraftReplyRequestDto {
        message_id: None,
        prompt: "约下周会议".to_owned(),
        tone: Some("礼貌".to_owned()),
    };
    let chat = build_draft_reply_request_prepared(
        request.tone.as_deref().unwrap_or("专业、简洁"),
        request.prompt.trim(),
        None,
        "mailbox-test",
        &config,
    );

    assert_eq!(chat.model, "mailbox-test");
    assert!(chat.messages[0].content.contains("不要声称已经发送"));
    assert!(chat.messages[1].content.contains("约下周会议"));
}

#[test]
fn app_command_error_dto_preserves_code_category_and_retryable_flag() {
    let error = AppCommandErrorDto::from_app_error(AppError::Network {
        code: "IMAP_TIMEOUT".to_owned(),
        message: "连接超时".to_owned(),
        retryable: true,
    });

    assert_eq!(error.code, "IMAP_TIMEOUT");
    assert_eq!(error.category, "network");
    assert_eq!(error.message, "连接超时");
    assert!(error.retryable);
}

#[test]
fn notification_preference_request_builds_folder_override() {
    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();
    let preference = NotificationPreferenceUpsertRequestDto {
        account_id: account_id.to_string(),
        folder_id: Some(folder_id.to_string()),
        mode: "count_only".to_owned(),
        sound: None,
    }
    .into_preference()
    .expect("preference builds");
    let dto = NotificationPreferenceDto::from_preference(&preference);

    assert_eq!(preference.account_id, account_id);
    assert_eq!(preference.folder_id, Some(folder_id));
    assert_eq!(preference.mode, NotificationMode::CountOnly);
    assert!(preference.sound);
    assert_eq!(dto.mode, "count_only");
    assert!(parse_notification_mode("bad").is_err());
}

#[test]
fn do_not_disturb_dto_defaults_vip_suppression_off() {
    let schedule = DoNotDisturbScheduleDto {
        enabled: true,
        start_minute: 22 * 60,
        end_minute: 7 * 60,
        suppress_vip: None,
    }
    .into_schedule();
    let dto = DoNotDisturbScheduleDto::from_schedule(&schedule);

    assert!(schedule.enabled);
    assert!(!schedule.suppress_vip);
    assert!(schedule.is_active_at(2 * 60, false));
    assert!(!schedule.is_active_at(2 * 60, true));
    assert_eq!(dto.suppress_vip, Some(false));
}

#[test]
fn search_dto_uses_stable_field_names_and_safe_highlight_spans() {
    assert_eq!(search_hit_field_as_str(SearchHitField::Subject), "subject");
    assert_eq!(
        search_hit_field_as_str(SearchHitField::AttachmentName),
        "attachment_name"
    );
    let span = SearchHighlightSpanDto::from_span(SearchHighlightSpan {
        text: "发票".to_owned(),
        highlighted: true,
    });

    assert_eq!(span.text, "发票");
    assert!(span.highlighted);
}

#[test]
fn search_sort_parser_accepts_relevance_and_time_aliases() {
    assert_eq!(
        parse_search_sort("relevance").expect("sort parses"),
        SearchSort::Relevance
    );
    assert_eq!(
        parse_search_sort("time_desc").expect("sort parses"),
        SearchSort::CreatedDesc
    );
    assert!(parse_search_sort("random").is_err());
}

#[test]
fn contact_upsert_request_builds_record_with_children() {
    let account_id = Uuid::new_v4();
    let request = ContactUpsertRequestDto {
        account_id: account_id.to_string(),
        contact_id: None,
        display_name: "Alice".to_owned(),
        family_name: None,
        given_name: None,
        sort_key: None,
        source: Some("manual".to_owned()),
        organization: None,
        title: None,
        notes: None,
        vip: Some(true),
        emails: vec![ContactEmailDto {
            email_id: None,
            address: "alice@example.com".to_owned(),
            kind: "work".to_owned(),
            is_primary: true,
        }],
        phones: vec![ContactPhoneDto {
            phone_id: None,
            number: "+1-555-0100".to_owned(),
            kind: "mobile".to_owned(),
        }],
    };

    let record = request.into_record().expect("record builds");

    assert_eq!(record.contact.account_id, account_id);
    assert_eq!(record.contact.source, ContactSource::Manual);
    assert!(record.contact.vip);
    assert_eq!(record.emails[0].kind, ContactEmailKind::Work);
    assert_eq!(record.phones[0].kind, ContactPhoneKind::Mobile);
}

#[test]
fn recipient_autocomplete_dto_exposes_source_and_history_metadata() {
    let contact_id = Uuid::new_v4();
    let suggestion = mailbox_core::ContactAutocompleteSuggestion {
        contact_id: Some(contact_id),
        display_name: Some("Alice".to_owned()),
        address: "alice@example.com".to_owned(),
        source: Some(ContactSource::Enterprise),
        vip: true,
        unsaved: false,
        history_count: 7,
        last_seen_at: Some("2026-06-08 10:00:00".to_owned()),
    };

    let dto = RecipientAutocompleteSuggestionDto::from_suggestion(suggestion);

    assert_eq!(
        dto.contact_id.as_deref(),
        Some(contact_id.to_string().as_str())
    );
    assert_eq!(dto.display_name.as_deref(), Some("Alice"));
    assert_eq!(dto.address, "alice@example.com");
    assert_eq!(dto.source.as_deref(), Some("enterprise"));
    assert!(dto.vip);
    assert!(!dto.unsaved);
    assert_eq!(dto.history_count, 7);
    assert_eq!(dto.last_seen_at.as_deref(), Some("2026-06-08 10:00:00"));
}

#[test]
fn contact_group_dtos_preserve_group_and_expansion_fields() {
    let group = mailbox_core::ContactGroup {
        id: Uuid::new_v4(),
        account_id: Uuid::new_v4(),
        name: "Investors".to_owned(),
        color: Some("#4b7bec".to_owned()),
        sort_order: 2,
        rev: 1,
    };
    let group_dto = ContactGroupDto::from_group(group.clone());
    assert_eq!(group_dto.group_id, group.id.to_string());
    assert_eq!(group_dto.account_id, group.account_id.to_string());
    assert_eq!(group_dto.name, "Investors");

    let expansion = mailbox_core::ContactGroupExpansion {
        group_id: group.id,
        recipients: vec![EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        }],
        requires_confirmation: true,
        skipped_deleted_count: 1,
        deduplicated_count: 2,
    };
    let expansion_dto = ContactGroupExpansionDto::from_expansion(expansion);

    assert_eq!(expansion_dto.group_id, group.id.to_string());
    assert_eq!(expansion_dto.recipients[0].address, "alice@example.com");
    assert!(expansion_dto.requires_confirmation);
    assert_eq!(expansion_dto.skipped_deleted_count, 1);
    assert_eq!(expansion_dto.deduplicated_count, 2);
}

#[test]
fn contact_import_result_dto_preserves_counts_and_failures() {
    let result = ContactImportResult {
        imported_ids: Vec::new(),
        imported_count: 2,
        skipped_conflict_count: 1,
        failed_count: 1,
        failures: vec!["bad card".to_owned()],
    };

    let dto = ContactImportResultDto::from_result(result);

    assert_eq!(dto.imported_count, 2);
    assert_eq!(dto.skipped_conflict_count, 1);
    assert_eq!(dto.failed_count, 1);
    assert_eq!(dto.failures, vec!["bad card"]);
}

#[test]
fn calendar_event_request_builds_event_with_reminders() {
    let account_id = Uuid::new_v4();
    let request = CalendarEventUpsertRequestDto {
        account_id: account_id.to_string(),
        event_id: None,
        title: "Planning".to_owned(),
        start_epoch_secs: 1_000,
        end_epoch_secs: 1_600,
        all_day: Some(false),
        timezone: "Asia/Singapore".to_owned(),
        location: None,
        description: None,
        attendees: vec![ComposeAddressDto {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        }],
        reminders: vec![CalendarReminderDto {
            reminder_id: None,
            event_id: None,
            offset_minutes: -15,
            method: "display".to_owned(),
            triggered: None,
        }],
        rrule: None,
    };

    let event = request.into_event().expect("event builds");

    assert_eq!(event.account_id, account_id);
    assert_eq!(event.attendees[0].address, "alice@example.com");
    assert_eq!(event.reminders[0].event_id, event.id);
    assert_eq!(event.reminders[0].method, CalendarReminderMethod::Display);
}

#[test]
fn calendar_invite_result_dto_preserves_rsvp_fields() {
    let event_id = Uuid::new_v4();
    let dto = CalendarInviteResultDto::from_result(CalendarInviteResult {
        method: "REQUEST".to_owned(),
        partstat: "ACCEPTED".to_owned(),
        event_id: Some(event_id),
        rsvp_reply_required: true,
    });

    assert_eq!(dto.method, "REQUEST");
    assert_eq!(dto.partstat, "ACCEPTED");
    assert_eq!(dto.event_id.as_deref(), Some(event_id.to_string().as_str()));
    assert!(dto.rsvp_reply_required);
    assert_eq!(
        parse_calendar_invite_response("tentative").expect("response parses"),
        CalendarInviteResponse::Tentative
    );
}
