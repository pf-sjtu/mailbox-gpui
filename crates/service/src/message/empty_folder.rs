use super::{AppConfig, AppPaths, MailboxStore, Uuid};
mod remote;

use mailbox_core::{Account, AppError, Folder, ProtocolKind};
use remote::{RemoteScope, empty_remote, read_remote_scope};
use std::time::Duration;

/// 清空确认绑定的文件夹、协议范围和本地快照。
#[derive(Clone)]
pub struct EmptyFolderPlan {
    folder: Folder,
    remote: bool,
    cached: Vec<Uuid>,
    uid_validity: Option<u64>,
    remote_scope: Option<Result<RemoteScope, String>>,
}

impl EmptyFolderPlan {
    /// 确认绑定的账户与完整协议路径。
    #[must_use]
    pub fn target(&self) -> (&str, Uuid) {
        (&self.folder.path, self.folder.account_id)
    }

    /// 本地回退范围的邮件数。服务端清空时为 `None`。
    #[must_use]
    pub fn local_count(&self) -> Option<usize> {
        (!self.remote).then_some(self.cached.len())
    }

    /// 只供禁网采集使用的计数。此计划无法匹配任何真实协议写入路径。
    ///
    /// # Panics
    ///
    /// 传入只清理本机的计划时会 panic。
    #[cfg(feature = "ui-harness")]
    pub fn harness_confirm_remote_count(&mut self, count: u32) {
        assert!(self.remote);
        self.remote_scope = Some(Ok(RemoteScope::Harness(count)));
    }

    /// 核实过的本机或远端邮件数。
    #[must_use]
    pub fn confirmed_count(&self) -> Option<usize> {
        self.local_count().or_else(|| {
            self.remote_scope
                .as_ref()?
                .as_ref()
                .ok()
                .map(|scope| scope.count() as usize)
        })
    }
}

/// 清空结果。远端超时或响应丢失时保留本地缓存。
#[derive(Debug)]
pub enum EmptyFolderOutcome {
    /// 远端确认清空。
    Server,
    /// 服务端已清空，本地缓存需要后续同步。
    ServerCachePending(String),
    /// 本地移除的邮件数。
    Local(usize),
    /// 服务端已标删，清除仍未确认。记录重新同步是否已入队。
    MarkedDeleted {
        /// 供展开查看的诊断详情。
        detail: String,
        /// 同步提交失败时的详情。
        sync_error: Option<String>,
    },
    /// 远端结果仍需要同步核验。
    NeedsVerification {
        /// 远端诊断。
        detail: String,
        /// 同步提交失败时的诊断。
        sync_error: Option<String>,
    },
}

/// 查询确认时显示的实际清空范围。
///
/// # Errors
///
/// 文件夹不可清空、应用锁定或数据库不可用。
pub async fn messages_prepare_empty_folder(folder_id: &str) -> Result<EmptyFolderPlan, String> {
    crate::require_app_unlocked()?;
    let folder_id = Uuid::parse_str(folder_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let (mut plan, account) = crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| {
            Ok(prepare(store, &config, folder_id).and_then(|plan| {
                let account = crate::sync_commands::load_account(store, plan.folder.account_id)?;
                Ok((plan, account))
            }))
        })
        .await
        .map_err(|error| error.to_string())??;
    if plan.remote {
        plan.remote_scope = Some(
            tokio::time::timeout(Duration::from_secs(15), read_remote_scope(&plan, &account))
                .await
                .map_err(|_| "EMPTY_FOLDER_COUNT_TIMEOUT".to_owned())
                .and_then(std::convert::identity),
        );
    }
    Ok(plan)
}

fn prepare(
    store: &MailboxStore,
    config: &AppConfig,
    folder_id: Uuid,
) -> Result<EmptyFolderPlan, String> {
    let (folder, account, remote) = validated_folder(store, config, folder_id)?;
    let cached = if remote {
        Vec::new()
    } else {
        cached_ids(store, folder_id)?
    };
    let uid_validity = if remote && account.protocol == ProtocolKind::ImapSmtp {
        store
            .imap_folder_state(account.id, folder.id)
            .map_err(|error| error.to_string())?
            .and_then(|state| state.uid_validity)
    } else {
        None
    };
    Ok(EmptyFolderPlan {
        folder,
        remote,
        cached,
        uid_validity,
        remote_scope: None,
    })
}

fn cached_ids(store: &MailboxStore, folder_id: Uuid) -> Result<Vec<Uuid>, String> {
    store
        .list_message_ids_by_folder(folder_id, u32::MAX, 0)
        .map_err(|error| error.to_string())
}

fn validated_folder(
    store: &MailboxStore,
    config: &AppConfig,
    id: Uuid,
) -> Result<(Folder, Account, bool), String> {
    let folder = store.folder_by_id(id).map_err(|error| error.to_string())?;
    let account = crate::sync_commands::load_account(store, folder.account_id)?;
    super::account_allows_server_write_operations(&account, config)?;
    let local_only = store
        .folder_local_meta(id)
        .map_err(|error| error.to_string())?
        .is_some_and(|meta| meta.local_only);
    if !crate::folder::folder_role(store, &folder, account.protocol, local_only)
        .map_err(|error| error.to_string())?
        .can_empty
    {
        return Err("Only confirmed Junk and Trash folders can be emptied.".to_owned());
    }
    let remote = !local_only && super::protocol_enqueues_message_server_ops(account.protocol);
    Ok((folder, account, remote))
}

/// 按确认范围清空文件夹，服务端确认后才清理相应缓存。
///
/// # Errors
///
/// 权限变化、协议拒绝或本地缓存清理失败。
pub async fn messages_empty_folder(plan: EmptyFolderPlan) -> Result<EmptyFolderOutcome, String> {
    crate::require_app_unlocked()?;
    let account_permit = crate::runtime::acquire_account(plan.folder.account_id).await?;
    crate::require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let folder_id = plan.folder.id;
    let remote_scope = plan.remote_scope.clone();
    let (folder, account, remote, cached) = db
        .read(move |store| {
            Ok((|| {
                let (folder, account, remote) = validated_folder(store, &config, folder_id)?;
                if folder.account_id != plan.folder.account_id
                    || folder.path != plan.folder.path
                    || folder.name != plan.folder.name
                    || folder.parent_id != plan.folder.parent_id
                    || remote != plan.remote
                {
                    return Err(
                        "Folder changed after confirmation. Confirm the current folder again."
                            .to_owned(),
                    );
                }
                let cached = if remote {
                    cached_ids(store, folder_id)?
                } else {
                    plan.cached
                };
                Ok((folder, account, remote, cached))
            })())
        })
        .await
        .map_err(|error| error.to_string())??;
    if remote {
        let scope = remote_scope.ok_or("EMPTY_FOLDER_COUNT_UNAVAILABLE")??;
        crate::network_policy::require_network_access_str()?;
        let network_permit = crate::runtime::acquire_network_background().await?;
        crate::require_app_unlocked()?;
        match tokio::time::timeout(
            Duration::from_mins(2),
            empty_remote(&account, &folder, &scope),
        )
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(AppError::Network { code, message, .. }))
                if code == mailbox_backends::imap::IMAP_EMPTY_MARKED_DELETED =>
            {
                drop(network_permit);
                drop(account_permit);
                let sync_error = resync(&folder);
                return Ok(EmptyFolderOutcome::MarkedDeleted {
                    detail: message,
                    sync_error,
                });
            }
            Ok(Err(AppError::Network { code, message, .. }))
                if code.ends_with("_WRITE_OUTCOME_UNKNOWN") =>
            {
                drop(network_permit);
                drop(account_permit);
                let sync_error = resync(&folder);
                return Ok(EmptyFolderOutcome::NeedsVerification {
                    detail: message,
                    sync_error,
                });
            }
            Ok(Err(error)) => {
                if matches!(&error, AppError::Validation { code, .. }
                    if matches!(code.as_str(), "EWS_EMPTY_IDENTITY_CHANGED" |
                        "IMAP_EMPTY_IDENTITY_CHANGED" | "IMAP_EMPTY_ROLE_CHANGED"))
                {
                    db.write(move |store| store.set_user_empty_folder_role(&folder, None))
                        .await
                        .map_err(|error| error.to_string())?;
                }
                return Err(error.to_string());
            }
            Err(error) => {
                drop(network_permit);
                drop(account_permit);
                let sync_error = resync(&folder);
                return Ok(EmptyFolderOutcome::NeedsVerification {
                    detail: error.to_string(),
                    sync_error,
                });
            }
        }
    }
    let mut removed = 0;
    for chunk in cached.chunks(250) {
        let ids = chunk.to_vec();
        let paths = paths.clone();
        let result = db
            .write(move |store| {
                Ok(crate::require_app_unlocked()
                    .and_then(|()| remove_cached(store, folder_id, ids, Some(&paths), remote)))
            })
            .await
            .map_err(|error| error.to_string())
            .and_then(std::convert::identity);
        match result {
            Ok(count) => removed += count,
            Err(error) if remote => return Ok(EmptyFolderOutcome::ServerCachePending(error)),
            Err(error) => return Err(error),
        }
    }
    Ok(if remote {
        EmptyFolderOutcome::Server
    } else {
        EmptyFolderOutcome::Local(removed)
    })
}

fn resync(folder: &Folder) -> Option<String> {
    crate::runtime::runtime_sync_submit(crate::sync_commands::AccountSyncRequestDto {
        account_id: folder.account_id.to_string(),
        folder_id: Some(folder.id.to_string()),
        folder_ids: None,
        lookback_days: Some(30),
        history_backfill: false,
    })
    .err()
    .map(|error| error.to_string())
}

fn remove_cached(
    store: &MailboxStore,
    folder: Uuid,
    cached: Vec<Uuid>,
    paths: Option<&AppPaths>,
    remote: bool,
) -> Result<usize, String> {
    let mut removed = 0;
    let blobs = paths.and_then(|paths| mailbox_storage::BlobStore::open_app_blobs(paths).ok());
    for id in cached {
        match store.message_envelope(id) {
            Ok(message) if message.folder_id == folder => {
                if remote
                    && !store
                        .protocol_remote_message_change_allowed(
                            message.account_id,
                            folder,
                            id,
                            false,
                        )
                        .map_err(|error| error.to_string())?
                {
                    continue;
                }
            }
            Ok(_) | Err(AppError::NotFound { .. }) => continue,
            Err(error) => return Err(error.to_string()),
        }
        let orphaned = store
            .delete_message_with_outbox(id, &[])
            .map_err(|error| error.to_string())?;
        if let Some(blobs) = &blobs {
            let _ = blobs.delete_refs(&orphaned);
        }
        removed += 1;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests;
