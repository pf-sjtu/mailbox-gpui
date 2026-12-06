//! 对真实 Outlook 的 Junk 做一次单夹增量同步并落库，验证空 junk 可被修好。
//!
//! ```text
//! cargo run -p mailbox-sync --example junk_folder_sync_live --release
//! ```

use std::time::Duration;

use mailbox_backends::{AsyncImapClient, ImapConnectionConfig};
use mailbox_core::{
    AppPaths, CredentialKind, CredentialTarget, ImapAuthKind, NativeCredentialStore, OAuthProvider,
    SecretStore, SocketSecurity, SpecialUse, THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID,
    refresh_oauth_token,
};
use mailbox_storage::MailboxStore;
use mailbox_sync::imap::{ImapAuth, ImapFolderSyncRequest, sync_imap_folder_incremental};
use uuid::Uuid;

#[tokio::main]
async fn main() {
    match run().await {
        Ok(()) => {}
        Err(error) => {
            eprintln!("FAIL: {error}");
            std::process::exit(1);
        }
    }
}

async fn run() -> Result<(), String> {
    let account_id = std::env::var("MAILBOX_LIVE_ACCOUNT_ID")
        .map_err(|_| "请设置 MAILBOX_LIVE_ACCOUNT_ID（账户 UUID）".to_owned())?
        .parse::<Uuid>()
        .map_err(|error| format!("MAILBOX_LIVE_ACCOUNT_ID 必须是 UUID：{error}"))?;
    let email =
        std::env::var("MAILBOX_LIVE_EMAIL").map_err(|_| "请设置 MAILBOX_LIVE_EMAIL".to_owned())?;

    let data_dir = std::env::var_os("MAILBOX_LIVE_DATA_DIR")
        .filter(|path| !path.is_empty())
        .ok_or_else(|| "请设置 MAILBOX_LIVE_DATA_DIR（隔离数据库目录）".to_owned())?;
    let paths = AppPaths::from_config_dir(data_dir);
    let store = MailboxStore::open_app_database(&paths).map_err(|e| e.to_string())?;
    let folders = store.list_folders(account_id).map_err(|e| e.to_string())?;
    let junk = folders
        .iter()
        .find(|f| f.special_use == Some(SpecialUse::Junk) || f.path.eq_ignore_ascii_case("Junk"))
        .ok_or_else(|| "本地无 Junk 文件夹".to_owned())?;

    let before = store
        .list_message_envelopes_by_folder(junk.id, 5, 0)
        .map_err(|e| e.to_string())?
        .len();
    eprintln!(
        "folder={} path={} before_local_msgs≈{before}+",
        junk.name, junk.path
    );

    let refresh = NativeCredentialStore
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::OAuthRefresh,
        ))
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "缺少 OAuth refresh".to_owned())?;
    let tokens = refresh_oauth_token(
        OAuthProvider::Microsoft,
        THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID,
        &refresh,
        Duration::from_secs(30),
    )
    .await
    .map_err(|e| e.to_string())?;

    let client = AsyncImapClient::new(ImapConnectionConfig {
        account_id,
        host: "outlook.office365.com".into(),
        port: 993,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_mins(1),
    });

    let auth = ImapAuth {
        username: &email,
        secret: tokens.access_token.as_str(),
        secret_kind: ImapAuthKind::OAuthAccessToken,
    };
    let blob_dir = paths.blob_dir();
    let request = ImapFolderSyncRequest {
        account_id,
        folder: junk,
        auth,
        batch_limit: 100,
        initial_lookback_days: Some(90),
        history_backfill: true,
        blob_dir: Some(blob_dir.as_path()),
        cancelled: None,
    };

    let report = sync_imap_folder_incremental(&store, &client, &request)
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "sync inserted={} skipped={} uidvalidity_reset={} state={:?}",
        report.inserted, report.skipped_existing, report.uidvalidity_reset, report.state
    );

    let after_rows = store
        .list_message_envelopes_by_folder(junk.id, 20, 0)
        .map_err(|e| e.to_string())?;
    eprintln!("after_local_sample={}", after_rows.len());
    for env in after_rows.iter().take(5) {
        eprintln!("  {} | {}", env.from.address, env.subject);
    }

    if after_rows.is_empty() && report.inserted == 0 {
        return Err("同步后仍无本地邮件".to_owned());
    }
    eprintln!("OK: Junk 已从服务端落入本地库");
    Ok(())
}
