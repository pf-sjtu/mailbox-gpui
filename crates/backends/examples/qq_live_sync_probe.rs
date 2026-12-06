//! 真实 QQ IMAP 收信封探测。
//!
//! ```text
//! $env:MAILBOX_PROBE_EMAIL="user@example.com"
//! $env:MAILBOX_PROBE_PASSWORD="<app password>"
//! cargo run -p mailbox-backends --example qq_live_sync_probe --release
//! ```

use std::env;
use std::time::{Duration, Instant};

use mailbox_backends::{AsyncImapClient, ImapConnectionConfig};
use mailbox_core::{AccountId, ImapAuthKind, SocketSecurity};
use uuid::Uuid;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn main() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    match rt.block_on(run()) {
        Ok(()) => {}
        Err(error) => {
            eprintln!("FAIL: {error}");
            std::process::exit(1);
        }
    }
}

async fn run() -> Result<(), String> {
    let email =
        env::var("MAILBOX_PROBE_EMAIL").map_err(|_| "请设置 MAILBOX_PROBE_EMAIL".to_owned())?;
    let password = env::var("MAILBOX_PROBE_PASSWORD")
        .map_err(|_| "请设置环境变量 MAILBOX_PROBE_PASSWORD（QQ 授权码）".to_owned())?;
    let host = env::var("MAILBOX_PROBE_HOST").unwrap_or_else(|_| "imap.qq.com".into());

    let client = AsyncImapClient::new(ImapConnectionConfig {
        account_id: AccountId::from(Uuid::nil()),
        host,
        port: 993,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_secs(45),
    });

    let t0 = Instant::now();
    eprintln!("[{:.0}ms] examine INBOX…", ms(t0));
    let status = client
        .examine_mailbox(&email, &password, "INBOX", ImapAuthKind::Password)
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "[{:.0}ms] exists={:?} uid_next={:?}",
        ms(t0),
        status.exists,
        status.uid_next
    );

    let since = imap_since_days_ago(30);
    eprintln!("[{:.0}ms] search+fetch SINCE {since}…", ms(t0));
    let (_st, envelopes) = client
        .search_since_and_fetch_envelopes_limited(
            &email,
            &password,
            "INBOX",
            &since,
            50,
            Some(400),
            ImapAuthKind::Password,
        )
        .await
        .map_err(|e| e.to_string())?;
    eprintln!("[{:.0}ms] envelopes={}", ms(t0), envelopes.len());
    for env in envelopes.iter().rev().take(8) {
        let subj = env
            .subject
            .as_deref()
            .unwrap_or("(none)")
            .chars()
            .take(50)
            .collect::<String>();
        eprintln!("  uid={} seen={} {}", env.uid, env.seen, subj);
    }

    if let Some(uid_next) = status.uid_next {
        let end = u32::try_from(uid_next.saturating_sub(1))
            .unwrap_or(1)
            .max(1);
        let start = end.saturating_sub(40).max(1);
        eprintln!("[{:.0}ms] range fetch {start}:{end}…", ms(t0));
        let batch = client
            .fetch_uid_range_envelopes_chunked(
                &email,
                &password,
                "INBOX",
                start,
                end,
                20,
                ImapAuthKind::Password,
            )
            .await
            .map_err(|e| e.to_string())?;
        eprintln!("[{:.0}ms] range n={}", ms(t0), batch.len());
    }

    eprintln!("[{:.0}ms] ALL OK", ms(t0));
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
    format!("{d:02}-{}-{y}", MONTHS[(m - 1) as usize])
}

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
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = (y + i64::from(m <= 2)) as i32;
    (y, m, d)
}
