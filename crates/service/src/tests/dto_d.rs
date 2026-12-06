use super::*;

#[test]
fn calendar_sync_state_request_parses_provider_and_tokens() {
    let account_id = Uuid::new_v4();
    let state = CalendarSyncStateUpsertRequestDto {
        account_id: account_id.to_string(),
        provider: "microsoft_graph".to_owned(),
        calendar_id: "primary".to_owned(),
        cursor: None,
        ctag: None,
        delta_token: Some("delta-1".to_owned()),
        last_synced_at_epoch_secs: Some(1_800_000_000),
        last_error_json: None,
    }
    .into_state()
    .expect("sync state builds");
    let dto = CalendarSyncStateDto::from_state(state.clone());

    assert_eq!(state.account_id, account_id);
    assert_eq!(state.provider, CalendarSyncProviderKind::MicrosoftGraph);
    assert_eq!(dto.provider, "microsoft_graph");
    assert_eq!(dto.delta_token.as_deref(), Some("delta-1"));
}

#[test]
fn calendar_sync_operation_request_defaults_to_pending() {
    let account_id = Uuid::new_v4();
    let event_id = Uuid::new_v4();
    let operation = CalendarSyncOperationEnqueueRequestDto {
        operation_id: None,
        account_id: account_id.to_string(),
        provider: "caldav".to_owned(),
        calendar_id: "primary".to_owned(),
        event_id: Some(event_id.to_string()),
        kind: "upload_update".to_owned(),
        status: None,
        payload_json: Some(r#"{"summary":"Planning"}"#.to_owned()),
        remote_etag: Some("etag-1".to_owned()),
        created_at_epoch_secs: 1_800_000_001,
        completed_at_epoch_secs: None,
        error_json: None,
    }
    .into_operation()
    .expect("sync operation builds");
    let dto = CalendarSyncOperationDto::from_operation(operation.clone());

    assert_eq!(operation.provider, CalendarSyncProviderKind::CalDav);
    assert_eq!(operation.kind, CalendarSyncOperationKind::UploadUpdate);
    assert_eq!(operation.status, CalendarSyncOperationStatus::Pending);
    assert_eq!(dto.status, "pending");
    assert_eq!(dto.event_id.as_deref(), Some(event_id.to_string().as_str()));
}

#[test]
fn calendar_sync_conflict_request_preserves_remote_payload() {
    let account_id = Uuid::new_v4();
    let event_id = Uuid::new_v4();
    let conflict = CalendarSyncConflictRecordRequestDto {
        conflict_id: None,
        account_id: account_id.to_string(),
        provider: "graph".to_owned(),
        calendar_id: "work".to_owned(),
        event_id: event_id.to_string(),
        local_rev: 4,
        remote_etag: Some("etag-remote".to_owned()),
        remote_payload_json: r#"{"subject":"Remote"}"#.to_owned(),
        detected_at_epoch_secs: 1_800_000_100,
        resolved_at_epoch_secs: None,
        resolution: None,
    }
    .into_conflict()
    .expect("sync conflict builds");
    let dto = CalendarSyncConflictDto::from_conflict(conflict.clone());

    assert_eq!(conflict.provider, CalendarSyncProviderKind::MicrosoftGraph);
    assert_eq!(conflict.event_id, event_id);
    assert_eq!(dto.remote_payload_json, r#"{"subject":"Remote"}"#);
    assert!(parse_calendar_sync_provider("unknown").is_err());
}

#[test]
fn task_request_builds_task_with_backlink_fields() {
    let account_id = Uuid::new_v4();
    let message_id = Uuid::new_v4();
    let request = TaskUpsertRequestDto {
        account_id: account_id.to_string(),
        task_id: None,
        title: "Follow up".to_owned(),
        description: Some("Call back".to_owned()),
        due_at_epoch_secs: Some(1_000),
        reminder_at_epoch_secs: Some(900),
        priority: "high".to_owned(),
        status: None,
        completed_at_epoch_secs: None,
        source_account_id: Some(account_id.to_string()),
        source_message_id: Some(message_id.to_string()),
    };

    let task = request.into_task().expect("task builds");
    let dto = TaskDto::from_task(task.clone());

    assert_eq!(task.account_id, account_id);
    assert_eq!(task.priority, TaskPriority::High);
    assert_eq!(task.status, TaskStatus::Open);
    assert_eq!(task.source_message_id, Some(message_id));
    assert_eq!(dto.priority, "high");
}

#[test]
fn compose_policy_blocks_external_recipients_for_read_only_self_send_accounts() {
    let account = Account {
        id: Uuid::new_v4(),
        email: "exampleuser@example.com".to_owned(),
        display_name: "Corporate".to_owned(),
        protocol: mailbox_core::ProtocolKind::Exchange,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let mut config = AppConfig::default();
    config.account_policies.insert(
        account.email.clone(),
        mailbox_core::AccountPolicy {
            read_only: true,
            allow_self_send_tests: true,
            allow_read_tests: true,
            allow_automated_tests: true,
            allow_write_tests: false,
            temporary: false,
            skip_credentials: false,
            note: None,
        },
    );
    let mut draft = outbound_for_test(&account.email);
    draft.to = vec![EmailAddress {
        display_name: None,
        address: "external@example.com".to_owned(),
    }];

    assert!(compose_policy_allows_recipients(&account, &config, &draft).is_err());

    draft.to = vec![EmailAddress {
        display_name: None,
        address: account.email.clone(),
    }];
    assert!(compose_policy_allows_recipients(&account, &config, &draft).is_ok());
}

#[test]
fn compose_policy_without_account_policies_allows_any_recipient() {
    // 无 account_policies 时不拦截；只读保护必须显式配置。
    let account = Account {
        id: Uuid::new_v4(),
        email: "any-corp@example.com".to_owned(),
        display_name: "Corp".to_owned(),
        protocol: mailbox_core::ProtocolKind::Exchange,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let mut draft = outbound_for_test(&account.email);
    draft.to = vec![EmailAddress {
        display_name: None,
        address: "external@example.com".to_owned(),
    }];

    assert!(compose_policy_allows_recipients(&account, &AppConfig::default(), &draft).is_ok());
}

#[test]
fn compose_policy_matches_account_email_case_insensitively() {
    let account = Account {
        id: Uuid::new_v4(),
        email: "Ops@Example.COM".to_owned(),
        display_name: "Ops".to_owned(),
        protocol: mailbox_core::ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let mut config = AppConfig::default();
    config.account_policies.insert(
        "ops@example.com".to_owned(),
        mailbox_core::AccountPolicy {
            read_only: true,
            allow_self_send_tests: false,
            allow_read_tests: true,
            allow_automated_tests: true,
            allow_write_tests: false,
            temporary: false,
            skip_credentials: false,
            note: None,
        },
    );
    let mut draft = outbound_for_test(&account.email);
    draft.to = vec![EmailAddress {
        display_name: None,
        address: "external@example.com".to_owned(),
    }];
    assert!(compose_policy_allows_recipients(&account, &config, &draft).is_err());
}

#[test]
fn server_write_policy_matches_email_case_insensitively() {
    let account = Account {
        id: Uuid::new_v4(),
        email: "ops@example.com".to_owned(),
        display_name: "Ops".to_owned(),
        protocol: mailbox_core::ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let mut config = AppConfig::default();
    config.account_policies.insert(
        "OPS@EXAMPLE.COM".to_owned(),
        mailbox_core::AccountPolicy {
            read_only: true,
            allow_self_send_tests: false,
            allow_read_tests: true,
            allow_automated_tests: true,
            allow_write_tests: false,
            temporary: false,
            skip_credentials: false,
            note: None,
        },
    );
    let error = account_allows_server_write_operations(&account, &config)
        .expect_err("uppercase policy key must still block writes");
    assert!(error.contains("read-only"), "{error}");
}
