use super::{Account, AppError, AppPaths, EmptyFolderPlan, Folder, MailboxStore, ProtocolKind};
use crate::sync_commands as sync;
use mailbox_backends::{EwsClient, EwsConnectionConfig};

#[derive(Clone)]
pub(super) enum RemoteScope {
    #[cfg(feature = "ui-harness")]
    Harness(u32),
    Imap {
        count: u32,
        uid_validity: u64,
        user_assigned: bool,
    },
    Ews {
        count: u32,
        id: String,
    },
}

impl RemoteScope {
    pub(super) fn count(&self) -> u32 {
        match self {
            #[cfg(feature = "ui-harness")]
            Self::Harness(count) => *count,
            Self::Imap { count, .. } | Self::Ews { count, .. } => *count,
        }
    }
}

pub(super) async fn read_remote_scope(
    plan: &EmptyFolderPlan,
    account: &Account,
) -> Result<RemoteScope, String> {
    crate::network_policy::require_network_access_str()?;
    let _permit = crate::runtime::acquire_network_foreground().await?;
    crate::require_app_unlocked()?;
    remote_scope(account, &plan.folder, plan.uid_validity)
        .await
        .map_err(|error| error.to_string())
}

fn config_error(message: String) -> AppError {
    AppError::validation("EMPTY_FOLDER_CONFIGURATION", message)
}

async fn remote_scope(
    account: &Account,
    folder: &Folder,
    expected_validity: Option<u64>,
) -> Result<RemoteScope, AppError> {
    let store = MailboxStore::open_app_database(&AppPaths::default_paths()?)?;
    match account.protocol {
        ProtocolKind::ImapSmtp => {
            let server =
                sync::load_or_infer_server_config(&store, account).map_err(config_error)?;
            let credentials =
                sync::resolve_imap_credentials_fresh(account.id, account).map_err(config_error)?;
            let client =
                sync::build_imap_client(account.id, &server, &store).map_err(config_error)?;
            let username = sync::login_username(account, &server);
            let user_assigned = store
                .user_empty_folder_role(folder)?
                .is_some_and(|(_, validity)| Some(validity) == expected_validity);
            drop(store);
            let (count, uid_validity) = client
                .empty_mailbox_count(
                    &username,
                    &credentials.secret,
                    &folder.path,
                    credentials.secret_kind,
                )
                .await?;
            if expected_validity.is_some_and(|expected| expected != uid_validity) {
                return Err(AppError::validation(
                    "IMAP_EMPTY_IDENTITY_CHANGED",
                    "The folder identity changed. Sync folders and confirm again.",
                ));
            }
            Ok(RemoteScope::Imap {
                count,
                uid_validity,
                user_assigned,
            })
        }
        ProtocolKind::Exchange => {
            let (client, auth) = ews_connection(&store, account)?;
            drop(store);
            ews_scope(&client, &auth, folder).await
        }
        _ => Err(config_error("Unsupported folder protocol".to_owned())),
    }
}

fn ews_connection(
    store: &MailboxStore,
    account: &Account,
) -> Result<(EwsClient, mailbox_backends::ews::EwsAuth), AppError> {
    let (endpoint, username) =
        crate::ews_sync::resolve_ews_endpoint_and_user_pub(store, account).map_err(config_error)?;
    let auth = crate::ews_sync::ews_auth_for_account(account, username).map_err(config_error)?;
    let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint))?;
    Ok((client, auth))
}

async fn ews_scope(
    client: &EwsClient,
    auth: &mailbox_backends::ews::EwsAuth,
    folder: &Folder,
) -> Result<RemoteScope, AppError> {
    let (distinguished, id) =
        crate::ews_sync::ews_move_target_from_folder_path(&folder.path).map_err(config_error)?;
    let current = if let Some(id) = id {
        client
            .verify_empty_folder_identity(auth, &id, &folder.name)
            .await?
    } else if let Some(name) = distinguished {
        client.read_empty_distinguished_folder(auth, &name).await?
    } else {
        return Err(config_error("Missing EWS folder target".to_owned()));
    };
    let (count, id) = current.total_count.zip(current.folder_id).ok_or_else(|| {
        AppError::validation(
            "EWS_EMPTY_COUNT_UNAVAILABLE",
            "GetFolder omitted TotalCount or FolderId.",
        )
    })?;
    Ok(RemoteScope::Ews { count, id })
}

pub(super) async fn empty_remote(
    account: &Account,
    folder: &Folder,
    scope: &RemoteScope,
) -> Result<(), AppError> {
    let store = MailboxStore::open_app_database(&AppPaths::default_paths()?)?;
    match scope {
        RemoteScope::Imap {
            count,
            uid_validity,
            user_assigned,
        } if account.protocol == ProtocolKind::ImapSmtp => {
            let server =
                sync::load_or_infer_server_config(&store, account).map_err(config_error)?;
            let credentials =
                sync::resolve_imap_credentials_fresh(account.id, account).map_err(config_error)?;
            let client =
                sync::build_imap_client(account.id, &server, &store).map_err(config_error)?;
            let username = sync::login_username(account, &server);
            let user_assigned = *user_assigned
                && store
                    .user_empty_folder_role(folder)?
                    .is_some_and(|(_, current)| current == *uid_validity);
            drop(store);
            crate::require_app_unlocked().map_err(config_error)?;
            client
                .empty_mailbox(
                    &username,
                    &credentials.secret,
                    &folder.path,
                    Some(*uid_validity),
                    (credentials.secret_kind, user_assigned, *count),
                )
                .await
        }
        RemoteScope::Ews { count, id } if account.protocol == ProtocolKind::Exchange => {
            let (client, auth) = ews_connection(&store, account)?;
            drop(store);
            let RemoteScope::Ews {
                count: latest,
                id: current_id,
            } = ews_scope(&client, &auth, folder).await?
            else {
                unreachable!();
            };
            if current_id != *id {
                return Err(AppError::validation(
                    "EWS_EMPTY_IDENTITY_CHANGED",
                    "The folder identity changed. Sync folders and confirm again.",
                ));
            }
            if latest != *count {
                return Err(AppError::validation(
                    "EMPTY_FOLDER_COUNT_CHANGED",
                    "The message count changed. Verify the current count and confirm again.",
                ));
            }
            crate::require_app_unlocked().map_err(config_error)?;
            client.empty_folder(&auth, None, Some(id)).await
        }
        _ => Err(config_error(
            "The folder protocol changed. Confirm again.".to_owned(),
        )),
    }
}
