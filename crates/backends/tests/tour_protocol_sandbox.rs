//! 真实协议沙箱 smoke test。
//!
//! 默认忽略。配置 `MAILBOX_SANDBOX_*` 后运行：
//! `cargo test -p mailbox-backends --test tour_protocol_sandbox -- --ignored`

use std::{
    env,
    io::Read,
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

#[derive(Debug)]
struct Endpoint {
    name: &'static str,
    host: String,
    port: u16,
}

#[test]
#[ignore = "需要真实 IMAP/SMTP 沙箱端点；禁止 Docker，使用 Stalwart/GreenMail standalone 或外部沙箱"]
fn connects_to_real_imap_and_smtp_sandbox() {
    let timeout = Duration::from_secs(env_u64("MAILBOX_SANDBOX_TIMEOUT_SECS", 5));
    for endpoint in endpoints() {
        let banner = read_banner(&endpoint, timeout);
        assert!(
            !banner.trim().is_empty(),
            "{} sandbox returned an empty banner",
            endpoint.name
        );
    }
}

fn endpoints() -> [Endpoint; 2] {
    [
        Endpoint {
            name: "imap",
            host: env_string("MAILBOX_SANDBOX_IMAP_HOST", "127.0.0.1"),
            port: env_u16("MAILBOX_SANDBOX_IMAP_PORT", 3143),
        },
        Endpoint {
            name: "smtp",
            host: env_string("MAILBOX_SANDBOX_SMTP_HOST", "127.0.0.1"),
            port: env_u16("MAILBOX_SANDBOX_SMTP_PORT", 3025),
        },
    ]
}

fn read_banner(endpoint: &Endpoint, timeout: Duration) -> String {
    let addr = (endpoint.host.as_str(), endpoint.port)
        .to_socket_addrs()
        .expect("sandbox address resolves")
        .next()
        .expect("sandbox address has at least one socket address");
    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .unwrap_or_else(|error| panic!("{} sandbox connects: {error}", endpoint.name));
    stream
        .set_read_timeout(Some(timeout))
        .expect("read timeout is set");

    let mut buffer = [0_u8; 512];
    let bytes = stream
        .read(&mut buffer)
        .unwrap_or_else(|error| panic!("{} sandbox banner reads: {error}", endpoint.name));
    String::from_utf8_lossy(&buffer[..bytes]).into_owned()
}

fn env_string(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.to_owned())
}

fn env_u16(key: &str, default: u16) -> u16 {
    env::var(key)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn env_u64(key: &str, default: u64) -> u64 {
    env::var(key)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}
