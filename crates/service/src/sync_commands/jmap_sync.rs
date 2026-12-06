use super::*;
use mailbox_backends::jmap::{JmapBackendAuth, JmapClient, jmap_mailbox_to_folder};
use mailbox_storage::DbService;
use mailbox_sync::jmap::{JmapNetworkSource, JmapSource, sync_jmap_account};

pub(super) async fn sync_jmap_branch(
    app: Option<&AppHost>,
    database: &DbService,
    account: &Account,
) -> Result<AccountSyncReportDto, String> {
    let (client, token) = connect(database, account).await?;
    sync_jmap_connected(app, database, account.id, client, token).await
}

pub(super) async fn sync_jmap_connected(
    app: Option<&AppHost>,
    database: &DbService,
    id: Uuid,
    client: JmapClient,
    token: String,
) -> Result<AccountSyncReportDto, String> {
    use super::sync_now::{emit_stage_event, simple_folder_report};
    let source = JmapNetworkSource::new(
        client,
        JmapBackendAuth {
            access_token: token,
        },
    );
    let remote_folders = source
        .list_mailboxes()
        .await
        .map_err(|error| error.to_string())?;
    let mut folders = remote_folders
        .iter()
        .map(|remote| {
            let mut folder = jmap_mailbox_to_folder(id, remote);
            folder.path = format!("jmap:{}", remote.id);
            (remote.id.clone(), folder)
        })
        .collect::<std::collections::HashMap<_, _>>();
    let discovered = folders.clone();
    folders = database
        .write(move |store| {
            discovered
                .into_iter()
                .map(|(remote, folder)| {
                    store
                        .upsert_jmap_sync_folder(&folder)
                        .map(|folder| (remote, folder))
                })
                .collect()
        })
        .await
        .map_err(|error| error.to_string())?;
    let (total, orphaned) =
        sync_jmap_account(database, &source, id, &folders, crate::runtime::cancelled).await?;
    if !orphaned.is_empty() {
        tokio::task::spawn_blocking(move || {
            if let Ok(paths) = AppPaths::default_paths()
                && let Ok(blobs) = BlobStore::open_app_blobs(&paths)
            {
                let _ = blobs.delete_refs(&orphaned);
            }
        })
        .await
        .map_err(|error| error.to_string())?;
    }
    emit_stage_event(app, id, "done", None, None, None, Some(total));
    Ok(AccountSyncReportDto {
        account_id: id.to_string(),
        folders_synced: folders.len(),
        total_inserted: total,
        folders: folders
            .values()
            .map(|folder| {
                simple_folder_report(folder.id.to_string(), folder.name.clone(), 0, 0, None)
            })
            .collect(),
    })
}

pub(super) async fn connect(
    database: &DbService,
    account: &Account,
) -> Result<(JmapClient, String), String> {
    crate::require_app_unlocked()?;
    let connected =
        connect_with_credentials(database, account, resolve_imap_credentials_fresh).await?;
    crate::require_app_unlocked()?;
    Ok(connected)
}

pub(super) async fn connect_with_credentials(
    database: &DbService,
    account: &Account,
    credentials: impl FnOnce(Uuid, &Account) -> Result<ResolvedImapCredentials, String> + Send + 'static,
) -> Result<(JmapClient, String), String> {
    let account_id = account.id;
    let (config, proxy) = database
        .read(move |store| {
            Ok((
                store.account_server_config(account_id)?,
                store.account_proxy_config(account_id)?,
            ))
        })
        .await
        .map_err(|error| error.to_string())?;
    let config = config.ok_or("JMAP_SERVER_CONFIG_MISSING: 请配置 JMAP 端点")?;
    let credential_account = account.clone();
    let (proxy_url, creds) = tokio::task::spawn_blocking(move || {
        let proxy_url = proxy
            .filter(|proxy| !proxy.host.trim().is_empty())
            .map(|proxy| {
                let password = AppSecretStore
                    .get_secret(&CredentialTarget::new(
                        account_id,
                        CredentialKind::ProxyPassword,
                    ))
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>(proxy.proxy_url(password.as_deref()))
            })
            .transpose()?;
        let creds = credentials(account_id, &credential_account)?;
        Ok::<_, String>((proxy_url, creds))
    })
    .await
    .map_err(|_| "CREDENTIAL_WORKER_FAILED".to_owned())??;
    let client = JmapClient::from_endpoint(
        account_id,
        &config.incoming.host,
        config.incoming.port,
        login_username(account, &config),
        proxy_url.as_deref(),
    )
    .map_err(|error| error.to_string())?;
    Ok((client, creds.secret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn configured_jmap_account_reaches_credentials_without_imap_inference() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_config_dir(directory.path());
        let database = DbService::open_app(&paths).unwrap();
        let mut account = crate::tests::account_for_test("reader@example.test");
        account.protocol = ProtocolKind::Jmap;
        let endpoint = MailServerPreset {
            host: "https://127.0.0.1:9/api".to_owned(),
            port: 443,
            security: SocketSecurity::Ssl,
        };
        let config = AccountServerConfig {
            account_id: account.id,
            source: "manual".to_owned(),
            domain: "example.test".to_owned(),
            incoming: endpoint.clone(),
            outgoing: endpoint,
            auth_hint: "oauth".to_owned(),
            incoming_username: Some("remote-account".to_owned()),
            outgoing_username: None,
        };
        let stored_account = account.clone();
        database
            .write(move |store| {
                store.insert_account(&stored_account)?;
                store.upsert_account_server_config(&config)
            })
            .await
            .unwrap();

        let Err(error) =
            connect_with_credentials(&database, &account, resolve_imap_credentials_fresh).await
        else {
            panic!("随机账户无已有凭据")
        };
        assert!(error.contains("CREDENTIAL_MISSING"), "{error}");
    }
}
