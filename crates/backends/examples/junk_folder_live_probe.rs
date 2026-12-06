//! 真实账户探测 Junk 夹 EXISTS / 近 90 天信封数（验证服务端非空 vs 本地空夹）。
//!
//! ```text
//! cargo run -p mailbox-backends --example junk_folder_live_probe --release
//! ```
//!
//! 通过环境变量选择要探测 Junk 的 Outlook 账户（XOAUTH2 + keyring refresh）。
//! `$env:MAILBOX_PROBE_JUNK_PATH="Junk"` 可改路径。

use std::time::{Duration, Instant};

use mailbox_backends::{AsyncImapClient, ImapConnectionConfig};
use mailbox_core::{
    CredentialKind, CredentialTarget, ImapAuthKind, NativeCredentialStore, OAuthProvider,
    SecretStore, SocketSecurity, THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID, refresh_oauth_token,
};
use uuid::Uuid;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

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
    let mailbox = std::env::var("MAILBOX_PROBE_JUNK_PATH").unwrap_or_else(|_| "Junk".to_owned());

    let secrets = NativeCredentialStore;
    let refresh = secrets
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::OAuthRefresh,
        ))
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "缺少 OAuth refresh token（请先在应用内授权 Outlook）".to_owned())?;

    let t0 = Instant::now();
    eprintln!("[{:.0}ms] refresh oauth…", ms(t0));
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

    eprintln!("[{:.0}ms] examine {mailbox}…", ms(t0));
    let status = client
        .examine_mailbox(
            &email,
            &tokens.access_token,
            &mailbox,
            ImapAuthKind::OAuthAccessToken,
        )
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "[{:.0}ms] exists={} uid_validity={:?} uid_next={:?}",
        ms(t0),
        status.exists,
        status.uid_validity,
        status.uid_next
    );

    let since = imap_since_days_ago(90);
    eprintln!("[{:.0}ms] SEARCH SINCE {since} + fetch (limit 50)…", ms(t0));
    let (_st, envelopes) = client
        .search_since_and_fetch_envelopes_limited(
            &email,
            &tokens.access_token,
            &mailbox,
            &since,
            50,
            Some(400),
            ImapAuthKind::OAuthAccessToken,
        )
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "[{:.0}ms] envelopes_in_90d_sample={}",
        ms(t0),
        envelopes.len()
    );
    for env in envelopes.iter().rev().take(8) {
        let subj = env
            .subject
            .as_deref()
            .unwrap_or("(none)")
            .chars()
            .take(60)
            .collect::<String>();
        eprintln!("  uid={} seen={} {}", env.uid, env.seen, subj);
    }

    if status.exists == 0 && envelopes.is_empty() {
        eprintln!("NOTE: 服务端 Junk 当前可能确实为空；本地空夹不能单靠此证伪。");
    } else {
        eprintln!("OK: 服务端 Junk 有邮件/游标，本地 0 条是客户端未同步（非服务端无信）。");
    }
    Ok(())
}

fn ms(t0: Instant) -> f64 {
    t0.elapsed().as_secs_f64() * 1000.0
}

fn imap_since_days_ago(days: u32) -> String {
    use std::time::SystemTime;
    let secs = i64::from(days) * 86_400;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let then = now.saturating_sub(secs);
    let days_total = then.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days_total);
    format!("{:02}-{}-{:04}", d, MONTHS[(m - 1) as usize], y)
}

/// Howard Hinnant 的 `civil_from_days`（UTC 日序 → Y-M-D）。
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "日期算法的中间值范围由 Gregorian 日历公式限定"
)]
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097).cast_unsigned();
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe.cast_signed() + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}
