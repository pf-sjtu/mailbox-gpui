//! 计时 pinned 临时邮箱收件路径（对齐 app：limit=20 + 并行 mails/sendbox）。
use std::time::Instant;

#[tokio::main]
async fn main() {
    let base =
        std::env::var("MAILBOX_TEMP_EMAIL_BASE_URL").expect("请设置 MAILBOX_TEMP_EMAIL_BASE_URL");
    let admin = std::env::var("MAILBOX_TEMP_EMAIL_ADMIN_PASSWORD")
        .expect("请设置 MAILBOX_TEMP_EMAIL_ADMIN_PASSWORD");
    let remote_id: i64 = std::env::var("MAILBOX_TEMPMAIL_REMOTE_ID")
        .expect("请设置 MAILBOX_TEMPMAIL_REMOTE_ID")
        .parse()
        .expect("MAILBOX_TEMPMAIL_REMOTE_ID 必须是整数");
    let t0 = Instant::now();
    let client = mailbox_backends::tempmail::TempMailClient::with_base_url(base).expect("client");
    eprintln!("[{:.0}ms] client", t0.elapsed().as_secs_f64() * 1000.0);

    let jwt = client
        .admin_show_password(remote_id, &admin)
        .await
        .expect("jwt");
    eprintln!(
        "[{:.0}ms] show_password jwt_len={}",
        t0.elapsed().as_secs_f64() * 1000.0,
        jwt.len()
    );

    // 旧路径：串行 limit=50
    let t_old = Instant::now();
    let m50 = client.list_mails(&jwt, 50, 0).await.expect("m50");
    let s50 = client.sendbox(&jwt, 50, 0).await.expect("s50");
    eprintln!(
        "OLD serial limit=50: {:.0}ms mails={} sent={} raw={}",
        t_old.elapsed().as_secs_f64() * 1000.0,
        m50.len(),
        s50.len(),
        m50.iter().map(|m| m.raw.len()).sum::<usize>()
    );

    // 新路径：并行 limit=20
    let t_new = Instant::now();
    let (m_res, s_res) = tokio::join!(client.list_mails(&jwt, 20, 0), client.sendbox(&jwt, 20, 0),);
    let m20 = m_res.expect("m20");
    let s20 = s_res.expect("s20");
    eprintln!(
        "NEW parallel limit=20: {:.0}ms mails={} sent={} raw={}",
        t_new.elapsed().as_secs_f64() * 1000.0,
        m20.len(),
        s20.len(),
        m20.iter().map(|m| m.raw.len()).sum::<usize>()
    );

    // 再跑一遍模拟增量（JWT 已缓存）
    let t_resync = Instant::now();
    let (m_res, s_res) = tokio::join!(client.list_mails(&jwt, 20, 0), client.sendbox(&jwt, 20, 0),);
    let _ = (m_res.expect("m"), s_res.expect("s"));
    eprintln!(
        "resync parallel limit=20: {:.0}ms",
        t_resync.elapsed().as_secs_f64() * 1000.0
    );
    eprintln!("TOTAL {:.0}ms", t0.elapsed().as_secs_f64() * 1000.0);
}
