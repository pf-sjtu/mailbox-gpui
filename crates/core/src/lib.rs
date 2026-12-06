#![allow(clippy::wildcard_imports)]
//! 平台无关的 mailbox 领域核心。

pub mod classify;
pub mod compose;
pub mod config;
pub mod config_engine;
pub mod credentials;
pub mod deid;
pub mod discovery;
pub mod error;
pub mod folder_mapping;
pub mod llm;
pub mod metrics;
pub mod model;
pub mod oauth;
pub mod preview;
pub mod providers;
pub mod rules;
pub mod security;
pub mod spam;

pub use classify::{
    CategoryBucket, CategorySource, ClassificationResult, ClassifyInput, L0ClassifyRecord,
    MergedClassification, StoredClassificationState, SubKind, classify_message_l0,
    extract_otp_code, merge_classification,
};
pub use compose::{
    DraftAutosavePolicy, LargeAttachmentDecision, LargeAttachmentPolicy, RenderedTemplate,
    SignatureAppliedBody, apply_signature_to_body, render_mail_template,
};
pub use config::{
    APP_NAME, AccountPolicy, AiTriageConfig, AppConfig, AppLockConfig, AppPaths,
    DatabaseEncryptionConfig, DeidConfig, JEV_ALTERNATE_BASE_URL, JEV_ALTERNATE_MODEL,
    JEV_DEFAULT_BASE_URL, JEV_DEFAULT_MODEL, JevConfig, LayoutPreferenceDto, LlmConfig,
    NotificationSettings, OAuthConfig, StoragePolicyConfig, SyncPreferences, TempMailConfig,
    ThemePreferenceDto, UnsubscribeConfig,
};
pub use config_engine::{AccountConfigEngine, AccountConfigResolution, ConfigResolutionSource};
pub use credentials::{
    CredentialTarget, NativeCredentialStore, SecretStore, chunk_secret, secret_fits_windows_keyring,
};
pub use deid::{
    DEID_PROTOCOL_MAJOR, DeidClient, DeidDetectResponse, DeidEntity, DeidHealth, DeidSpan,
    RedactOutcome,
};
pub use discovery::{
    MxRecord, SrvRecord, SrvService, fetch_microsoft_autodiscover, fetch_mozilla_autoconfig,
    fetch_mx_records, fetch_srv_records, microsoft_autodiscover_urls, mozilla_autoconfig_urls,
    parse_microsoft_autodiscover, parse_mozilla_autoconfig, resolve_from_srv_records,
};
pub use error::{AppError, AppResult};
pub use folder_mapping::{
    GmailLabelMutation, decode_imap_utf7, imap_folder_path, imap_folder_role, infer_special_use,
    plan_gmail_archive, plan_gmail_label_move, special_use_from_exact_mailbox_name,
    special_use_from_imap_attributes, special_use_from_mailbox_name, terminal_folder_name,
    well_known_folder_role,
};
pub use llm::{
    JevClientConfig, JevProtocol, JevScore, LlmChatMessage, LlmChatRequest, LlmClientConfig,
    LlmFunctionDefinition, LlmRole, LlmToolDefinition, build_jev_emulation_prompt,
    build_jev_emulation_request, build_jev_evaluation_model_payload, build_jev_systemone_payload,
    build_llm_chat_completion_payload, criteria_levels, draft_reply_submit_tool,
    draft_reply_tool_parameters_schema, extract_jev_answers, extract_json_object_from_text,
    format_draft_reply_from_json, format_message_summary_from_json,
    format_thread_summary_from_json, inbox_summary_submit_tool,
    inbox_summary_tool_parameters_schema, level_from_position, message_summary_submit_tool,
    message_summary_tool_parameters_schema, parse_jev_score, parse_llm_chat_completion_response,
    parse_llm_tool_call_arguments, parse_message_summary_json, response_format_json_object,
    send_jev_questions, send_llm_chat_completion, send_llm_chat_completion_guarded,
    send_llm_chat_completion_raw, send_llm_structured_json, send_llm_structured_json_guarded,
    thread_summary_submit_tool, thread_summary_tool_parameters_schema, tool_choice_function,
    unsubscribe_submit_tool, unsubscribe_tool_parameters_schema,
};
pub use metrics::{
    MetricRecord, MetricsCollector, MetricsSummary, Timer, get_metrics, get_summary,
    metrics_elapsed, record_operation,
};
pub use model::{
    Account, AccountId, AccountProxyConfig, AccountServerConfig, AccountStatus, AuthType,
    CalendarEvent, CalendarEventId, CalendarInviteResponse, CalendarInviteResult, CalendarReminder,
    CalendarReminderId, CalendarReminderMethod, CalendarSyncConflict, CalendarSyncConflictId,
    CalendarSyncOperation, CalendarSyncOperationId, CalendarSyncOperationKind,
    CalendarSyncOperationStatus, CalendarSyncProviderKind, CalendarSyncState, Contact,
    ContactAutocompleteSuggestion, ContactEmail, ContactEmailId, ContactEmailKind, ContactGroup,
    ContactGroupExpansion, ContactGroupId, ContactGroupMember, ContactId, ContactImportResult,
    ContactPhone, ContactPhoneId, ContactPhoneKind, ContactRecord, ContactSource, CredentialKind,
    CryptoKeyId, CryptoKeyKind, CryptoKeyRecord, CryptoTrustLevel, DoNotDisturbSchedule,
    EmailAddress, Folder, FolderId, FolderLocalMeta, FolderQuota, FolderSyncScope, Identity,
    IdentityId, ImapFolderState, ImapMessageUid, JmapAccountState, JmapMessageMapping,
    MailTemplate, MailTemplateId, MessageEnvelope, MessageId, NewMailNotification,
    NewMailNotificationDecision, NewMailToastSummary, NotificationMode, NotificationPreference,
    NotificationPriority, OutboxOperation, OutboxOperationId, OutboxOperationKind,
    OutboxOperationStatus, ProtocolKind, ProxyKind, ReadReceiptResponsePolicy, SavedSearch,
    SavedSearchId, ScheduledSend, ScheduledSendId, ScheduledSendStatus, Signature, SignatureId,
    SpecialUse, TaskId, TaskItem, TaskPriority, TaskStatus, TempMailAddressId,
    TempMailLocalAddress, ThreadId, ThreadSummary, ThreadingMode, compute_thread_id,
    normalize_thread_subject,
};
pub use oauth::{
    OAuthAuthorizationRequest, OAuthProvider, OAuthTokenSet, THUNDERBIRD_GOOGLE_OAUTH_CLIENT_ID,
    THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID, build_oauth_authorization_url, exchange_oauth_code,
    is_definitive_oauth_token_rejection, oauth_redirect_url, oauth_request_was_not_sent,
    refresh_oauth_token, xoauth2_initial_response, xoauth2_initial_response_base64,
};
pub use providers::{
    ImapAuthKind, MailProviderPreset, MailServerOverrides, MailServerPreset, ProviderCatalog,
    ResolvedMailProviderConfig, SocketSecurity,
};
pub use rules::{
    ConditionField, ConditionOp, DEFAULT_MAX_FORWARD_HOPS, FORWARD_MARKER_HEADER, ForwardDecision,
    ForwardStatus, ForwardTarget, MailRule, MessageMatchContext, RuleAction, RuleActionKind,
    RuleCondition, RuleMatchKind, RuleOutcome, VacationDecision, addresses_from_rfc822_header,
    apply_rules, apply_rules_with_headers, compile_rule_to_sieve, compile_rules_to_sieve,
    condition_matches, evaluate_forward, evaluate_vacation, is_system_mail, parse_rfc822_headers,
    rule_matches, trace_rules,
};
pub use security::{
    MailSecurityScanResult, RemoteResourceCandidate, RemoteResourceKind, SuspiciousLinkFinding,
    SuspiciousLinkReason, scan_mail_html_security,
};
pub use spam::{
    BayesLabel, BayesTokenCounts, SenderFilter, SenderFilterKind, SenderFilterScope,
    SenderListDecision, SpamSignals, email_domain, evaluate_sender, normalize_email,
    parse_spam_signals, tokenize_for_bayes,
};
