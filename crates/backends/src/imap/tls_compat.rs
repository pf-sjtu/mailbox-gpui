//! IMAP TLS 兼容层：系统 TLS（Windows 上即 Schannel）优先，握手类失败再用 OpenSSL 补一次。
//!
//! 背景：部分老旧邮件网关只接受 PKCS#1 RSA 签名算法（例如 mail.alumni.sjtu.edu.cn），
//! Windows Schannel 在该参数下握手失败，而 OpenSSL 仍能协商成功。默认仍走系统 TLS，
//! 只有握手阶段失败才回退到 OpenSSL，根证书沿用系统根存储（与 Schannel 一致）。

use super::*;
use openssl::ssl::SslConnector;
use std::fmt;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// IMAP 连接用 TLS 流：可能来自系统 TLS，也可能来自 OpenSSL 回退路径。
/// 公开类型：`ImapSession` 需要在 crate 外可命名。
pub enum CompatTlsStream {
    /// 系统 TLS（Windows 上即 Schannel）。
    Native(Box<TlsStream<TcpStream>>),
    /// OpenSSL 回退连接，用于系统 TLS 握手失败的老旧网关。
    OpenSsl(Box<tokio_openssl::SslStream<TcpStream>>),
}

impl fmt::Debug for CompatTlsStream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native(stream) => formatter.debug_tuple("NativeTls").field(stream).finish(),
            Self::OpenSsl(_) => formatter.debug_tuple("OpenSslTls").finish(),
        }
    }
}

macro_rules! delegate {
    ($self:ident, $method:ident, $($arg:ident),*) => {
        match $self.get_mut() {
            CompatTlsStream::Native(stream) => Pin::new(stream.as_mut()).$method($($arg),*),
            CompatTlsStream::OpenSsl(stream) => Pin::new(stream.as_mut()).$method($($arg),*),
        }
    };
}

impl AsyncRead for CompatTlsStream {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        delegate!(self, poll_read, context, buffer)
    }
}

impl AsyncWrite for CompatTlsStream {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        delegate!(self, poll_write, context, buffer)
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        delegate!(self, poll_flush, context)
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        delegate!(self, poll_shutdown, context)
    }
}

/// 系统 TLS 优先；调用方只在握手失败时调用本函数做一次 OpenSSL 回退。
pub(crate) async fn connect_openssl(host: &str, tcp: TcpStream) -> AppResult<CompatTlsStream> {
    let connector = openssl_connector()?;
    let configuration = connector
        .configure()
        .map_err(|error| network_error("IMAP_TLS_OPENSSL_CONFIG", error.to_string(), false))?;
    #[cfg(feature = "insecure-tls-sandbox")]
    let mut configuration = configuration;
    #[cfg(feature = "insecure-tls-sandbox")]
    {
        configuration.set_verify(openssl::ssl::SslVerifyMode::NONE);
        configuration.set_verify_hostname(false);
    }
    let ssl = configuration
        .into_ssl(host)
        .map_err(|error| network_error("IMAP_TLS_OPENSSL_CONFIG", error.to_string(), false))?;
    let mut stream = tokio_openssl::SslStream::new(ssl, tcp)
        .map_err(|error| network_error("IMAP_TLS_OPENSSL_CONFIG", error.to_string(), false))?;
    Pin::new(&mut stream)
        .connect()
        .await
        .map_err(|error| network_error("IMAP_TLS_FAILED", error.to_string(), true))?;
    Ok(CompatTlsStream::OpenSsl(Box::new(stream)))
}

/// 复用进程级 OpenSSL 连接器；根证书来自系统根存储，失败不阻塞启动。
fn openssl_connector() -> AppResult<&'static SslConnector> {
    static CONNECTOR: std::sync::OnceLock<Result<SslConnector, String>> =
        std::sync::OnceLock::new();
    CONNECTOR
        .get_or_init(build_connector)
        .as_ref()
        .map_err(|message| network_error("IMAP_TLS_OPENSSL_UNAVAILABLE", message.clone(), false))
}

fn build_connector() -> Result<SslConnector, String> {
    let mut builder = SslConnector::builder(openssl::ssl::SslMethod::tls_client())
        .map_err(|error| error.to_string())?;
    let _ = builder.set_default_verify_paths();
    let native = rustls_native_certs::load_native_certs();
    let mut imported = 0usize;
    for certificate in native.certs {
        let Ok(root) = openssl::x509::X509::from_der(certificate.as_ref()) else {
            continue;
        };
        if builder.cert_store_mut().add_cert(root).is_ok() {
            imported += 1;
        }
    }
    // 回退只为兼容老网关（它们只认 PKCS#1 签名与 TLS 1.2），因此上限压到 TLS 1.2；
    // 现代服务器在系统 TLS 阶段就会成功，不会走到这里。
    builder
        .set_min_proto_version(Some(openssl::ssl::SslVersion::TLS1_2))
        .and_then(|()| builder.set_max_proto_version(Some(openssl::ssl::SslVersion::TLS1_2)))
        .map_err(|error| error.to_string())?;
    builder.set_verify(openssl::ssl::SslVerifyMode::PEER);
    eprintln!("[imap] openssl tls fallback ready, system roots imported={imported}");
    Ok(builder.build())
}

/// STARTTLS 升级阶段沿用独立错误码，便于区分明文阶段的失败。
pub(crate) fn starttls_stage_error(error: AppError) -> AppError {
    match error {
        AppError::Network {
            code,
            message,
            retryable,
        } if code == "IMAP_TLS_FAILED" => AppError::Network {
            code: "IMAP_STARTTLS_UPGRADE_FAILED".to_owned(),
            message,
            retryable,
        },
        AppError::Network {
            code,
            message,
            retryable,
        } if code == "IMAP_TLS_TIMEOUT" => AppError::Network {
            code: "IMAP_STARTTLS_UPGRADE_TIMEOUT".to_owned(),
            message,
            retryable,
        },
        other => other,
    }
}

/// TLS 尝试顺序：系统 TLS 优先，握手类失败再用 OpenSSL。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TlsBackend {
    /// 系统 TLS（默认首选）。
    Native,
    /// 系统 TLS 握手失败后的 OpenSSL 回退。
    OpenSsl,
}

pub(crate) const TLS_BACKENDS: [TlsBackend; 2] = [TlsBackend::Native, TlsBackend::OpenSsl];

/// 只有 TLS/STARTTLS 升级这类握手失败才值得换 TLS 栈重试；凭据、代理、超时都不重试。
pub(crate) fn should_retry_with_openssl(backend: TlsBackend, error: &AppError) -> bool {
    if backend != TlsBackend::Native {
        return false;
    }
    matches!(error, AppError::Network { code, .. }
        if code == "IMAP_TLS_FAILED" || code == "IMAP_STARTTLS_UPGRADE_FAILED")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "diagnostic probe"]
    async fn debug_client_hello() {
        use openssl::ssl::{Ssl, SslContext, SslMethod, SslVerifyMode, SslVersion};
        let Some(target) = std::env::var("MAILBOX_TLS_COMPAT_HOST").ok() else {
            return;
        };
        let (host, port) = target.rsplit_once(':').expect("host:port");
        let port: u16 = port.parse().expect("port");
        eprintln!("[ch] vendored = {}", openssl::version::version());
        let mut ctx = SslContext::builder(SslMethod::tls_client()).expect("ctx");
        ctx.set_min_proto_version(Some(SslVersion::TLS1_2))
            .expect("min");
        ctx.set_max_proto_version(Some(SslVersion::TLS1_2))
            .expect("max");
        ctx.set_verify(SslVerifyMode::NONE);
        match std::env::var("TLS_PROBE_VARIANT").as_deref() {
            Ok("seclevel0") => ctx.set_security_level(0),
            Ok("sigalgs_pkcs1") => ctx
                .set_sigalgs_list("rsa_pkcs1_sha512:rsa_pkcs1_sha384:rsa_pkcs1_sha256")
                .expect("sigalgs"),
            Ok("groups") => ctx.set_groups_list("X25519:P-256").expect("groups"),
            _ => {}
        }

        let ctx = ctx.build();
        let mut ssl = Ssl::new(&ctx).expect("ssl");
        ssl.set_hostname(host).expect("sni");
        let tcp_host = std::env::var("TLS_PROBE_TCP_HOST").unwrap_or_else(|_| host.to_owned());
        let tcp_port: u16 = std::env::var("TLS_PROBE_TCP_PORT")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(port);
        let tcp = tokio::net::TcpStream::connect((tcp_host.as_str(), tcp_port))
            .await
            .expect("tcp");
        let mut stream = tokio_openssl::SslStream::new(ssl, tcp).expect("wrap");
        match std::pin::Pin::new(&mut stream).connect().await {
            Ok(()) => eprintln!("[ch] OK version={}", stream.ssl().version_str()),
            Err(error) => eprintln!("[ch] err={error}"),
        }
    }

    /// 真实端点探针（默认忽略）：`MAILBOX_TLS_COMPAT_HOST=host:port cargo test -p mailbox-backends -- --ignored`
    /// 备注：2026-11-23 实测 mail.alumni.sjtu.edu.cn 在本机 vendored OpenSSL 下仍被断开（上游限制），
    /// 该用例用于在其它网关或后续 OpenSSL 版本上复验回退路径。
    #[tokio::test]
    #[ignore = "needs live legacy IMAP gateway"]
    async fn openssl_fallback_connects_legacy_gateway() {
        let Some(target) = std::env::var("MAILBOX_TLS_COMPAT_HOST").ok() else {
            return;
        };
        let (host, port) = target
            .rsplit_once(':')
            .expect("MAILBOX_TLS_COMPAT_HOST must be host:port");
        let tcp = tokio::net::TcpStream::connect((host, port.parse::<u16>().expect("port")))
            .await
            .expect("tcp connect");
        let stream = connect_openssl(host, tcp).await;
        assert!(
            stream.is_ok(),
            "openssl fallback failed: {:?}",
            stream.err()
        );
    }

    fn network(code: &str) -> AppError {
        AppError::Network {
            code: code.to_owned(),
            message: "test".to_owned(),
            retryable: true,
        }
    }

    #[test]
    fn openssl_fallback_only_covers_tls_handshake_failures() {
        assert!(should_retry_with_openssl(
            TlsBackend::Native,
            &network("IMAP_TLS_FAILED")
        ));
        assert!(should_retry_with_openssl(
            TlsBackend::Native,
            &network("IMAP_STARTTLS_UPGRADE_FAILED")
        ));
        assert!(!should_retry_with_openssl(
            TlsBackend::Native,
            &network("IMAP_TLS_TIMEOUT")
        ));
        assert!(!should_retry_with_openssl(
            TlsBackend::Native,
            &network("PROXY_CONNECT_FAILED")
        ));
        assert!(!should_retry_with_openssl(
            TlsBackend::OpenSsl,
            &network("IMAP_TLS_FAILED")
        ));
        assert!(!should_retry_with_openssl(
            TlsBackend::Native,
            &AppError::Auth {
                code: "IMAP_XOAUTH2_FAILED".to_owned(),
                message: "test".to_owned(),
                retryable: true,
            }
        ));
    }
}
