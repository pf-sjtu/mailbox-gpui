#![allow(clippy::wildcard_imports)]
//! IMAP/SMTP 集成测试：覆盖文件夹操作、邮件标志、移动/复制等关键路径
//!
//! 默认 `#[ignore]`，需启用 `insecure-tls-sandbox` feature + `GreenMail` 沙箱。
//! 运行方式：
//! ```text
//! java -Dgreenmail.setup.test.all -Dgreenmail.users=test@example.test:test-password \
//!   -jar greenmail-standalone-2.1.8.jar
//! cargo test -p mailbox-backends --features insecure-tls-sandbox \
//!   --test imap_integration -- --ignored --nocapture
//! ```

#[cfg(feature = "insecure-tls-sandbox")]
mod sandbox_helpers {
    use mailbox_core::EmailAddress;

    pub fn env_or(key: &str, default: &str) -> String {
        std::env::var(key)
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| default.to_owned())
    }

    pub fn env_u16(key: &str, default: u16) -> u16 {
        std::env::var(key)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    pub fn addr(address: &str) -> EmailAddress {
        EmailAddress {
            display_name: None,
            address: address.to_owned(),
        }
    }

    pub struct SandboxConfig {
        pub host: String,
        pub imaps_port: u16,
        pub smtps_port: u16,
        pub username: String,
        pub password: String,
    }

    pub fn load_config() -> SandboxConfig {
        SandboxConfig {
            host: env_or("MAILBOX_SANDBOX_HOST", "127.0.0.1"),
            imaps_port: env_u16("MAILBOX_SANDBOX_IMAPS_PORT", 3993),
            smtps_port: env_u16("MAILBOX_SANDBOX_SMTPS_PORT", 3465),
            username: env_or("MAILBOX_SANDBOX_USERNAME", "test@example.test"),
            password: env_or("MAILBOX_SANDBOX_PASSWORD", "test-password"),
        }
    }
}

mod part1;
mod part2;
mod part3;
mod part4;
