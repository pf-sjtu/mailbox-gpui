use super::*;

#[cfg(test)]
mod skip_folder_tests {
    use super::should_skip_routine_folder_sync;
    use mailbox_core::{Folder, SpecialUse};
    use uuid::Uuid;

    pub(crate) fn folder(name: &str, path: &str, special_use: Option<SpecialUse>) -> Folder {
        Folder {
            id: Uuid::nil(),
            account_id: Uuid::nil(),
            name: name.to_owned(),
            path: path.to_owned(),
            special_use,
            subscribed: true,
            parent_id: None,
        }
    }

    #[test]
    pub(crate) fn routine_sync_includes_junk_and_trash() {
        assert!(!should_skip_routine_folder_sync(&folder(
            "Junk",
            "Junk",
            Some(SpecialUse::Junk)
        )));
        assert!(!should_skip_routine_folder_sync(&folder(
            "Trash",
            "Trash",
            Some(SpecialUse::Trash)
        )));
        assert!(!should_skip_routine_folder_sync(&folder(
            "Deleted",
            "Deleted",
            Some(SpecialUse::Trash)
        )));
        assert!(!should_skip_routine_folder_sync(&folder(
            "INBOX",
            "INBOX",
            Some(SpecialUse::Inbox)
        )));
    }

    #[test]
    pub(crate) fn routine_sync_skips_machine_and_temp_folders() {
        assert!(should_skip_routine_folder_sync(&folder(
            "Out-aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
            "Out-aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
            None
        )));
        assert!(should_skip_routine_folder_sync(&folder(
            "tmpaliases.foo",
            "tmpaliases.foo",
            None
        )));
        assert!(should_skip_routine_folder_sync(&folder(
            "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
            "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
            None
        )));
        assert!(should_skip_routine_folder_sync(&folder(
            "其他文件夹",
            "&UXZO1mWHTvZZOQ-",
            None
        )));
    }
}

#[cfg(test)]
mod exchange_revalidate_tests {
    use super::*;
    use mailbox_core::{Account, AccountStatus, AppPaths, AuthType, ProtocolKind};
    use mailbox_storage::MailboxStore;
    use uuid::Uuid;

    #[test]
    pub(crate) fn exchange_revalidate_without_password_is_needs_auth() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::from_config_dir(temp_dir.path());
        let store = MailboxStore::open_app_database(&paths).expect("store");
        let account_id = Uuid::new_v4();
        let account = Account {
            id: account_id,
            email: "exchange@example.test".to_owned(),
            display_name: "Exchange".to_owned(),
            protocol: ProtocolKind::Exchange,
            auth_type: AuthType::Password,
            status: AccountStatus::Active,
        };
        store.insert_account(&account).expect("account");

        let result = revalidate_exchange_account(&store, &account).expect("revalidate");
        assert_eq!(result.status, "needs_auth");
        assert!(!result.imap_ok);
        assert!(
            result
                .error
                .as_deref()
                .is_some_and(|error| error.contains("密码"))
        );

        let stored = store.list_accounts().expect("accounts");
        assert_eq!(stored[0].status, AccountStatus::NeedsAuth);
    }

    #[test]
    pub(crate) fn exchange_endpoint_is_not_inferred_from_email_domain() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::from_config_dir(temp_dir.path());
        let store = MailboxStore::open_app_database(&paths).expect("store");
        let account = Account {
            id: Uuid::new_v4(),
            email: "user@example.com".to_owned(),
            display_name: "Exchange".to_owned(),
            protocol: ProtocolKind::Exchange,
            auth_type: AuthType::Password,
            status: AccountStatus::NeedsAuth,
        };
        store.insert_account(&account).expect("account");
        assert!(crate::ews_sync::resolve_ews_endpoint_and_user_pub(&store, &account).is_err());
    }
}
