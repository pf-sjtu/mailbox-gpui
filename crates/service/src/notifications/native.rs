//! Windows 原生投递必须取得 Show 的真实返回值；插件 2.3 的 fire-and-forget 不作 receipt。
use crate::platform::{AppEvent, AppHost, MailNewEventDto};
use chrono::Timelike;
use mailbox_core::{AppConfig, AppPaths};
use mailbox_storage::NotificationDispatchAction;
use std::collections::HashSet;
#[cfg(windows)]
use windows::{
    Data::Xml::Dom::XmlDocument,
    UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
    core::HSTRING,
};

pub(crate) struct DispatchReport {
    pub(crate) scanned: usize,
    pub(crate) accepted: usize,
}

const DISPATCH_BATCH_LIMIT: u32 = 32;

fn local_minute() -> u16 {
    let local = chrono::Local::now();
    u16::try_from(local.hour() * 60 + local.minute()).unwrap_or(0)
}

pub(crate) fn dispatch(app: &AppHost) -> Result<Option<DispatchReport>, String> {
    if crate::app_lock_blocks_background_work() {
        return Ok(None);
    }
    let paths = AppPaths::default_paths().map_err(|e| e.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|e| e.to_string())?;
    let Some(global) = config.notifications else {
        return Ok(None);
    };
    let database = crate::database::service().map_err(|e| e.to_string())?;
    let system_enabled = global.system_enabled;
    let batch = database
        .read_blocking(move |store| {
            store.pending_notification_dispatch_batch(
                DISPATCH_BATCH_LIMIT,
                local_minute(),
                system_enabled,
            )
        })
        .map_err(|error| error.to_string())?;
    let scanned = batch.len();
    let batch_is_full = scanned == DISPATCH_BATCH_LIMIT as usize;
    let mut accepted = HashSet::with_capacity(scanned);
    let mut suppressed = Vec::new();
    let dispatch_result = (|| {
        for (intent, planned) in batch {
            if crate::app_lock_blocks_background_work() {
                break;
            }
            let message = intent.notification.message_id;
            let action = if accepted.contains(&message) {
                NotificationDispatchAction::Suppress("ALREADY_DELIVERED")
            } else if matches!(planned, NotificationDispatchAction::Suppress(_)) {
                planned
            } else {
                let commit = intent.commit_id.clone();
                let Some(action) = database
                    .read_blocking(move |store| {
                        store.refresh_notification_dispatch_action(
                            &commit,
                            message,
                            planned,
                            local_minute(),
                        )
                    })
                    .map_err(|error| error.to_string())?
                else {
                    continue;
                };
                if crate::app_lock_blocks_background_work() {
                    break;
                }
                action
            };
            if let NotificationDispatchAction::Suppress(reason) = action {
                suppressed.push((intent.commit_id, message, reason));
                continue;
            }
            let notification = &intent.notification;
            let NotificationDispatchAction::Banner { sound } = action else {
                dispatch_count_only(database, app, &intent)?;
                accepted.insert(message);
                continue;
            };
            let title = format!("{} · 新邮件", notification.sender);
            let delivery = show(
                &title,
                &notification.subject,
                global.sound_enabled && sound,
                Some(message),
            );
            if record_delivery_result(database, &intent, &delivery)? {
                accepted.insert(message);
                app.emit(AppEvent::MailNew(mail_new_payload(notification, false)));
            }
        }
        Ok::<(), String>(())
    })();
    if !suppressed.is_empty() {
        database
            .write_blocking(move |store| store.mark_notification_intents_suppressed(&suppressed))
            .map_err(|error| error.to_string())?;
    }
    dispatch_result?;
    if batch_is_full {
        crate::runtime::NOTIFICATION_WAKE.notify_one();
    }
    Ok(Some(DispatchReport {
        scanned,
        accepted: accepted.len(),
    }))
}

fn dispatch_count_only(
    database: &mailbox_storage::DbService,
    app: &AppHost,
    intent: &mailbox_storage::NotificationIntent,
) -> Result<(), String> {
    let commit = intent.commit_id.clone();
    let message = intent.notification.message_id;
    database
        .write_blocking(move |store| {
            store.mark_notification_intent_delivered(&commit, message, crate::runtime::now())
        })
        .map_err(|error| error.to_string())?;
    app.emit(AppEvent::MailNew(mail_new_payload(
        &intent.notification,
        true,
    )));
    Ok(())
}

fn record_delivery_result(
    database: &mailbox_storage::DbService,
    intent: &mailbox_storage::NotificationIntent,
    delivery: &Result<(), String>,
) -> Result<bool, String> {
    let commit = intent.commit_id.clone();
    let message = intent.notification.message_id;
    match delivery {
        Ok(()) => database.write_blocking(move |store| {
            store.mark_notification_intent_delivered(&commit, message, crate::runtime::now())
        }),
        Err(reason) if reason == "SYSTEM_NOTIFICATIONS_DISABLED" => {
            database.write_blocking(move |store| {
                store.mark_notification_intent_suppressed(
                    &commit,
                    message,
                    "SYSTEM_NOTIFICATIONS_DISABLED",
                )
            })
        }
        Err(_) => database.write_blocking(move |store| {
            store.mark_notification_intent_retry(&commit, message, crate::runtime::now(), 0)
        }),
    }
    .map_err(|error| error.to_string())?;
    Ok(delivery.is_ok())
}

fn mail_new_payload(
    notification: &mailbox_core::NewMailNotification,
    count_only: bool,
) -> MailNewEventDto {
    MailNewEventDto {
        account_id: notification.account_id,
        folder_id: notification.folder_id,
        message_id: notification.message_id,
        mode: count_only.then_some("count_only"),
        count: count_only.then_some(1),
    }
}

#[cfg(test)]
mod count_only_tests {
    use super::*;

    #[test]
    fn count_only_payload_carries_lightweight_count_metadata() {
        let notif = mailbox_core::NewMailNotification {
            account_id: uuid::Uuid::new_v4(),
            message_id: uuid::Uuid::new_v4(),
            folder_id: uuid::Uuid::new_v4(),
            sender: "a@b.com".to_owned(),
            subject: "Hi".to_owned(),
            action_json: "{}".to_owned(),
        };
        let payload = serde_json::to_value(mail_new_payload(&notif, true)).unwrap();
        assert_eq!(payload["mode"], "count_only");
        assert_eq!(payload["count"], 1);
        assert_eq!(payload["messageId"], notif.message_id.to_string());
    }
}

#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "仅 Windows Toast 使用；测试在全平台覆盖转义")
)]
fn xml_text(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .take(500)
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(windows)]
pub(crate) fn show(
    title: &str,
    body: &str,
    sound: bool,
    message: Option<uuid::Uuid>,
) -> Result<(), String> {
    show_windows(TOAST_APP_ID, title, body, sound, message)
}

#[cfg(windows)]
fn ensure_windows_toast_identity(app_id: &str) -> Result<(), String> {
    static REGISTERED: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    let mut registered = REGISTERED.lock().map_err(|error| error.to_string())?;
    if !*registered {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        mailbox_windows_events::register_toast_shortcut(&executable, app_id)
            .map_err(|error| format!("注册 Mailbox 通知身份失败：{error}"))?;
        *registered = true;
    }
    Ok(())
}

#[cfg(windows)]
fn show_windows(
    app_id: &str,
    title: &str,
    body: &str,
    sound: bool,
    message: Option<uuid::Uuid>,
) -> Result<(), String> {
    if crate::app_lock_blocks_background_work() {
        return Err("APP_LOCKED".into());
    }
    ensure_windows_toast_identity(app_id)?;
    let xml = format!(
        "<toast{}><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual><audio silent=\"{}\"/></toast>",
        super::open::activation_attribute(message),
        xml_text(title),
        xml_text(body),
        !sound
    );
    let document = XmlDocument::new().map_err(|e| e.to_string())?;
    document
        .LoadXml(&HSTRING::from(xml))
        .map_err(|e| e.to_string())?;
    let toast = ToastNotification::CreateToastNotification(&document).map_err(|e| e.to_string())?;
    if let Some(message) = message {
        toast
            .SetTag(&HSTRING::from(&message.simple().to_string()[..16]))
            .map_err(|e| e.to_string())?;
        toast
            .SetGroup(&HSTRING::from("mailbox"))
            .map_err(|e| e.to_string())?;
    }
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))
        .map_err(|e| e.to_string())?;
    if notifier.Setting().map_err(|e| e.to_string())? != NotificationSetting::Enabled {
        return Err("SYSTEM_NOTIFICATIONS_DISABLED".into());
    }
    notifier.Show(&toast).map_err(|e| e.to_string())
}

#[cfg(windows)]
const TOAST_APP_ID: &str = "dev.mailbox.client";

#[cfg(windows)]
pub(crate) fn diagnostic_toast() -> Result<(), String> {
    show_windows(
        TOAST_APP_ID,
        "Mailbox 诊断",
        "本地通知通道测试（不是新邮件）",
        false,
        Some(uuid::Uuid::nil()),
    )
}

#[cfg(not(windows))]
pub(crate) fn diagnostic_toast() -> Result<(), String> {
    Err("PLATFORM_UNSUPPORTED".into())
}

#[cfg(not(windows))]
pub(crate) fn show(
    _title: &str,
    _body: &str,
    _sound: bool,
    _message: Option<uuid::Uuid>,
) -> Result<(), String> {
    Err("NATIVE_NOTIFICATION_PLATFORM_UNSUPPORTED".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn mail_content_cannot_inject_toast_xml() {
        assert_eq!(super::xml_text("<&\"\0"), "&lt;&amp;&quot;");
        assert_eq!(super::xml_text(&"a".repeat(600)).len(), 500);
    }
}
