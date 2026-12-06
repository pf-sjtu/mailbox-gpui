use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const READ_BLOCK: usize = 16 * 1024;

/// 把预算施加在协议解析器前，避免服务器返回超出请求大小的 IMAP literal。
#[derive(Debug)]
pub(super) struct Ingress<T> {
    inner: T,
    remaining: usize,
    literal_limit: usize,
    frame: Frame,
    ready: Vec<u8>,
    delivered: usize,
    pub(super) exceeded: bool,
}

impl<T> Ingress<T> {
    pub(super) const fn new(inner: T, limit: usize) -> Self {
        Self {
            inner,
            remaining: limit,
            literal_limit: limit,
            frame: Frame::new(),
            ready: Vec::new(),
            delivered: 0,
            exceeded: false,
        }
    }

    pub(super) const fn reset(&mut self, limit: usize, literal_limit: usize) {
        self.remaining = limit;
        self.literal_limit = literal_limit;
        self.exceeded = false;
    }

    fn exceeded(&mut self) -> Poll<io::Result<()>> {
        self.exceeded = true;
        Poll::Ready(Err(io::Error::other(
            "IMAP response ingress budget exceeded",
        )))
    }

    fn deliver(&mut self, target: &mut ReadBuf<'_>) {
        let next = self.ready.len().min(self.delivered + target.remaining());
        target.put_slice(&self.ready[self.delivered..next]);
        self.delivered = next;
        if self.delivered == self.ready.len() {
            self.ready.clear();
            self.delivered = 0;
        }
    }
}

#[derive(Debug)]
struct Frame {
    literal_remaining: usize,
    quoted: bool,
    escaped: bool,
    marker: Marker,
    prefix: Prefix,
    depth: usize,
    origin: Origin,
}

#[derive(Debug)]
enum Origin {
    None,
    SectionEnd,
    Open,
    Digits,
    End,
}

#[derive(Debug)]
enum Prefix {
    Start,
    Star,
    Untagged { name: [u8; 8], length: usize },
    Syntax,
    Text,
}

impl Prefix {
    fn next(&mut self, byte: u8) {
        if byte == b'\n' {
            *self = Self::Start;
            return;
        }
        match self {
            Self::Start if byte == b'*' => *self = Self::Star,
            Self::Star if byte == b' ' => {
                *self = Self::Untagged {
                    name: [0; 8],
                    length: 0,
                }
            }
            Self::Start | Self::Star => *self = Self::Text,
            Self::Untagged { name, length } if byte == b' ' => {
                *self = if matches!(
                    &name[..*length],
                    b"OK" | b"NO" | b"BAD" | b"BYE" | b"PREAUTH"
                ) {
                    Self::Text
                } else {
                    Self::Syntax
                };
            }
            Self::Untagged { name, length } if *length < name.len() => {
                name[*length] = byte.to_ascii_uppercase();
                *length += 1;
            }
            Self::Untagged { .. } => *self = Self::Syntax,
            _ => {}
        }
    }
}

#[derive(Debug)]
enum Marker {
    None,
    Open,
    Digits(usize),
    Closed(usize),
    Ending(usize),
}

impl Frame {
    const fn new() -> Self {
        Self {
            literal_remaining: 0,
            quoted: false,
            escaped: false,
            marker: Marker::None,
            prefix: Prefix::Start,
            depth: 0,
            origin: Origin::None,
        }
    }

    fn normalize(&mut self, mut bytes: &[u8], ready: &mut Vec<u8>, limit: usize) -> bool {
        while !bytes.is_empty() {
            if self.literal_remaining != 0 {
                let skip = self.literal_remaining.min(bytes.len());
                self.literal_remaining -= skip;
                ready.extend_from_slice(&bytes[..skip]);
                bytes = &bytes[skip..];
                continue;
            }
            let byte = bytes[0];
            bytes = &bytes[1..];
            if !matches!(self.prefix, Prefix::Syntax) {
                ready.push(byte);
                self.prefix.next(byte);
                continue;
            }
            if self.quoted {
                ready.push(byte);
                match (self.escaped, byte) {
                    (_, b'\n') => {
                        self.quoted = false;
                        self.prefix = Prefix::Start;
                        self.depth = 0;
                    }
                    (false, b'"') => self.quoted = false,
                    (false, b'\\') => {
                        self.escaped = true;
                        continue;
                    }
                    _ => {}
                }
                self.escaped = false;
                continue;
            }
            // GreenMail 的分段响应省略了 `<origin>` 和 literal 之间的空格。
            // 仅修正未加引号的 section 数字后缀，不改变 literal 内的任何内容。
            let origin = std::mem::replace(&mut self.origin, Origin::None);
            self.origin = match (origin, byte) {
                (_, b']') => Origin::SectionEnd,
                (Origin::SectionEnd, b'<') => Origin::Open,
                (Origin::Open | Origin::Digits, b'0'..=b'9') => Origin::Digits,
                (Origin::Digits, b'>') => Origin::End,
                (Origin::End, b'{') => {
                    ready.push(b' ');
                    Origin::None
                }
                _ => Origin::None,
            };
            ready.push(byte);
            match byte {
                b'"' => self.quoted = true,
                b'(' => {
                    self.depth += 1;
                    if self.depth > 128 {
                        return false;
                    }
                }
                b')' => self.depth = self.depth.saturating_sub(1),
                _ => {}
            }
            let previous = std::mem::replace(&mut self.marker, Marker::None);
            self.marker = match (previous, byte) {
                (_, b'{') => Marker::Open,
                (Marker::Open, b'0'..=b'9') => Marker::Digits(usize::from(byte - b'0')),
                (Marker::Digits(size), b'0'..=b'9') => Marker::Digits(
                    size.saturating_mul(10)
                        .saturating_add(usize::from(byte - b'0')),
                ),
                (Marker::Digits(size), b'}') => Marker::Closed(size),
                (Marker::Closed(size), b'\r') => Marker::Ending(size),
                (Marker::Ending(size), b'\n') => {
                    if size > limit {
                        return false;
                    }
                    self.literal_remaining = size;
                    Marker::None
                }
                (_, b'\n') => {
                    self.prefix = Prefix::Start;
                    self.depth = 0;
                    Marker::None
                }
                _ => Marker::None,
            };
        }
        true
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for Ingress<T> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        target: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if target.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        let this = self.get_mut();
        if this.exceeded {
            return this.exceeded();
        }
        if !this.ready.is_empty() {
            this.deliver(target);
            return Poll::Ready(Ok(()));
        }
        let allowed = this.remaining.min(target.remaining()).min(READ_BLOCK);
        if allowed == 0 {
            return this.exceeded();
        }
        let mut scratch = [0; READ_BLOCK];
        let mut window = ReadBuf::new(&mut scratch[..allowed]);
        match Pin::new(&mut this.inner).poll_read(cx, &mut window) {
            Poll::Ready(Ok(())) => {
                let count = window.filled().len();
                if !this
                    .frame
                    .normalize(window.filled(), &mut this.ready, this.literal_limit)
                {
                    return this.exceeded();
                }
                this.remaining -= count;
                this.deliver(target);
                Poll::Ready(Ok(()))
            }
            result => result,
        }
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Ingress<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
