use super::*;

pub(crate) async fn socks5_handshake(
    stream: &mut TcpStream,
    proxy: &ProxyTunnelTarget,
    target_host: &str,
    target_port: u16,
) -> AppResult<()> {
    let has_auth = proxy.username.is_some();
    stream
        .write_all(&socks5_greeting(has_auth))
        .await
        .map_err(|error| network_error("SOCKS5_WRITE_FAILED", error.to_string(), true))?;
    let mut method = [0_u8; 2];
    stream
        .read_exact(&mut method)
        .await
        .map_err(|error| network_error("SOCKS5_READ_FAILED", error.to_string(), true))?;
    match parse_socks5_method_reply(&method)? {
        Socks5Method::NoAuth => {}
        Socks5Method::UserPass => {
            let username = proxy.username.clone().unwrap_or_default();
            let password = proxy.password.clone().unwrap_or_default();
            stream
                .write_all(&socks5_userpass_request(&username, &password)?)
                .await
                .map_err(|error| network_error("SOCKS5_WRITE_FAILED", error.to_string(), true))?;
            let mut auth_reply = [0_u8; 2];
            stream
                .read_exact(&mut auth_reply)
                .await
                .map_err(|error| network_error("SOCKS5_READ_FAILED", error.to_string(), true))?;
            if auth_reply[1] != 0x00 {
                return Err(auth_error(
                    "SOCKS5_AUTH_REJECTED",
                    "socks5 username/password authentication failed",
                ));
            }
        }
    }
    stream
        .write_all(&socks5_connect_request(target_host, target_port)?)
        .await
        .map_err(|error| network_error("SOCKS5_WRITE_FAILED", error.to_string(), true))?;
    // 应答固定头 4 字节(VER REP RSV ATYP) + 绑定地址 + 2 字节端口。
    // 必须按 ATYP 精确读尽，否则残留字节会污染随后覆盖在同一 TcpStream 上的 TLS 握手。
    let mut head = [0_u8; 4];
    stream
        .read_exact(&mut head)
        .await
        .map_err(|error| network_error("SOCKS5_READ_FAILED", error.to_string(), true))?;
    validate_socks5_connect_reply(&head)?;
    // 域名型(ATYP=0x03)绑定地址首字节是长度 L，其后是 L 字节域名；IPv4/IPv6 为定长。
    let address_len = match head[3] {
        0x03 => {
            let mut len_byte = [0_u8; 1];
            stream
                .read_exact(&mut len_byte)
                .await
                .map_err(|error| network_error("SOCKS5_READ_FAILED", error.to_string(), true))?;
            usize::from(len_byte[0])
        }
        atyp => socks5_bound_address_len(atyp)?,
    };
    // 余下 = 绑定地址(address_len) + 2 字节端口。
    let mut rest = vec![0_u8; address_len + 2];
    stream
        .read_exact(&mut rest)
        .await
        .map_err(|error| network_error("SOCKS5_READ_FAILED", error.to_string(), true))?;
    Ok(())
}

/// 构造 SOCKS5 问候：版本 5 + 方法列表（无认证，可选用户名/密码）。
#[must_use]
pub fn socks5_greeting(has_auth: bool) -> Vec<u8> {
    if has_auth {
        vec![0x05, 0x02, 0x00, 0x02]
    } else {
        vec![0x05, 0x01, 0x00]
    }
}

/// SOCKS5 服务端选择的认证方法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Socks5Method {
    /// 无需认证。
    NoAuth,
    /// 用户名/密码（RFC 1929）。
    UserPass,
}

/// 解析 SOCKS5 方法选择应答。
///
/// # Errors
///
/// 当版本不符或方法为 `0xFF`（无可接受方法）时返回错误。
pub fn parse_socks5_method_reply(reply: &[u8; 2]) -> AppResult<Socks5Method> {
    if reply[0] != 0x05 {
        return Err(protocol_error(
            "SOCKS5_BAD_VERSION",
            "unexpected socks version",
        ));
    }
    match reply[1] {
        0x00 => Ok(Socks5Method::NoAuth),
        0x02 => Ok(Socks5Method::UserPass),
        0xFF => Err(auth_error(
            "SOCKS5_NO_ACCEPTABLE_METHOD",
            "socks5 server rejected all auth methods",
        )),
        other => Err(protocol_error(
            "SOCKS5_UNSUPPORTED_METHOD",
            format!("unsupported socks5 method {other:#x}"),
        )),
    }
}

/// 构造 RFC 1929 用户名/密码认证请求。
///
/// # Errors
///
/// 当用户名或密码超过 255 字节时返回错误。
pub fn socks5_userpass_request(username: &str, password: &str) -> AppResult<Vec<u8>> {
    if username.len() > 255 || password.len() > 255 {
        return Err(protocol_error(
            "SOCKS5_CREDENTIAL_TOO_LONG",
            "socks5 username/password must be <= 255 bytes",
        ));
    }
    let mut request = Vec::with_capacity(3 + username.len() + password.len());
    request.push(0x01);
    request.push(u8::try_from(username.len()).unwrap_or(0));
    request.extend_from_slice(username.as_bytes());
    request.push(u8::try_from(password.len()).unwrap_or(0));
    request.extend_from_slice(password.as_bytes());
    Ok(request)
}

/// 构造 SOCKS5 CONNECT 请求（域名地址类型 ATYP=3）。
///
/// # Errors
///
/// 当目标主机名超过 255 字节时返回错误。
pub fn socks5_connect_request(host: &str, port: u16) -> AppResult<Vec<u8>> {
    if host.len() > 255 {
        return Err(protocol_error(
            "SOCKS5_HOST_TOO_LONG",
            "socks5 target host must be <= 255 bytes",
        ));
    }
    let mut request = Vec::with_capacity(7 + host.len());
    request.extend_from_slice(&[0x05, 0x01, 0x00, 0x03]);
    request.push(u8::try_from(host.len()).unwrap_or(0));
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    Ok(request)
}

/// 校验 SOCKS5 CONNECT 应答固定头（版本、REP=0 成功）。
///
/// # Errors
///
/// 当版本不符或 REP 非 0 时返回带原因的错误。
pub fn validate_socks5_connect_reply(head: &[u8; 4]) -> AppResult<()> {
    if head[0] != 0x05 {
        return Err(protocol_error(
            "SOCKS5_BAD_VERSION",
            "unexpected socks version",
        ));
    }
    match head[1] {
        0x00 => Ok(()),
        code => Err(network_error(
            "SOCKS5_CONNECT_REJECTED",
            format!(
                "socks5 connect failed with reply code {code:#x}: {}",
                socks5_reply_reason(code)
            ),
            true,
        )),
    }
}

pub(crate) fn socks5_reply_reason(code: u8) -> &'static str {
    match code {
        0x01 => "general failure",
        0x02 => "connection not allowed",
        0x03 => "network unreachable",
        0x04 => "host unreachable",
        0x05 => "connection refused",
        0x06 => "ttl expired",
        0x07 => "command not supported",
        0x08 => "address type not supported",
        _ => "unknown",
    }
}

/// 计算 SOCKS5 应答绑定地址长度（按 ATYP）。
///
/// # Errors
///
/// 当地址类型未知时返回错误。
pub fn socks5_bound_address_len(atyp: u8) -> AppResult<usize> {
    match atyp {
        0x01 => Ok(4),  // IPv4
        0x04 => Ok(16), // IPv6
        // 域名(0x03)为变长，必须由调用方读首字节长度后两阶段读取，不走此固定长度路径。
        other => Err(protocol_error(
            "SOCKS5_BAD_ATYP",
            format!("unsupported or variable socks5 bound address type {other:#x}"),
        )),
    }
}
