//! 通知激活参数和待处理的邮件跳转。

use crate::platform::{AppEvent, AppHost};
use std::sync::Mutex;
use uuid::Uuid;

const URL_PREFIX: &str = "mailbox-toast://open/";
static PENDING: Mutex<Option<Uuid>> = Mutex::new(None);

pub(crate) fn message_from_activation(argument: &str) -> Option<Uuid> {
    let id = argument.strip_prefix(URL_PREFIX)?;
    if id.len() != 36 {
        return None;
    }
    let message = Uuid::parse_str(id).ok()?;
    (!message.is_nil()).then_some(message)
}

/// 入队待主窗口打开的目标邮件（供通知激活与工作区跳转共用）。
pub fn enqueue_open(message: Uuid) {
    if let Ok(mut pending) = PENDING.lock() {
        *pending = Some(message);
    }
    crate::tray::request_wakeup_main_window();
    if let Some(supervisor) = crate::runtime::SUPERVISOR.get() {
        publish_pending(&supervisor.app);
    }
}

pub(crate) fn publish_pending(app: &AppHost) {
    app.emit(AppEvent::NotificationOpenPending);
}

/// 通知打开目标。
#[derive(serde::Serialize)]
pub struct NotificationOpenTarget {
    /// 邮件标识。
    pub message_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: String,
    /// 主题。
    pub subject: String,
    /// 发件地址。
    pub from_address: String,
    /// 日期时间（Unix 秒）。
    pub date_epoch: Option<i64>,
    /// 是否已读。
    pub seen: bool,
}

/// 消费并核验待处理的通知跳转目标。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn notification_take_open_target() -> Result<Option<NotificationOpenTarget>, String> {
    crate::require_app_unlocked()?;
    let message = *PENDING
        .lock()
        .map_err(|_| "NOTIFICATION_OPEN_BUSY".to_owned())?;
    let Some(message) = message else {
        return Ok(None);
    };
    let target = crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| {
            if !store.mail_notification_already_delivered(message)? {
                return Ok(None);
            }
            match store.message_envelope(message) {
                Ok(envelope) => Ok(Some(NotificationOpenTarget {
                    message_id: message.to_string(),
                    account_id: envelope.account_id.to_string(),
                    folder_id: envelope.folder_id.to_string(),
                    subject: envelope.subject,
                    from_address: envelope.from.address,
                    date_epoch: envelope.date_epoch,
                    seen: envelope.seen,
                })),
                Err(mailbox_core::AppError::NotFound { .. }) => Ok(None),
                Err(error) => Err(error),
            }
        })
        .await
        .map_err(|error| error.to_string())?;
    crate::require_app_unlocked()?;
    let mut pending = PENDING
        .lock()
        .map_err(|_| "NOTIFICATION_OPEN_BUSY".to_owned())?;
    if *pending != Some(message) {
        return Ok(None);
    }
    *pending = None;
    Ok(target)
}

#[cfg(windows)]
pub(super) fn activation_attribute(message: Option<Uuid>) -> String {
    use std::sync::OnceLock;
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    let Some(message) = message.filter(|id| !id.is_nil()) else {
        return String::new();
    };
    if !*SUPPORTED.get_or_init(|| register_uri_handler(false).is_ok()) {
        return String::new();
    }
    format!(r#" activationType="protocol" launch="{URL_PREFIX}{message}""#)
}

#[cfg(windows)]
pub(crate) fn refresh_existing_uri_handler() {
    if let Ok(config) = mailbox_core::AppConfig::load_default() {
        refresh_existing_uri_handler_from(&config, || {
            let _ = register_uri_handler(true);
        });
    }
}

#[cfg(windows)]
fn refresh_existing_uri_handler_from(config: &mailbox_core::AppConfig, refresh: impl FnOnce()) {
    if config
        .notifications
        .as_ref()
        .is_none_or(|settings| settings.system_enabled)
    {
        refresh();
    }
}

#[cfg(windows)]
fn register_uri_handler(existing_only: bool) -> std::io::Result<()> {
    use std::io::ErrorKind;
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    const KEY: &str = r"Software\Classes\mailbox-toast";
    const OWNER: &str = "dev.mailbox.client";
    let executable = std::env::current_exe()?;
    let executable = executable
        .to_str()
        .filter(|path| !path.contains('"'))
        .ok_or(ErrorKind::InvalidData)?;
    let user = RegKey::predef(HKEY_CURRENT_USER);
    match user.open_subkey(KEY) {
        Ok(existing)
            if existing
                .get_value::<String, _>("MailboxOwner")
                .ok()
                .as_deref()
                != Some(OWNER) =>
        {
            return Err(ErrorKind::AlreadyExists.into());
        }
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound && existing_only => return Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let target = format!(r#""{executable}" "%1""#);
    let command_key = format!(r"{KEY}\shell\open\command");
    if user
        .open_subkey(command_key)
        .and_then(|command| command.get_value::<String, _>(""))
        .is_ok_and(|value| value == target)
    {
        return Ok(());
    }
    let (handler, _) = user.create_subkey(KEY)?;
    handler.set_value("MailboxOwner", &OWNER)?;
    handler.set_value("", &"URL:Mailbox Notification")?;
    handler.set_value("URL Protocol", &"")?;
    let (command, _) = handler.create_subkey(r"shell\open\command")?;
    command.set_value("", &target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn startup_refresh_respects_profile_system_notification_setting() {
        use mailbox_core::{AppConfig, NotificationSettings};

        let mut config = AppConfig::default();
        let mut default_refreshed = false;
        refresh_existing_uri_handler_from(&config, || default_refreshed = true);
        assert!(default_refreshed);

        config.notifications = Some(NotificationSettings {
            system_enabled: false,
            ..NotificationSettings::default()
        });
        refresh_existing_uri_handler_from(&config, || panic!("notifications disabled"));

        config.notifications = Some(NotificationSettings::default());
        let mut refreshed = false;
        refresh_existing_uri_handler_from(&config, || refreshed = true);
        assert!(refreshed);
    }

    #[test]
    fn restricts_protocol_activation_to_one_mailbox_uuid() {
        let id = Uuid::new_v4();
        assert_eq!(
            message_from_activation(&format!("{URL_PREFIX}{id}")),
            Some(id)
        );
        for input in [
            format!("{URL_PREFIX}{id}?execute=true"),
            format!("{URL_PREFIX}{id}/other"),
            "mailto:someone@example.com".to_owned(),
            format!("{URL_PREFIX}{}", Uuid::nil()),
        ] {
            assert!(message_from_activation(&input).is_none());
        }
    }
}
