use super::*;

pub(crate) async fn http_connect(
    stream: &mut TcpStream,
    proxy: &ProxyTunnelTarget,
    target_host: &str,
    target_port: u16,
) -> AppResult<()> {
    let auth = match (&proxy.username, &proxy.password) {
        (Some(user), password) => Some((user.as_str(), password.as_deref().unwrap_or(""))),
        _ => None,
    };
    let request = http_connect_request(target_host, target_port, auth);
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|error| network_error("HTTP_CONNECT_WRITE_FAILED", error.to_string(), true))?;
    // 逐字节读到状态头终止符 \r\n\r\n 为止，绝不越过该边界多读目标流字节
    // （CONNECT 隧道建立后服务端可能紧随发数据，多读会污染随后的 TLS 握手）。
    let mut buffer = Vec::new();
    let mut byte = [0_u8; 1];
    loop {
        stream
            .read_exact(&mut byte)
            .await
            .map_err(|error| network_error("HTTP_CONNECT_READ_FAILED", error.to_string(), true))?;
        buffer.push(byte[0]);
        if buffer.ends_with(b"\r\n\r\n") {
            break;
        }
        if buffer.len() > 16 * 1024 {
            return Err(network_error(
                "HTTP_CONNECT_HEADER_TOO_LARGE",
                "http proxy CONNECT response header exceeded 16KiB",
                false,
            ));
        }
    }
    parse_http_connect_status(&String::from_utf8_lossy(&buffer))
}

/// 构造 HTTP CONNECT 隧道请求。
#[must_use]
pub fn http_connect_request(host: &str, port: u16, auth: Option<(&str, &str)>) -> String {
    use base64::Engine;
    let mut request = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    if let Some((user, pass)) = auth {
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}").as_bytes());
        request.push_str("Proxy-Authorization: Basic ");
        request.push_str(&encoded);
        request.push_str("\r\n");
    }
    request.push_str("Proxy-Connection: keep-alive\r\n\r\n");
    request
}

/// 解析 HTTP CONNECT 应答状态行，2xx 视为隧道建立。
///
/// # Errors
///
/// 当状态行缺失或状态码非 2xx 时返回错误。
pub fn parse_http_connect_status(response: &str) -> AppResult<()> {
    let status_line = response
        .lines()
        .next()
        .ok_or_else(|| protocol_error("HTTP_CONNECT_NO_STATUS", "empty http connect response"))?;
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or_else(|| {
            protocol_error(
                "HTTP_CONNECT_BAD_STATUS",
                format!("malformed http connect status: {status_line}"),
            )
        })?;
    if (200..300).contains(&code) {
        Ok(())
    } else {
        Err(network_error(
            "HTTP_CONNECT_REJECTED",
            format!("http proxy CONNECT failed: {status_line}"),
            true,
        ))
    }
}
