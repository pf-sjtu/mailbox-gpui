//! 隔离配置下验收真实 IMAP 阅读与远端附件。回执不含邮件身份、名称或正文。

use super::attachment::{diagnostic_remote_attachment_save, save_exact};
use super::body::message_get_body;
use super::body_preview::{ReaderBodyResult, message_open_reader};
use super::dto::{MessageBodyDto, MessageBodyRequestDto};
use mailbox_core::{AccountStatus, AppConfig, AppPaths, AuthType, ImapMessageUid, ProtocolKind};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as _,
    fs,
    io::Read as _,
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Serialize)]
struct ReaderReceipt {
    passed: bool,
    result_kind: &'static str,
    first_reader_ms: u128,
    discovered_wire_size: u64,
    partial_cache_after_save: bool,
    saved_attachment_bytes: u64,
}

#[derive(Serialize)]
struct ExchangeReaderReceipt {
    passed: bool,
    result_kind: &'static str,
    first_reader_ms: u128,
    second_reader_ms: u128,
    item_id_preserved: bool,
    #[serde(flatten)]
    parts: ExchangeAttachmentReceipt,
}

#[derive(Default, Serialize)]
struct ExchangeAttachmentReceipt {
    attachment_count: usize,
    embedded_image_count: usize,
    saved_file_bytes: u64,
    saved_image_bytes: u64,
    saved_image_sha256: Option<String>,
}

/// 该入口不启动界面或应用后台调度。只接受隔离库中的一封已读邮件。
pub(crate) fn run_reader_diagnostic() -> Result<(), String> {
    if !crate::runtime::is_observation_mode() || !crate::runtime::diagnostic_uses_existing_oauth() {
        return Err("READER_DIAGNOSTIC_MODE_REQUIRED".into());
    }
    let message = std::env::args()
        .find_map(|arg| {
            arg.strip_prefix("--message=")
                .and_then(|value| Uuid::parse_str(value).ok())
        })
        .ok_or("READER_DIAGNOSTIC_MESSAGE_REQUIRED")?;
    let expected_dir = std::env::args()
        .find_map(|arg| {
            arg.strip_prefix("--diagnostic-config-dir=")
                .map(PathBuf::from)
        })
        .ok_or("READER_DIAGNOSTIC_CONFIG_REQUIRED")?;
    let paths = AppPaths::default_paths().map_err(|_| "READER_DIAGNOSTIC_CONFIG_REQUIRED")?;
    let actual_dir =
        fs::canonicalize(paths.config_dir()).map_err(|_| "READER_DIAGNOSTIC_CONFIG_REQUIRED")?;
    if fs::canonicalize(expected_dir).ok().as_ref() != Some(&actual_dir)
        || !paths.settings_file().is_file()
        || !paths.database_file().is_file()
    {
        return Err("READER_DIAGNOSTIC_CONFIG_MISMATCH".into());
    }
    let config =
        AppConfig::load_from_paths(&paths).map_err(|_| "READER_DIAGNOSTIC_CONFIG_INVALID")?;
    if !isolated_settings(&config) {
        return Err("READER_DIAGNOSTIC_CONFIG_NOT_ISOLATED".into());
    }
    let _instance = crate::runtime::lock_instance_without_wakeup()
        .ok_or("READER_DIAGNOSTIC_INSTANCE_ACTIVE")?;
    crate::storage_archive::ensure_startup_storage_ready()
        .map_err(|_| "READER_DIAGNOSTIC_STORAGE_NOT_READY")?;
    let download_dir = actual_dir.join("diagnostic-attachments");
    let receipt_path = actual_dir.join("diagnostic-reader.json");
    if download_dir.exists() || receipt_path.exists() {
        return Err("READER_DIAGNOSTIC_OUTPUT_EXISTS".into());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "READER_DIAGNOSTIC_RUNTIME_FAILED")?;
    let exchange_full = std::env::args_os().any(|arg| arg == "--diagnostic-exchange-reader");
    let receipt = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(110), async {
            if exchange_full {
                serde_json::to_value(check_exchange_reader(config, message, download_dir).await?)
            } else {
                serde_json::to_value(check_reader(config, message, download_dir).await?)
            }
            .map_err(|_| "READER_DIAGNOSTIC_RECEIPT_FAILED".to_owned())
        })
        .await
        .map_err(|_| "READER_DIAGNOSTIC_TIMED_OUT")?
    })?;
    let file =
        fs::File::create_new(receipt_path).map_err(|_| "READER_DIAGNOSTIC_RECEIPT_FAILED")?;
    serde_json::to_writer(file, &receipt).map_err(|_| "READER_DIAGNOSTIC_RECEIPT_FAILED".into())
}

async fn check_exchange_reader(
    config: AppConfig,
    message: Uuid,
    download_dir: PathBuf,
) -> Result<ExchangeReaderReceipt, String> {
    let database = crate::database::service().map_err(|_| "READER_DIAGNOSTIC_STORAGE_NOT_READY")?;
    let item_id = database
        .read(move |store| {
            let accounts = store.list_accounts()?;
            let [account] = accounts.as_slice() else {
                return Ok(None);
            };
            let envelope = store.message_envelope(message)?;
            if account.protocol != ProtocolKind::Exchange
                || account.status != AccountStatus::Active
                || envelope.account_id != account.id
                || !envelope.seen
                || !config
                    .account_policies
                    .keys()
                    .any(|email| email.eq_ignore_ascii_case(&account.email))
            {
                return Ok(None);
            }
            store.ews_item_id(message)
        })
        .await
        .map_err(|_| "READER_DIAGNOSTIC_STORAGE_NOT_READY")?
        .ok_or("READER_DIAGNOSTIC_EXCHANGE_MESSAGE_REQUIRED")?;
    let request = || MessageBodyRequestDto {
        message_id: message.to_string(),
        request_id: Some(Uuid::new_v4()),
    };
    let started = Instant::now();
    let first = message_get_body(request())
        .await
        .map_err(|error| diagnostic_error("READER_DIAGNOSTIC_EXCHANGE_OPEN_FAILED", &error))?;
    let first_reader_ms = started.elapsed().as_millis();
    let started = Instant::now();
    let cached = message_get_body(request())
        .await
        .map_err(|error| diagnostic_error("READER_DIAGNOSTIC_EXCHANGE_REOPEN_FAILED", &error))?;
    let second_reader_ms = started.elapsed().as_millis();
    let item_id_preserved = database
        .read(move |store| {
            let delete_payload = crate::message::remote_delete_payload(store, message);
            Ok(
                store.ews_item_id(message)?.as_deref() == Some(item_id.as_str())
                    && store.message_envelope(message)?.seen
                    && delete_payload
                        .as_ref()
                        .and_then(|value| value["ews_item_id"].as_str())
                        == Some(item_id.as_str()),
            )
        })
        .await
        .map_err(|_| "READER_DIAGNOSTIC_STORAGE_NOT_READY")?;
    if !first.downloaded
        || cached.downloaded
        || first.text != cached.text
        || first.html != cached.html
        || first.attachments.len() != cached.attachments.len()
        || first.text.trim().is_empty()
            && first
                .html
                .as_ref()
                .is_none_or(|html| html.trim().is_empty())
        || !item_id_preserved
    {
        return Err("READER_DIAGNOSTIC_EXCHANGE_POSTCONDITION_FAILED".into());
    }
    let parts = check_exchange_saved_parts(message, &download_dir, &cached).await?;
    Ok(ExchangeReaderReceipt {
        passed: true,
        result_kind: "exchange",
        first_reader_ms,
        second_reader_ms,
        item_id_preserved,
        parts,
    })
}

async fn check_exchange_saved_parts(
    message: Uuid,
    download_dir: &std::path::Path,
    cached: &MessageBodyDto,
) -> Result<ExchangeAttachmentReceipt, String> {
    let embedded_image_count = cached
        .html
        .as_deref()
        .map_or(0, |html| html.matches("data:image/").count());
    let mut receipt = ExchangeAttachmentReceipt {
        attachment_count: cached.attachments.len(),
        embedded_image_count,
        ..ExchangeAttachmentReceipt::default()
    };
    if !cached.attachments.is_empty() {
        fs::create_dir(download_dir).map_err(|_| "READER_DIAGNOSTIC_SAVE_DIR_FAILED")?;
        let image = cached
            .attachments
            .iter()
            .find(|part| part.is_inline && part.mime_type.starts_with("image/"));
        let file = cached.attachments.iter().find(|part| !part.is_inline);
        for (name, attachment) in [("image", image), ("file", file)] {
            let Some(part) = attachment else { continue };
            let path = download_dir.join(name);
            save_exact(
                message.to_string(),
                part.filename.clone(),
                part.attachment_index,
                path.clone(),
            )
            .await
            .map_err(|error| {
                diagnostic_error("READER_DIAGNOSTIC_EXCHANGE_SAVE_FAILED", &error.to_string())
            })?;
            let bytes = fs::metadata(&path)
                .map_err(|_| "READER_DIAGNOSTIC_SAVED_FILE_MISSING")?
                .len();
            if bytes != part.size {
                return Err("READER_DIAGNOSTIC_SAVED_SIZE_MISMATCH".to_owned());
            }
            if name == "image" {
                receipt.saved_image_bytes = bytes;
                let mut image =
                    fs::File::open(path).map_err(|_| "READER_DIAGNOSTIC_SAVED_FILE_MISSING")?;
                let mut hash = Sha256::new();
                let mut buffer = [0; 8192];
                loop {
                    let count = image
                        .read(&mut buffer)
                        .map_err(|_| "READER_DIAGNOSTIC_SAVED_FILE_UNREADABLE")?;
                    if count == 0 {
                        break;
                    }
                    hash.update(&buffer[..count]);
                }
                let mut digest = String::with_capacity(64);
                for byte in hash.finalize() {
                    write!(digest, "{byte:02x}").map_err(|_| "READER_DIAGNOSTIC_RECEIPT_FAILED")?;
                }
                receipt.saved_image_sha256 = Some(digest);
            } else {
                receipt.saved_file_bytes = bytes;
            }
        }
    }
    Ok(receipt)
}

fn isolated_settings(config: &AppConfig) -> bool {
    config
        .sync
        .as_ref()
        .is_some_and(|prefs| !prefs.auto_sync_enabled)
        && config
            .notifications
            .as_ref()
            .is_some_and(|prefs| !prefs.system_enabled)
        && !config.app_lock.enabled
        && !config.llm.enabled
        && !config.deid.enabled
        && !config.jev.enabled
        && !config.ai_triage.auto_download_enabled
        && !config.ai_triage.auto_summary_enabled
        && !config.temp_mail.auto_grant_send
        && config.account_policies.len() == 1
        && config
            .account_policies
            .values()
            .all(|policy| policy.read_only && !policy.skip_credentials)
}

async fn check_reader(
    config: AppConfig,
    message: Uuid,
    download_dir: PathBuf,
) -> Result<ReaderReceipt, String> {
    let database = crate::database::service().map_err(|_| "READER_DIAGNOSTIC_STORAGE_NOT_READY")?;
    let mapping = database
        .read(move |store| cold_mapping(store, &config, message))
        .await
        .map_err(|_| "READER_DIAGNOSTIC_STORAGE_NOT_READY")?
        .ok_or("READER_DIAGNOSTIC_COLD_MESSAGE_REQUIRED")?;
    let started = Instant::now();
    let result = message_open_reader(MessageBodyRequestDto {
        message_id: message.to_string(),
        request_id: Some(Uuid::new_v4()),
    })
    .await
    .map_err(|error| diagnostic_error("READER_DIAGNOSTIC_OPEN_FAILED", &error))?;
    let first_reader_ms = started.elapsed().as_millis();
    if !matches!(result, ReaderBodyResult::Preview { preview } if !preview.text.is_empty()) {
        return Err("READER_DIAGNOSTIC_READABLE_PREVIEW_REQUIRED".into());
    }
    let wire_size = database
        .read(move |store| store.imap_message_wire_size(message))
        .await
        .map_err(|_| "READER_DIAGNOSTIC_STORAGE_NOT_READY")?
        .filter(|size| *size >= 1024 * 1024)
        .ok_or("READER_DIAGNOSTIC_LARGE_SIZE_REQUIRED")?;
    fs::create_dir(&download_dir).map_err(|_| "READER_DIAGNOSTIC_OUTPUT_FAILED")?;
    let saved_attachment_bytes = diagnostic_remote_attachment_save(message, download_dir)
        .await
        .map_err(|error| {
            diagnostic_error("READER_DIAGNOSTIC_ATTACHMENT_FAILED", &error.to_string())
        })?;
    let stable = database
        .read(move |store| {
            Ok(
                store.imap_uid_by_message_id(message)?.as_ref() == Some(&mapping)
                    && store.message_envelope(message)?.seen
                    && store
                        .message_body_ref_state(message)?
                        .is_some_and(|(_, partial)| partial),
            )
        })
        .await
        .map_err(|_| "READER_DIAGNOSTIC_STORAGE_NOT_READY")?;
    if !stable {
        return Err("READER_DIAGNOSTIC_POSTCONDITION_FAILED".into());
    }
    Ok(ReaderReceipt {
        passed: true,
        result_kind: "preview",
        first_reader_ms,
        discovered_wire_size: wire_size,
        partial_cache_after_save: true,
        saved_attachment_bytes,
    })
}

fn diagnostic_error(stage: &str, error: &str) -> String {
    format!("{stage}: {}", crate::runtime::stable_error_code(error))
}

fn cold_mapping(
    store: &mailbox_storage::MailboxStore,
    config: &AppConfig,
    message: Uuid,
) -> mailbox_core::AppResult<Option<ImapMessageUid>> {
    let accounts = store.list_accounts()?;
    let [account] = accounts.as_slice() else {
        return Ok(None);
    };
    if account.protocol != ProtocolKind::ImapSmtp
        || account.auth_type != AuthType::OAuth2
        || account.status != AccountStatus::Active
        || !config
            .account_policies
            .keys()
            .any(|email| email.eq_ignore_ascii_case(&account.email))
    {
        return Ok(None);
    }
    let envelope = store.message_envelope(message)?;
    if envelope.account_id != account.id
        || !envelope.seen
        || store.imap_message_wire_metadata(message)? != Some((account.id, None))
        || store.message_body_ref_state(message)?.is_some()
    {
        return Ok(None);
    }
    store.imap_uid_by_message_id(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailbox_core::{ImapFolderState, NotificationSettings, SpecialUse, SyncPreferences};

    fn isolated_config(email: &str) -> AppConfig {
        let mut config = AppConfig {
            sync: Some(SyncPreferences {
                auto_sync_enabled: false,
                ..SyncPreferences::default()
            }),
            notifications: Some(NotificationSettings {
                system_enabled: false,
                sound_enabled: false,
            }),
            account_policies: [(
                email.to_owned(),
                serde_json::from_value(serde_json::json!({
                    "read_only": true
                }))
                .unwrap(),
            )]
            .into(),
            ..AppConfig::default()
        };
        config.ai_triage.auto_download_enabled = false;
        config.ai_triage.auto_summary_enabled = false;
        config.temp_mail.auto_grant_send = false;
        config
    }

    #[test]
    fn reader_diagnostic_requires_isolation_and_redacts_errors() {
        assert!(!isolated_settings(&AppConfig::default()));
        let mut config = isolated_config("fixture@example.test");
        assert!(isolated_settings(&config));
        config.sync.as_mut().unwrap().auto_sync_enabled = true;
        assert!(!isolated_settings(&config));
        assert_eq!(
            diagnostic_error(
                "READER_DIAGNOSTIC_OPEN_FAILED",
                "IMAP_LOGIN_FAILED: private marker"
            ),
            "READER_DIAGNOSTIC_OPEN_FAILED: IMAP_LOGIN_FAILED"
        );
    }

    #[test]
    fn reader_diagnostic_rejects_stale_and_warmed_targets() {
        let dir = tempfile::tempdir().unwrap();
        let store = mailbox_storage::MailboxStore::open(dir.path().join("mailbox.sqlite")).unwrap();
        let mut account = crate::tests::account_for_test("fixture@example.test");
        account.auth_type = AuthType::OAuth2;
        let config = isolated_config(&account.email);
        store.insert_account(&account).unwrap();
        let folder = crate::tests::folder_for_test(account.id, "INBOX", SpecialUse::Inbox);
        store.upsert_folder(&folder).unwrap();
        let mut message = crate::tests::message_for_test(account.id, folder.id, "fixture");
        message.seen = true;
        store.insert_message_envelope(&message).unwrap();
        let mapping = ImapMessageUid {
            account_id: account.id,
            folder_id: folder.id,
            message_id: message.id,
            uid_validity: 7,
            uid: 1,
        };
        store.upsert_imap_message_uid(&mapping).unwrap();
        assert!(cold_mapping(&store, &config, message.id).unwrap().is_none());
        store
            .upsert_imap_folder_state(
                account.id,
                &ImapFolderState {
                    folder_id: folder.id,
                    uid_validity: Some(7),
                    uid_next: None,
                    highest_modseq: None,
                    cursor_json: "{}".into(),
                    error_json: None,
                },
            )
            .unwrap();
        assert_eq!(
            cold_mapping(&store, &config, message.id).unwrap(),
            Some(mapping)
        );
        store.set_message_body_ref(message.id, "fixture").unwrap();
        assert!(cold_mapping(&store, &config, message.id).unwrap().is_none());
    }
}
