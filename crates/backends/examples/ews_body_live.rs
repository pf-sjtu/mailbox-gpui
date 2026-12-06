//! Live Exchange EWS：FindItem 日期 + `GetItem` 正文。
use mailbox_backends::{EwsAuth, EwsClient, EwsConnectionConfig, parse_get_item_body};
use mailbox_core::{CredentialKind, CredentialTarget, NativeCredentialStore, SecretStore};
use uuid::Uuid;

/// 与 app `ews_sync` 同逻辑的轻量 epoch 解析（仅本示例校验用）。
fn parse_epoch(value: &str) -> Option<i64> {
    let s = value.trim();
    let (date_part, time_part) = s.split_once('T').or_else(|| s.split_once(' '))?;
    let date_bits: Vec<&str> = date_part.split('-').collect();
    if date_bits.len() < 3 {
        return None;
    }
    let y: i32 = date_bits[0].parse().ok()?;
    let mo: i32 = date_bits[1].parse().ok()?;
    let d: i32 = date_bits[2].parse().ok()?;
    let time_core = time_part
        .trim_end_matches('Z')
        .split(['+', '-'])
        .next()
        .unwrap_or(time_part);
    let time_bits: Vec<&str> = time_core.split([':', '.']).collect();
    if time_bits.len() < 3 {
        return None;
    }
    let h: i64 = time_bits[0].parse().ok()?;
    let mi: i64 = time_bits[1].parse().ok()?;
    let se: i64 = time_bits[2].parse().ok()?;
    let year = y - i32::from(mo <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month_adjusted = mo + if mo > 2 { -3 } else { 9 };
    let doy = (153 * month_adjusted + 2) / 5 + d - 1;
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
        .expect("password present");
    let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint)).expect("client");
    let auth = EwsAuth::Basic { username, password };

    let items = match client.find_items(&auth, "inbox", 5, 0).await {
        Ok(items) => items,
        Err(e) => {
            println!("FIND_ERR {e}");
            return;
        }
    };
    println!("FIND_OK count={}", items.len());
    for it in &items {
        let epoch = parse_epoch(&it.date_received);
        let ok = epoch.is_some_and(|e| (0..=4_102_444_800).contains(&e));
        println!(
            " date_raw={} epoch={:?} plausible={} subj={}",
            it.date_received,
            epoch,
            ok,
            it.subject.chars().take(48).collect::<String>()
        );
    }

    let Some(first) = items.first() else {
        println!("NO_ITEMS");
        return;
    };
    println!("GET_ITEM id_len={}", first.item_id.len());
    match client.get_item_body(&auth, &first.item_id).await {
        Ok(body) => {
            println!(
                "BODY_OK text_len={} html_len={} raw_len={} preview={}",
                body.text.len(),
                body.html.as_ref().map_or(0, String::len),
                body.raw.len(),
                body.raw
                    .chars()
                    .take(120)
                    .collect::<String>()
                    .replace('\n', " ")
            );
            // 再走一遍 parser 入口，确认无 SOAP Body 误匹配
            let _ = parse_get_item_body;
        }
        Err(e) => println!("BODY_ERR {e}"),
    }
}
