//! Mailbox 的进程内业务服务、后台调度与诊断入口。

pub mod account;
pub mod agent_api;
pub mod ai;
pub mod calendar;
pub mod config_commands;
pub mod contacts;
pub mod crypto;
mod database;
pub mod diagnostics;
pub mod dtos;
mod ews_sync;
pub mod folder;
pub mod maintenance;
mod maintenance_cache;
mod maintenance_scan;
pub mod message;
pub mod network_policy;
pub mod notifications;
pub mod outbox_worker;
pub mod platform;
mod protocol_probe;
mod read_cancellation;
pub mod rules;
pub mod runtime;
pub mod stats;
pub mod storage_archive;
pub mod sync_commands;
pub mod system;
pub mod task;
pub mod tempmail;
pub mod tray;
pub mod unsubscribe;

#[allow(unused_imports, clippy::wildcard_imports)]
pub(crate) use {
    account::*, ai::*, calendar::*, contacts::*, crypto::*, dtos::*, folder::*, message::*,
    notifications::*, rules::*, system::*, task::*, tempmail::*,
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use mailbox_backends::{
    EwsClient, EwsConnectionConfig, OutboundAttachment, OutboundMessage, SmtpAuth, SmtpBackendAuth,
    SmtpClient, SmtpConnectionConfig, build_mime_message, build_mime_message_with_id,
    expand_bulk_single_recipient,
};
use mailbox_core::{
    Account, AccountConfigEngine, AccountConfigResolution, AccountProxyConfig, AccountServerConfig,
    AccountStatus, AppConfig, AppError, AppPaths, AuthType, ConfigResolutionSource, Contact,
    ContactAutocompleteSuggestion, ContactEmail, ContactEmailKind, ContactGroup,
    ContactGroupExpansion, ContactGroupMember, ContactImportResult, ContactPhone, ContactPhoneKind,
    ContactRecord, ContactSource, CredentialKind, CredentialTarget, CryptoKeyKind, CryptoKeyRecord,
    CryptoTrustLevel, DoNotDisturbSchedule, EmailAddress, Folder, Identity,
    LargeAttachmentDecision, LargeAttachmentPolicy, LayoutPreferenceDto, LlmChatMessage,
    LlmChatRequest, LlmClientConfig, LlmRole, MailSecurityScanResult, MailServerOverrides,
    MailServerPreset, MailTemplate, NewMailNotification, NewMailNotificationDecision,
    NewMailToastSummary, NotificationMode, NotificationPreference, NotificationPriority,
    OAuthProvider, OutboxOperation, OutboxOperationKind, OutboxOperationStatus, ProtocolKind,
    ProxyKind, RemoteResourceCandidate, RemoteResourceKind, ScheduledSend, ScheduledSendStatus,
    SecretStore, Signature, SocketSecurity, SpecialUse, SuspiciousLinkFinding,
    SuspiciousLinkReason, TaskItem, TaskPriority, TaskStatus, ThemePreferenceDto, ThreadingMode,
    apply_signature_to_body, build_oauth_authorization_url, exchange_oauth_code, infer_special_use,
    refresh_oauth_token, render_mail_template, scan_mail_html_security,
};
use mailbox_storage::AppSecretStore;
pub use mailbox_storage::{
    AdvancedSearchQuery, SEARCH_OPERATORS, SearchAst, SearchDate, SearchDiagnostic, SearchField,
    SearchFlag, SearchScope, SearchSort, SearchToken, SearchWord, UnknownSearch,
    parse_advanced_search_at, parse_advanced_search_syntax, parse_quoted_search_values,
    quote_if_needed, quote_search_value, split_search_tokens, unquote_search_value,
};
use mailbox_storage::{BlobStore, MailboxStore, SearchHighlightSpan, SearchHitField};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

/// 本机 UI 采集进程所需的夹具存储接口。
#[cfg(feature = "ui-harness")]
pub mod ui_harness {
    pub use mailbox_storage::{AppSecretStore, BlobStore, MailboxStore};
}

/// 在命令行指定了诊断或存储管理操作时执行，并返回进程退出码。
#[must_use]
pub fn run_cli_mode_if_requested() -> Option<i32> {
    if let Some(code) = storage_archive::run_cli(std::env::args_os().skip(1)) {
        return Some(code);
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    if has(diagnostics::global_layout::MODE) {
        eprintln!("{}", diagnostics::global_layout::NATIVE_LAYOUT_REQUIRED);
        return Some(2);
    }
    if has("--diagnostic-reader") {
        return Some(diagnostic_exit(sync_commands::run_reader_diagnostic(), 1));
    }

    let importance = has("--diagnostic-importance");
    let toast = has("--diagnostic-toast");
    let sync = has("--diagnostic-sync");
    let deid = has("--diagnostic-deid");
    if !(importance || toast || sync || deid) {
        return None;
    }
    let Some(_instance_lock) = runtime::lock_instance_without_wakeup() else {
        if !importance {
            eprintln!("MAILBOX_DIAGNOSTIC_LOCK_UNAVAILABLE");
        }
        return Some(2);
    };
    if let Err(error) = storage_archive::ensure_startup_storage_ready() {
        eprintln!("{error}");
        return Some(2);
    }
    if importance {
        return Some(match ai::importance_audit::run_cli() {
            Ok(true) => 0,
            Ok(false) => 2,
            Err(error) => diagnostic_exit(Err(error), 1),
        });
    }
    if toast {
        let result = notifications::native::diagnostic_toast();
        println!(
            "{}",
            json!({"stage":"notification_probe","status":if result.is_ok(){"accepted"}else{"failed"},"errorCode":result.err()})
        );
        return Some(0);
    }
    Some(diagnostic_exit(
        if sync {
            runtime::diagnostic_sync()
        } else {
            runtime::diagnostic_deid()
        },
        1,
    ))
}

fn diagnostic_exit(result: Result<(), impl std::fmt::Display>, error_code: i32) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            error_code
        }
    }
}

/// 取得主实例的进程锁，或将启动请求转交给已运行的实例。
///
/// 返回的通知标识可用于决定是否立即显示主窗。用
/// `notifications::open::notification_take_open_target` 消费已验证的完整目标。
/// 保存锁守卫直到应用退出。
///
/// # Errors
///
/// 本地存储无法进入可启动状态时返回错误。
pub fn acquire_single_instance_for_gui()
-> Result<Option<(runtime::InstanceLockGuard, Option<Uuid>)>, String> {
    let activation = std::env::args_os().skip(1).find_map(|arg| {
        arg.to_str()
            .and_then(notifications::open::message_from_activation)
    });
    let Some(lock) = runtime::lock_instance(activation) else {
        return Ok(None);
    };
    storage_archive::ensure_startup_storage_ready()?;
    if let Some(message) = activation {
        notifications::open::enqueue_open(message);
    }
    Ok(Some((lock, activation)))
}

/// 启动本地服务及后台任务。桌面宿主须先取得进程锁。
pub fn start_services(host: platform::AppHost, observe_only: bool) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if network_policy::require_network_access().is_err() {
        return;
    }
    STARTED.get_or_init(|| {
        platform::init_runtime(host.runtime_handle().clone());
        tray::register_host(host.clone());
        agent_api::initialize(host.clone(), observe_only);
        runtime::register_wakeup_handler(tray::request_wakeup_main_window);
        #[cfg(windows)]
        if !observe_only {
            notifications::open::refresh_existing_uri_handler();
        }
        if let Err(error) = database::service() {
            eprintln!("[setup] database not ready: {error}");
        }
        if !observe_only && let Err(error) = account::replay_pending_account_deletes() {
            eprintln!("[setup] replay_pending_account_deletes failed: {error}");
        }
        runtime::start(host, !observe_only);
        #[cfg(windows)]
        runtime::start_native_recovery_monitor();
        if !observe_only {
            outbox_worker::spawn_outbox_worker();
            maintenance::spawn_maintenance_worker();
            message::spawn_snooze_worker();
            ai::triage::spawn_triage_worker();
            ai::jev::spawn_jev_worker();
            ai::deid::spawn_deid_server_if_enabled();
            std::thread::spawn(heal_search_index_after_start);
        }
    });
}

fn heal_search_index_after_start() {
    std::thread::sleep(Duration::from_secs(30));
    if let Err(error) = system::heal_encoded_subjects() {
        eprintln!("[setup] heal_encoded_subjects failed: {error}");
    }
    if let Err(error) = system::reindex_missing_search_index() {
        eprintln!("[setup] reindex_missing_search_index failed: {error}");
    }
    if let Err(error) = system::heal_missing_dates() {
        eprintln!("[setup] heal_missing_dates failed: {error}");
    }
}

/// 停止原生恢复监控和托管脱敏服务，供 GUI 在退出进程前调用。
pub fn shutdown_services() {
    agent_api::shutdown();
    #[cfg(windows)]
    runtime::stop_native_recovery_monitor();
    ai::deid::terminate_managed_server();
}

#[cfg(test)]
mod tests;
