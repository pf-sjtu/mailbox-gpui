//! 临时邮箱后端的真实（非 mock）端到端测试，对接活的 `cloudflare_temp_email` Worker。
//!
//! 默认 `#[ignore]`，不在常规 `cargo test` 中运行。需设置环境变量后显式触发：
//! ```text
//! MAILBOX_TEMPMAIL_WORKER_URL=https://<worker> \
//!   cargo test -p mailbox-backends --test tempmail_live -- --ignored --nocapture
//! ```
//! 可选 `MAILBOX_TEMPMAIL_PROXY=socks5://127.0.0.1:10808` 走代理。

use mailbox_backends::tempmail::TempMailClient;

fn worker_url() -> Option<String> {
    std::env::var("MAILBOX_TEMPMAIL_WORKER_URL")
        .ok()
        .filter(|v| !v.is_empty())
}

fn client(base: &str) -> TempMailClient {
    match std::env::var("MAILBOX_TEMPMAIL_PROXY")
        .ok()
        .filter(|v| !v.is_empty())
    {
        Some(proxy) => {
            TempMailClient::with_base_url_proxied(base, Some(&proxy)).expect("client builds")
        }
        None => TempMailClient::with_base_url(base).expect("client builds"),
    }
}

#[tokio::test]
#[ignore = "需真实 cloudflare_temp_email Worker，由 MAILBOX_TEMPMAIL_WORKER_URL 触发"]
#[allow(
    clippy::too_many_lines,
    reason = "真实 Worker 端到端流程需按步骤保留在同一测试中，拆分会隐藏验证顺序"
)]
async fn live_settings_create_and_fetch() {
    let Some(base) = worker_url() else {
        eprintln!("跳过：未设置 MAILBOX_TEMPMAIL_WORKER_URL");
        return;
    };
    let client = client(&base);

    // 1) 开放设置（连通性 + 可用域名）。
    let settings = client.settings().await.expect("settings 应成功");
    eprintln!(
        "可用域名: {:?}, 版本: {:?}",
        settings.domains, settings.version
    );
    assert!(!settings.domains.is_empty(), "Worker 应返回至少一个域名");

    // 2) 创建临时地址，拿 JWT。
    let domain = settings.domains.first().map(String::as_str);
    let created = client
        .create_address(None, domain)
        .await
        .expect("create_address 应成功");
    eprintln!("新建地址: {}", created.address);
    assert!(!created.jwt.is_empty(), "应返回非空 JWT");
    assert!(created.address.contains('@'), "应返回完整邮箱地址");

    // 3) 用 JWT 拉取邮件（新地址通常为空，但调用必须成功；官方默认 limit=20）。
    let mails = client
        .list_mails(&created.jwt, 20, 0)
        .await
        .expect("list_mails 应成功");
    eprintln!("收件数: {}", mails.len());

    // 4) 详情在空箱时跳过；有邮件时抽第一封验证可解析。
    if let Some(first) = mails.first() {
        let detail = client
            .mail_detail(&created.jwt, first.id)
            .await
            .expect("mail_detail 应成功");
        assert_eq!(detail.id, first.id);
        eprintln!("详情主题: {}", detail.subject);
    }

    // 5) 可选 admin 单页地址列表 + show_password + 读信 + 发送探测。
    if let Ok(admin) = std::env::var("MAILBOX_TEMPMAIL_ADMIN_PASSWORD") {
        let admin = admin.trim();
        if !admin.is_empty() {
            let page = client
                .admin_addresses(admin, 100, 0, None)
                .await
                .expect("admin_addresses 单页应成功");
            eprintln!(
                "admin 地址页: results={}, count={}",
                page.results.len(),
                page.count
            );
            assert!(page.results.len() <= 100, "单页结果不应超过 limit=100");

            // 优先找有邮件的地址做真实读信。
            let target = page
                .results
                .iter()
                .find(|item| item.mail_count > 0)
                .or_else(|| page.results.first());
            if let Some(first) = target {
                match client.admin_show_password(first.id, admin).await {
                    Ok(jwt) => {
                        eprintln!(
                            "show_password ok address={} mail_count={} jwt_len={}",
                            first.address,
                            first.mail_count,
                            jwt.len()
                        );
                        let mails = client
                            .list_mails(&jwt, 20, 0)
                            .await
                            .expect("list_mails after show_password");
                        eprintln!("listed mails: {}", mails.len());
                        if let Some(mail) = mails.first() {
                            let detail = client
                                .mail_detail(&jwt, mail.id)
                                .await
                                .expect("mail_detail");
                            eprintln!(
                                "detail id={} subject={} raw_len={}",
                                detail.id,
                                detail.subject,
                                detail.raw.len()
                            );
                        }
                    }
                    Err(error) => eprintln!("show_password failed: {error}"),
                }
            }
        }
    }

    // 6) 发送探测：余额不足等应返回错误字符串，不崩溃。
    match client
        .send_mail(
            &created.jwt,
            &mailbox_backends::tempmail::TempMailSendRequest {
                from_name: None,
                to_name: None,
                to_mail: created.address.clone(),
                subject: "live probe".to_owned(),
                is_html: false,
                content: "probe".to_owned(),
            },
        )
        .await
    {
        Ok(result) => {
            eprintln!(
                "send_mail ok status={} saved={:?} msg={:?}",
                result.status, result.saved, result.message
            );
        }
        Err(error) => eprintln!("send_mail error: {error}"),
    }
}

/// 用已有 `JWT`（`MAILBOX_TEMPMAIL_EXISTING_JWT`）对生产地址做读信验证。
#[tokio::test]
#[ignore = "需 MAILBOX_TEMPMAIL_WORKER_URL + MAILBOX_TEMPMAIL_EXISTING_JWT"]
async fn live_existing_jwt_list_and_detail() {
    let Some(base) = worker_url() else {
        return;
    };
    let Ok(jwt) = std::env::var("MAILBOX_TEMPMAIL_EXISTING_JWT") else {
        eprintln!("跳过：未设置 MAILBOX_TEMPMAIL_EXISTING_JWT");
        return;
    };
    let jwt = jwt.trim();
    if jwt.is_empty() {
        return;
    }
    let client = client(&base);
    let mails = client
        .list_mails(jwt, 20, 0)
        .await
        .expect("existing jwt list_mails");
    eprintln!("existing jwt mails: {}", mails.len());
    for mail in mails.iter().take(3) {
        eprintln!(
            "  id={} subject={} source={} raw_len={}",
            mail.id,
            mail.subject,
            mail.source,
            mail.raw.len()
        );
    }
    if let Some(mail) = mails.first() {
        let detail = client
            .mail_detail(jwt, mail.id)
            .await
            .expect("existing jwt mail_detail");
        eprintln!(
            "detail ok id={} subject={} raw_len={}",
            detail.id,
            detail.subject,
            detail.raw.len()
        );
    }
}
