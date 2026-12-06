//! 原生窗口专有偏好。配色和折叠仍由应用服务持久化。

use crate::{i18n::Locale, theme::ListDensity};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use uuid::Uuid;

const FILE: &str = "native-ui.json";
static WRITE: Mutex<()> = Mutex::new(());
static UPDATE: AtomicU64 = AtomicU64::new(0);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct NativePreferences {
    pub compact: bool,
    pub language: Option<String>,
    pub sidebar: Option<f32>,
    pub list: Option<f32>,
    pub account_order: Vec<String>,
    pub folder_sort: mailbox_service::SearchSort,
    pub search_sort: mailbox_service::SearchSort,
    pub outbox_sort: crate::views::outbox_rules::OutboxSort,
    pub pinned_tool: Option<String>,
}

impl NativePreferences {
    pub fn from_window(
        locale: Locale,
        density: ListDensity,
        sidebar: f32,
        list: f32,
        account_order: Vec<String>,
        sorts: (mailbox_service::SearchSort, mailbox_service::SearchSort),
    ) -> Self {
        Self {
            compact: density == ListDensity::Compact,
            language: Some(
                if locale == Locale::EnUs {
                    "en-US"
                } else {
                    "zh-CN"
                }
                .to_owned(),
            ),
            sidebar: Some(sidebar),
            list: Some(list),
            account_order,
            folder_sort: sorts.0,
            search_sort: sorts.1,
            outbox_sort: crate::views::outbox_rules::OutboxSort::default(),
            pinned_tool: None,
        }
    }

    pub fn read() -> Result<Self, String> {
        let paths = mailbox_core::AppPaths::default_paths().map_err(|error| error.to_string())?;
        Self::read_from(&paths.config_dir())
    }

    fn read_from(directory: &std::path::Path) -> Result<Self, String> {
        match fs::read(directory.join(FILE)) {
            Ok(data) => serde_json::from_slice(&data).map_err(|error| error.to_string()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn sequence() -> u64 {
        UPDATE.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }

    pub fn write(self, sequence: u64) -> Result<(), String> {
        let _guard = WRITE.lock().map_err(|error| error.to_string())?;
        if UPDATE.load(Ordering::Acquire) != sequence {
            return Ok(());
        }
        let paths = mailbox_core::AppPaths::default_paths().map_err(|error| error.to_string())?;
        self.write_to(&paths.config_dir())
    }

    fn write_to(&self, directory: &std::path::Path) -> Result<(), String> {
        fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let tmp = directory.join(format!("native-ui-{}.tmp", Uuid::new_v4()));
        let bytes = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        fs::write(&tmp, bytes).map_err(|error| error.to_string())?;
        let result = fs::rename(&tmp, directory.join(FILE));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result.map_err(|error| error.to_string())
    }
}

pub(crate) fn saved_order_position(order: &[String], id: &str) -> usize {
    order
        .iter()
        .position(|saved| saved == id)
        .unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::{NativePreferences, saved_order_position};

    #[test]
    fn list_and_search_sort_preferences_round_trip_independently() {
        use crate::views::outbox_rules::OutboxSort;
        use mailbox_service::SearchSort;
        let preferences = NativePreferences {
            folder_sort: SearchSort::CreatedAsc,
            search_sort: SearchSort::Relevance,
            outbox_sort: OutboxSort::Status,
            ..Default::default()
        };
        let old: NativePreferences = serde_json::from_str("{}").unwrap();
        assert_eq!(old.folder_sort, SearchSort::CreatedDesc);
        assert_eq!(old.search_sort, SearchSort::CreatedDesc);
        assert_eq!(old.outbox_sort, OutboxSort::Newest);
        let actual: NativePreferences =
            serde_json::from_slice(&serde_json::to_vec(&preferences).unwrap()).unwrap();
        assert_eq!(actual.folder_sort, SearchSort::CreatedAsc);
        assert_eq!(actual.search_sort, SearchSort::Relevance);
        assert_eq!(actual.outbox_sort, OutboxSort::Status);
    }

    #[test]
    fn account_order_round_trips_and_old_settings_default_to_server_order() {
        let old: NativePreferences = serde_json::from_str(r#"{"compact":true}"#).unwrap();
        assert!(old.account_order.is_empty());
        let current = NativePreferences {
            account_order: vec!["second".into(), "first".into()],
            ..old
        };
        let loaded: NativePreferences =
            serde_json::from_slice(&serde_json::to_vec(&current).unwrap()).unwrap();
        assert_eq!(loaded.account_order, ["second", "first"]);
    }

    #[test]
    fn one_pinned_tool_replaces_the_previous_value_on_disk() {
        let directory =
            std::env::temp_dir().join(format!("mailbox-pin-test-{}", uuid::Uuid::new_v4()));
        let mut preferences: NativePreferences = serde_json::from_str("{}").unwrap();
        assert!(preferences.pinned_tool.is_none());
        preferences.pinned_tool = Some("contacts".into());
        preferences.write_to(&directory).unwrap();
        preferences.pinned_tool = Some("tasks".into());
        preferences.write_to(&directory).unwrap();
        let reopened = NativePreferences::read_from(&directory).unwrap();
        assert_eq!(reopened.pinned_tool.as_deref(), Some("tasks"));
        std::fs::remove_file(directory.join(super::FILE)).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn account_order_reopened_from_disk_appends_new_accounts_and_ignores_deleted_ids() {
        const FIXTURE: &str = "MAILBOX_ORDER_RESTART_FIXTURE";
        if let Some(directory) = std::env::var_os(FIXTURE) {
            let order = NativePreferences::read_from(std::path::Path::new(&directory))
                .unwrap()
                .account_order;
            let mut discovered = ["newest", "first", "second"];
            discovered.sort_by_key(|id| saved_order_position(&order, id));
            assert_eq!(discovered, ["second", "first", "newest"]);
            return;
        }
        let directory =
            std::env::temp_dir().join(format!("mailbox-order-test-{}", uuid::Uuid::new_v4()));
        let current = NativePreferences {
            account_order: vec!["second".into(), "deleted".into(), "first".into()],
            ..NativePreferences::default()
        };
        current.write_to(&directory).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            child.creation_flags(0x0800_0000);
        }
        let result = child
            .args([
                "--exact",
                "state::native_preferences::tests::account_order_reopened_from_disk_appends_new_accounts_and_ignores_deleted_ids",
            ])
            .env(FIXTURE, &directory)
            .output()
            .unwrap();
        std::fs::remove_file(directory.join(super::FILE)).unwrap();
        std::fs::remove_dir(directory).unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && stdout.contains("1 passed; 0 failed"),
            "{stdout}"
        );
    }
}
