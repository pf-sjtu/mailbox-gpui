//! 账户添加阶段的最小真实协议鉴权校验。

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use mailbox_core::{AppError, AppResult, MailServerPreset, SocketSecurity};
use native_tls::{TlsConnector, TlsStream};
use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

enum ProbeStream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl Read for ProbeStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for ProbeStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}

/// 校验 SMTP 登录。不发送邮件。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回结构化业务错误。
pub fn validate_smtp_login(
    server: &MailServerPreset,
    username: &str,
    secret: &str,
    timeout: Duration,
) -> AppResult<()> {
    let mut stream = connect(server, timeout)?;
    expect_smtp_code(&mut stream, 220, "SMTP_GREETING_REJECTED")?;
    smtp_ehlo(&mut stream)?;
    if server.security == SocketSecurity::Starttls {
        write_command(&mut stream, "STARTTLS\r\n")?;
        expect_smtp_code(&mut stream, 220, "SMTP_STARTTLS_FAILED")?;
        stream = upgrade_tls(stream, &server.host)?;
        smtp_ehlo(&mut stream)?;
    }
    write_command(&mut stream, "AUTH LOGIN\r\n")?;
    expect_smtp_code(&mut stream, 334, "SMTP_AUTH_LOGIN_UNSUPPORTED")?;
    write_command(&mut stream, &format!("{}\r\n", BASE64.encode(username)))?;
    expect_smtp_code(&mut stream, 334, "SMTP_USERNAME_REJECTED")?;
    write_command(&mut stream, &format!("{}\r\n", BASE64.encode(secret)))?;
    expect_smtp_code(&mut stream, 235, "SMTP_LOGIN_FAILED")?;
    let _ = write_command(&mut stream, "QUIT\r\n");
    Ok(())
}

fn connect(server: &MailServerPreset, timeout: Duration) -> AppResult<ProbeStream> {
    crate::network_policy::require_network_access()?;
    let address = (server.host.as_str(), server.port)
        .to_socket_addrs()
        .map_err(|error| network_error("DNS_RESOLUTION_FAILED", &error.to_string()))?
        .next()
        .ok_or_else(|| network_error("DNS_RESOLUTION_EMPTY", "no socket address returned"))?;
    let stream = TcpStream::connect_timeout(&address, timeout)
        .map_err(|error| network_error("TCP_CONNECT_FAILED", &error.to_string()))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|error| network_error("TCP_TIMEOUT_CONFIG_FAILED", &error.to_string()))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|error| network_error("TCP_TIMEOUT_CONFIG_FAILED", &error.to_string()))?;
    if server.security == SocketSecurity::Ssl {
        return upgrade_tls(ProbeStream::Plain(stream), &server.host);
    }
    Ok(ProbeStream::Plain(stream))
}

fn upgrade_tls(stream: ProbeStream, host: &str) -> AppResult<ProbeStream> {
    let ProbeStream::Plain(stream) = stream else {
        return Err(AppError::Internal {
            code: "TLS_STREAM_ALREADY_UPGRADED".to_owned(),
            message: "stream is already TLS".to_owned(),
            retryable: false,
        });
    };
    let connector = TlsConnector::new()
        .map_err(|error| network_error("TLS_CONNECTOR_FAILED", &error.to_string()))?;
    connector
        .connect(host, stream)
        .map(|stream| ProbeStream::Tls(Box::new(stream)))
        .map_err(|error| network_error("TLS_HANDSHAKE_FAILED", &error.to_string()))
}

fn smtp_ehlo(stream: &mut ProbeStream) -> AppResult<()> {
    write_command(stream, "EHLO localhost\r\n")?;
    expect_smtp_code(stream, 250, "SMTP_EHLO_FAILED")
}

fn expect_smtp_code(stream: &mut ProbeStream, expected: u16, code: &str) -> AppResult<()> {
    let response = read_smtp_response(stream)?;
    if response.starts_with(&expected.to_string()) {
        Ok(())
    } else if expected == 235 {
        Err(auth_error(code, &response))
    } else {
        Err(protocol_error(code, &response))
    }
}

fn read_smtp_response(stream: &mut ProbeStream) -> AppResult<String> {
    let mut response = String::new();
    loop {
        let line = read_line(stream)?;
        let done = line.len() >= 4 && line.as_bytes().get(3) == Some(&b' ');
        response.push_str(&line);
        if done {
            return Ok(response);
        }
    }
}

fn read_line(stream: &mut ProbeStream) -> AppResult<String> {
    let mut bytes = Vec::new();
    let mut buf = [0_u8; 1];
    loop {
        let read = stream
            .read(&mut buf)
            .map_err(|error| network_error("SOCKET_READ_FAILED", &error.to_string()))?;
        if read == 0 {
            return Err(network_error("SOCKET_CLOSED", "server closed connection"));
        }
        bytes.push(buf[0]);
        if buf[0] == b'\n' {
            return String::from_utf8(bytes)
                .map_err(|error| protocol_error("UTF8_INVALID", &error.to_string()));
        }
    }
}

fn write_command(stream: &mut ProbeStream, command: &str) -> AppResult<()> {
    stream
        .write_all(command.as_bytes())
        .and_then(|()| stream.flush())
        .map_err(|error| network_error("SOCKET_WRITE_FAILED", &error.to_string()))
}

fn network_error(code: &str, message: &str) -> AppError {
    AppError::Network {
        code: code.to_owned(),
        message: message.to_owned(),
        retryable: true,
    }
}

fn protocol_error(code: &str, message: &str) -> AppError {
    AppError::Network {
        code: code.to_owned(),
        message: message.trim().to_owned(),
        retryable: false,
    }
}

fn auth_error(code: &str, message: &str) -> AppError {
    AppError::Auth {
        code: code.to_owned(),
        message: message.trim().to_owned(),
        retryable: false,
    }
}

#[cfg(all(test, not(feature = "ui-harness")))]
mod tests {
    use super::{AppError, MailServerPreset, SocketSecurity, validate_smtp_login};
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        time::Duration,
    };

    #[test]
    fn smtp_probe_distinguishes_starttls_rejection_and_transport_loss() {
        let timeout = Duration::from_secs(3);
        for reject_starttls in [true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(timeout)).unwrap();
                socket.write_all(b"220 loopback SMTP\r\n").unwrap();
                let mut socket = BufReader::new(socket);
                let mut line = String::new();
                socket.read_line(&mut line).unwrap();
                assert_eq!(line, "EHLO localhost\r\n");
                socket
                    .get_mut()
                    .write_all(b"250-loopback\r\n250 STARTTLS\r\n")
                    .unwrap();
                line.clear();
                socket.read_line(&mut line).unwrap();
                assert_eq!(line, "STARTTLS\r\n");
                if reject_starttls {
                    socket.get_mut().write_all(b"454 unavailable\r\n").unwrap();
                    line.clear();
                    assert_eq!(
                        socket.read_line(&mut line).unwrap(),
                        0,
                        "TLS 拒绝后不得发出认证指令"
                    );
                }
            });
            let result = validate_smtp_login(
                &MailServerPreset {
                    host: address.ip().to_string(),
                    port: address.port(),
                    security: SocketSecurity::Starttls,
                },
                "fixture-user",
                "fixture-secret",
                timeout,
            );
            server.join().unwrap();
            let Err(AppError::Network {
                code, retryable, ..
            }) = result
            else {
                panic!("预期网络分类错误: {result:?}");
            };
            assert_eq!(retryable, !reject_starttls);
            assert_eq!(
                code,
                if reject_starttls {
                    "SMTP_STARTTLS_FAILED"
                } else {
                    "SOCKET_CLOSED"
                }
            );
        }
    }
}
