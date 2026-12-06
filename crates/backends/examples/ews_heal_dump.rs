//! 拉取Exchange inbox/sentitems 最新页，JSON 行输出 `item_id/date/subject` 供本地库回填。
use mailbox_backends::{EwsAuth, EwsClient, EwsConnectionConfig};
use mailbox_core::{CredentialKind, CredentialTarget, NativeCredentialStore, SecretStore};
use uuid::Uuid;

fn parse_epoch(value: &str) -> Option<i64> {
    let s = value.trim();
    let (date_part, time_part) = s.split_once('T').or_else(|| s.split_once(' '))?;
    let db: Vec<&str> = date_part.split('-').collect();
    if db.len() < 3 {
        return None;
    }
    let y: i32 = db[0].parse().ok()?;
    let mo: i32 = db[1].parse().ok()?;
    let d: i32 = db[2].parse().ok()?;
    let time_core = time_part
        .trim_end_matches('Z')
        .split(['+', '-'])
        .next()
        .unwrap_or(time_part);
    let tb: Vec<&str> = time_core.split([':', '.']).collect();
    if tb.len() < 3 {
        return None;
    }
    let h: i64 = tb[0].parse().ok()?;
    let mi: i64 = tb[1].parse().ok()?;
    let se: i64 = tb[2].parse().ok()?;
    let year = y - i32::from(mo <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let ma = mo + if mo > 2 { -3 } else { 9 };
    let doy = (153 * ma + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = i64::from(era * 146_097 + doe - 719_468);
    Some(days * 86_400 + h * 3_600 + mi * 60 + se)
}

#[tokio::main]
async fn main() {
    let account_id = Uuid::parse_str(
        &std::env::var("MAILBOX_LIVE_ACCOUNT_ID").expect("请设置 MAILBOX_LIVE_ACCOUNT_ID"),
    )
    .expect("MAILBOX_LIVE_ACCOUNT_ID 必须是 UUID");
    let endpoint = std::env::var("MAILBOX_EWS_URL").expect("请设置 MAILBOX_EWS_URL");
    let username = std::env::var("MAILBOX_EWS_USER").expect("请设置 MAILBOX_EWS_USER");
    let password = NativeCredentialStore
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::ImapPassword,
        ))
        .expect("keyring")
        .expect("password");
    let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint)).expect("client");
    let auth = EwsAuth::Basic { username, password };
    for folder in ["inbox", "sentitems", "drafts", "deleteditems", "junkemail"] {
        match client.find_items(&auth, folder, 80, 0).await {
            Ok(items) => {
                for it in items {
                    let epoch = parse_epoch(&it.date_received).unwrap_or(0);
                    let msg_id = Uuid::new_v5(
                        &account_id,
                        format!("mailbox:ews:item:{}", it.item_id).as_bytes(),
                    );
                    // TSV: message_id \t epoch \t item_id
                    println!("{msg_id}\t{epoch}\t{}", it.item_id);
                }
            }
            Err(e) => eprintln!("folder {folder} err: {e}"),
        }
    }
}
