use mailbox_core::{AppResult, Folder, ProtocolKind, SpecialUse, well_known_folder_role};
use mailbox_storage::MailboxStore;

pub(crate) struct FolderRole {
    pub(crate) system: bool,
    pub(crate) can_empty: bool,
    pub(crate) can_assign_empty: bool,
    pub(crate) user_uid_validity: Option<u64>,
}

pub(crate) fn folder_role(
    store: &MailboxStore,
    folder: &Folder,
    protocol: ProtocolKind,
    local_only: bool,
) -> AppResult<FolderRole> {
    let server = match (local_only, protocol) {
        (false, ProtocolKind::ImapSmtp) => store.imap_folder_role(folder)?.flatten(),
        (false, ProtocolKind::Exchange) => well_known_folder_role(&folder.path),
        (false, ProtocolKind::Jmap) => folder
            .path
            .split_once(':')
            .and_then(|(role, _)| SpecialUse::parse(role))
            .filter(|role| Some(*role) == folder.special_use),
        _ => None,
    };
    let name_role = mailbox_core::special_use_from_mailbox_name(&folder.name)
        .or_else(|| mailbox_core::special_use_from_mailbox_name(&folder.path));
    let imap = !local_only && protocol == ProtocolKind::ImapSmtp;
    let candidate = folder.parent_id.is_none()
        && if imap {
            mailbox_core::special_use_from_exact_mailbox_name(&mailbox_core::decode_imap_utf7(
                &folder.path,
            ))
            .is_some_and(is_empty_role)
        } else {
            name_role.is_some_and(is_empty_role)
        };
    let assigned = store.user_empty_folder_role(folder)?;
    let user_uid_validity = assigned.map(|(_, validity)| validity);
    let jmap_cache = !local_only && protocol == ProtocolKind::Jmap;
    let can_assign_empty = if jmap_cache {
        server.map_or(candidate, is_empty_role)
    } else {
        server.is_none() && candidate && (imap || local_only || protocol == ProtocolKind::Exchange)
    };
    let current_identity = if let Some(validity) = user_uid_validity.filter(|_| imap) {
        store
            .imap_folder_state(folder.account_id, folder.id)?
            .and_then(|state| state.uid_validity)
            == Some(validity)
    } else {
        assigned.is_some()
    };
    Ok(FolderRole {
        system: folder.special_use.is_some() || server.is_some() || name_role.is_some(),
        can_empty: (!jmap_cache && server.is_some_and(is_empty_role))
            || (can_assign_empty && current_identity),
        can_assign_empty,
        user_uid_validity,
    })
}

pub(crate) const fn is_empty_role(role: SpecialUse) -> bool {
    matches!(role, SpecialUse::Junk | SpecialUse::Trash)
}

pub(crate) fn is_system_folder(store: &MailboxStore, folder: &Folder) -> Result<bool, String> {
    let account = crate::sync_commands::load_account(store, folder.account_id)?;
    let local = super::is_local_only_folder(store, folder.id)?;
    folder_role(store, folder, account.protocol, local)
        .map(|role| role.system)
        .map_err(|error| error.to_string())
}

/// 本地指定或撤销一个待确认文件夹的清空角色。
///
/// # Errors
///
/// 文件夹身份改变、缺少 IMAP 同步身份、无写入权限或存储失败。
pub async fn folder_set_empty_role(id: String, role: Option<SpecialUse>) -> Result<(), String> {
    crate::require_app_unlocked()?;
    let id = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let paths = mailbox_core::AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config =
        mailbox_core::AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let account_id = crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| Ok(store.folder_by_id(id)?.account_id))
        .await
        .map_err(|error| error.to_string())?;
    let _account_permit = crate::runtime::acquire_account(account_id).await?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .write(move |store| Ok(set_empty_role(store, &config, account_id, id, role)))
        .await
        .map_err(|error| error.to_string())?
}

pub(crate) fn set_empty_role(
    store: &MailboxStore,
    config: &mailbox_core::AppConfig,
    account_id: uuid::Uuid,
    id: uuid::Uuid,
    role: Option<SpecialUse>,
) -> Result<(), String> {
    crate::require_app_unlocked()?;
    let folder = store.folder_by_id(id).map_err(|error| error.to_string())?;
    if folder.account_id != account_id {
        return Err("Folder account changed. Confirm again.".to_owned());
    }
    let account = crate::sync_commands::load_account(store, account_id)?;
    crate::message::account_allows_server_write_operations(&account, config)?;
    let local_only = super::is_local_only_folder(store, id)?;
    let selected = if let Some(role) = role {
        let state = folder_role(store, &folder, account.protocol, local_only)
            .map_err(|error| error.to_string())?;
        if !is_empty_role(role) || !state.can_assign_empty {
            return Err("This folder cannot be assigned a Junk or Trash role.".to_owned());
        }
        let validity = if account.protocol == ProtocolKind::ImapSmtp && !local_only {
            store
                .imap_folder_state(account_id, id)
                .map_err(|error| error.to_string())?
                .and_then(|state| state.uid_validity)
                .ok_or_else(|| "EMPTY_ROLE_SYNC_REQUIRED".to_owned())?
        } else {
            0
        };
        Some((role, validity))
    } else {
        None
    };
    store
        .set_user_empty_folder_role(&folder, selected)
        .map_err(|error| error.to_string())
}
