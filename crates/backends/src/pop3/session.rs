use super::*;
use tokio::io::AsyncReadExt as _;

const MAX_POP3_MIME_BYTES: usize = 64 * 1024 * 1024;

pub(crate) struct Pop3Session {
    pub(crate) reader: BufReader<NetworkStream>,
    pub(crate) timeout: Duration,
}

impl Pop3Session {
    pub(crate) fn new(stream: NetworkStream, timeout: Duration) -> Self {
        Self {
            reader: BufReader::new(stream),
            timeout,
        }
    }

    pub(crate) async fn read_greeting(&mut self) -> AppResult<()> {
        self.read_ok_line("POP3_GREETING_FAILED").await.map(|_| ())
    }

    pub(crate) async fn starttls(mut self, host: &str) -> AppResult<Self> {
        self.command_single("STLS").await?;
        let timeout = self.timeout;
        let stream = self.reader.into_inner();
        let NetworkStream::Plain(tcp) = stream else {
            return Err(protocol_error(
                "POP3_STARTTLS_STATE_INVALID",
                "pop3 stream was already tls",
            ));
        };
        let tls = connect_tls(host, tcp, timeout).await?;
        Ok(Self::new(NetworkStream::Tls(Box::new(tls)), timeout))
    }

    pub(crate) async fn command_single(&mut self, command: &str) -> AppResult<String> {
        self.write_command(command).await?;
        self.read_ok_line("POP3_COMMAND_FAILED").await
    }

    pub(crate) async fn command_multiline(&mut self, command: &str) -> AppResult<Vec<String>> {
        self.write_command(command).await?;
        self.read_ok_line("POP3_COMMAND_FAILED").await?;
        let mut raw_lines = Vec::new();
        loop {
            let line = self.read_line().await?;
            raw_lines.push(line.clone());
            if line.trim_end_matches(['\r', '\n']) == "." {
                break;
            }
        }
        parse_multiline_response_lines(&raw_lines)
    }

    pub(crate) async fn retrieve_rfc822(&mut self, number: u32) -> AppResult<Vec<u8>> {
        self.write_command(&format!("RETR {number}")).await?;
        self.read_ok_line("POP3_COMMAND_FAILED").await?;
        read_rfc822(&mut self.reader, self.timeout, MAX_POP3_MIME_BYTES).await
    }

    pub(crate) async fn quit(&mut self) {
        let _ = self.command_single("QUIT").await;
    }

    pub(crate) async fn write_command(&mut self, command: &str) -> AppResult<()> {
        validate_pop3_command(command)?;
        let stream = self.reader.get_mut();
        tokio::time::timeout(self.timeout, stream.write_all(command.as_bytes()))
            .await
            .map_err(|error| timeout_error("POP3_WRITE_TIMEOUT", error.to_string()))?
            .map_err(|error| network_error("POP3_WRITE_FAILED", error.to_string(), true))?;
        tokio::time::timeout(self.timeout, stream.write_all(b"\r\n"))
            .await
            .map_err(|error| timeout_error("POP3_WRITE_TIMEOUT", error.to_string()))?
            .map_err(|error| network_error("POP3_WRITE_FAILED", error.to_string(), true))?;
        tokio::time::timeout(self.timeout, stream.flush())
            .await
            .map_err(|error| timeout_error("POP3_WRITE_TIMEOUT", error.to_string()))?
            .map_err(|error| network_error("POP3_WRITE_FAILED", error.to_string(), true))
    }

    pub(crate) async fn read_ok_line(&mut self, code: &str) -> AppResult<String> {
        let line = self.read_line().await?;
        parse_single_line_response(&line).map_err(|error| match error {
            AppError::Auth { message, .. } => auth_error(code, message),
            _ => error,
        })
    }

    pub(crate) async fn read_line(&mut self) -> AppResult<String> {
        let mut line = String::new();
        let bytes = tokio::time::timeout(self.timeout, self.reader.read_line(&mut line))
            .await
            .map_err(|error| timeout_error("POP3_READ_TIMEOUT", error.to_string()))?
            .map_err(|error| network_error("POP3_READ_FAILED", error.to_string(), true))?;
        if bytes == 0 {
            return Err(network_error(
                "POP3_CONNECTION_CLOSED",
                "pop3 connection closed",
                true,
            ));
        }
        Ok(line)
    }
}

async fn read_rfc822(
    reader: &mut (impl tokio::io::AsyncBufRead + Unpin),
    timeout: Duration,
    max_bytes: usize,
) -> AppResult<Vec<u8>> {
    let too_large = || protocol_error("POP3_MIME_TOO_LARGE", "POP3 邮件超过正文下载限制");
    let mut body = Vec::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        let remaining = max_bytes - body.len();
        // 给终止点及透明传输额外的点留出空间，同时限制单行内存占用。
        let mut limited =
            (&mut *reader).take(u64::try_from(remaining + 3).expect("有界 MIME 长度"));
        let count = tokio::time::timeout(timeout, limited.read_until(b'\n', &mut line))
            .await
            .map_err(|error| timeout_error("POP3_READ_TIMEOUT", error.to_string()))?
            .map_err(|error| network_error("POP3_READ_FAILED", error.to_string(), true))?;
        if count == 0 {
            return Err(network_error(
                "POP3_CONNECTION_CLOSED",
                "pop3 connection closed",
                true,
            ));
        }
        if matches!(line.as_slice(), b".\r\n" | b".\n") {
            return Ok(body);
        }
        let part = if line.starts_with(b"..") {
            &line[1..]
        } else {
            &line
        };
        if part.len() > remaining {
            return Err(too_large());
        }
        if !part.ends_with(b"\n") {
            return Err(network_error(
                "POP3_CONNECTION_CLOSED",
                "POP3 MIME 未收到结束行",
                true,
            ));
        }
        body.extend_from_slice(part);
    }
}

pub(crate) enum NetworkStream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for NetworkStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Plain(stream) => Pin::new(stream).poll_read(context, buffer),
            Self::Tls(stream) => Pin::new(stream).poll_read(context, buffer),
        }
    }
}

impl AsyncWrite for NetworkStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match &mut *self {
            Self::Plain(stream) => Pin::new(stream).poll_write(context, buffer),
            Self::Tls(stream) => Pin::new(stream).poll_write(context, buffer),
        }
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Plain(stream) => Pin::new(stream).poll_flush(context),
            Self::Tls(stream) => Pin::new(stream).poll_flush(context),
        }
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(context),
            Self::Tls(stream) => Pin::new(stream).poll_shutdown(context),
        }
    }
}

pub(crate) async fn connect_tcp(
    config: &Pop3ConnectionConfig,
    proxy: Option<&crate::proxy_tunnel::ProxyTunnelTarget>,
) -> AppResult<TcpStream> {
    crate::proxy_tunnel::connect_target(&config.host, config.port, proxy, config.timeout).await
}

pub(crate) async fn connect_tls(
    host: &str,
    tcp: TcpStream,
    timeout: Duration,
) -> AppResult<TlsStream<TcpStream>> {
    connect_with_tls(TlsConnector::new(), host, tcp, timeout).await
}

pub(crate) async fn connect_with_tls(
    connector: TlsConnector,
    host: &str,
    tcp: TcpStream,
    timeout: Duration,
) -> AppResult<TlsStream<TcpStream>> {
    tokio::time::timeout(timeout, connector.connect(host, tcp))
        .await
        .map_err(|error| timeout_error("POP3_TLS_TIMEOUT", error.to_string()))?
        .map_err(|error| network_error("POP3_TLS_FAILED", error.to_string(), true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pop3_mime_preserves_non_utf8_bytes_and_dot_stuffing() {
        let mut reader = BufReader::new(&b"Subject: Body\r\n\r\n..\xffbytes\r\n.\r\n"[..]);
        let expected = b"Subject: Body\r\n\r\n.\xffbytes\r\n";
        let body = read_rfc822(&mut reader, Duration::from_secs(1), expected.len())
            .await
            .unwrap();
        assert_eq!(body, expected);
    }

    #[tokio::test]
    async fn pop3_mime_rejects_an_oversized_line_before_consuming_it() {
        let mut reader = BufReader::with_capacity(4, &b"1234567890123456\r\n.\r\n"[..]);
        let error = read_rfc822(&mut reader, Duration::from_secs(1), 4)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("POP3_MIME_TOO_LARGE"));
        assert_eq!(reader.read_u8().await.unwrap(), b'8');
    }
}
