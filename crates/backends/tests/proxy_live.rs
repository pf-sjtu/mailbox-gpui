//! 裸 TCP SOCKS5/HTTP 代理隧道的真实端到端测试。
//!
//! 默认 `#[ignore]`。需提供可用代理后显式触发：
//! ```text
//! MAILBOX_TEST_SOCKS5=127.0.0.1:10808 \
//!   cargo test -p mailbox-backends --test proxy_live -- --ignored --nocapture
//! ```
//! 通过代理连真实 IMAPS 主机并完成 TLS、读取 `* OK` 问候，验证 SOCKS5 隧道协商
//! （含域名型应答处理）后同一 `TcpStream` 能正常承载 TLS。

use mailbox_backends::proxy_tunnel::{ProxyTunnelTarget, connect_target};
use mailbox_core::ProxyKind;
use std::time::Duration;
use tokio::io::AsyncReadExt;

fn socks5_proxy() -> Option<ProxyTunnelTarget> {
    let endpoint = std::env::var("MAILBOX_TEST_SOCKS5")
        .ok()
        .filter(|v| !v.is_empty())?;
    let (host, port) = endpoint.rsplit_once(':')?;
    Some(ProxyTunnelTarget {
        kind: ProxyKind::Socks5,
        host: host.to_owned(),
        port: port.parse().ok()?,
        username: None,
        password: None,
    })
}

#[tokio::test]
#[ignore = "需可用 SOCKS5 代理，由 MAILBOX_TEST_SOCKS5 触发"]
async fn live_socks5_tunnel_then_tls_imaps_greeting() {
    let Some(proxy) = socks5_proxy() else {
        eprintln!("跳过：未设置 MAILBOX_TEST_SOCKS5");
        return;
    };
    let host =
        std::env::var("MAILBOX_TEST_IMAPS_HOST").unwrap_or_else(|_| "imap.qq.com".to_owned());

    // 1) 经 SOCKS5 隧道连接目标 IMAPS。
    let tcp = connect_target(&host, 993, Some(&proxy), Duration::from_secs(20))
        .await
        .expect("SOCKS5 隧道连接应成功");
    eprintln!("SOCKS5 隧道已建立 -> {host}:993");

    // 2) 同一 TcpStream 上覆盖 TLS（验证隧道协商未污染字节流）。
    let mut tls = async_native_tls::TlsConnector::new()
        .connect(&host, tcp)
        .await
        .expect("TLS 握手应成功（隧道字节流干净）");
    eprintln!("TLS 握手成功");

    // 3) 读取 IMAP 服务端问候，应以 "* OK" 开头。
    let mut buf = [0_u8; 256];
    let n = tls.read(&mut buf).await.expect("应能读到问候");
    let greeting = String::from_utf8_lossy(&buf[..n]);
    eprintln!("IMAP 问候: {}", greeting.trim());
    assert!(
        greeting.starts_with("* OK") || greeting.contains("OK"),
        "应收到 IMAP * OK 问候，实际: {greeting}"
    );
}
