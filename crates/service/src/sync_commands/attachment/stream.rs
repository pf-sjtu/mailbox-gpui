use base64::{Engine as _, engine::general_purpose::STANDARD};
use mail_parser::{MessageParser, MimeHeaders, PartType};
use std::collections::HashSet;
use std::io::{self, BufRead, Write};

const LINE_LIMIT: usize = 64 * 1024;
const HEADER_LIMIT: usize = 256 * 1024;
const PART_LIMIT: usize = 128;
pub(super) const SCAN_LIMIT: usize = 1024 * 1024 * 1024;
const CHECK_INTERVAL: usize = 1024 * 1024;
const BLOCK: usize = 32 * 1024;

#[derive(Debug)]
pub(super) enum StreamError {
    Unsupported,
    Io(io::Error),
    AttachmentLimit,
    ScanLimit,
    Cancelled,
    Locked,
    Malformed,
}

impl From<io::Error> for StreamError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Literal,
    Base64,
    QuotedPrintable,
}

struct Scanner<R, F> {
    reader: R,
    check: F,
    scanned: usize,
    next_check: usize,
}

impl<R: BufRead, F: FnMut() -> Result<(), StreamError>> Scanner<R, F> {
    fn advance(&mut self, count: usize) -> Result<(), StreamError> {
        self.scanned += count;
        if self.scanned > SCAN_LIMIT {
            return Err(StreamError::ScanLimit);
        }
        if self.scanned >= self.next_check {
            (self.check)()?;
            self.next_check = self.scanned + CHECK_INTERVAL;
        }
        Ok(())
    }

    fn line(&mut self, line: &mut Vec<u8>) -> Result<(), StreamError> {
        line.clear();
        loop {
            let bytes = self.reader.fill_buf()?;
            if bytes.is_empty() {
                return Err(StreamError::Malformed);
            }
            let newline = bytes.iter().position(|byte| *byte == b'\n');
            let count = newline.map_or(bytes.len(), |index| index + 1);
            if line.len() + count > LINE_LIMIT {
                return Err(StreamError::Unsupported);
            }
            line.extend_from_slice(&bytes[..count]);
            self.reader.consume(count);
            self.advance(count)?;
            if newline.is_some() {
                return if line.ends_with(b"\r\n") {
                    Ok(())
                } else {
                    Err(StreamError::Unsupported)
                };
            }
        }
    }

    fn headers(
        &mut self,
        line: &mut Vec<u8>,
        boundaries: &[&[u8]],
    ) -> Result<Vec<u8>, StreamError> {
        let mut headers = Vec::new();
        let mut mime_headers = 0u8;
        let mut can_fold = false;
        loop {
            self.line(line)?;
            if headers.len() + line.len() > HEADER_LIMIT
                || boundaries.iter().any(|marker| line.starts_with(marker))
            {
                return Err(StreamError::Unsupported);
            }
            headers.extend_from_slice(line);
            if line == b"\r\n" {
                return Ok(headers);
            }
            if line[..line.len() - 2]
                .iter()
                .any(|byte| !(b' '..=b'~').contains(byte) && *byte != b'\t')
            {
                return Err(StreamError::Unsupported);
            }
            // MIME 参数可折叠。传输编码保持严格单行，确保两条解析路径含义相同。
            if matches!(line[0], b' ' | b'\t') {
                if can_fold {
                    continue;
                }
                return Err(StreamError::Unsupported);
            }
            let Some((name, _)) = header_pair(line) else {
                return Err(StreamError::Unsupported);
            };
            if name.is_empty()
                || !name
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
            {
                return Err(StreamError::Unsupported);
            }
            can_fold = !name.eq_ignore_ascii_case(b"content-transfer-encoding");
            for (index, field) in [
                b"content-type".as_slice(),
                b"content-disposition",
                b"content-transfer-encoding",
                b"content-id",
            ]
            .iter()
            .enumerate()
            {
                if name.eq_ignore_ascii_case(field) {
                    let bit = 1u8 << index;
                    if mime_headers & bit != 0 {
                        return Err(StreamError::Unsupported);
                    }
                    mime_headers |= bit;
                }
            }
        }
    }

    fn preamble(
        &mut self,
        line: &mut Vec<u8>,
        marker: &[u8],
        open: &[u8],
        ancestors: &[&[u8]],
    ) -> Result<(), StreamError> {
        // 允许 preamble，但异常分隔行及缺失结束边界仍交给完整 parser。
        loop {
            self.line(line)?;
            if line.starts_with(marker) {
                return if line == open {
                    Ok(())
                } else {
                    Err(StreamError::Unsupported)
                };
            }
            if contains_marker(line, marker)
                || ancestors.iter().any(|outer| contains_marker(line, outer))
            {
                return Err(StreamError::Unsupported);
            }
        }
    }

    fn part_body(
        &mut self,
        line: &mut Vec<u8>,
        marker: &[u8],
        ancestors: &[&[u8]],
        encoding: Encoding,
        mut consume_base64: impl FnMut(&[u8]) -> Result<(), StreamError>,
    ) -> Result<(), StreamError> {
        let mut soft_break = false;
        loop {
            self.line(line)?;
            if line.starts_with(marker) {
                return if soft_break {
                    Err(StreamError::Unsupported)
                } else {
                    Ok(())
                };
            }
            if ancestors.iter().any(|outer| {
                if encoding == Encoding::Base64 {
                    line.starts_with(outer)
                } else {
                    contains_marker(line, outer)
                }
            }) {
                return Err(StreamError::Unsupported);
            }
            if encoding == Encoding::Base64 {
                consume_base64(line)?;
            } else if contains_marker(line, marker) {
                return Err(StreamError::Unsupported);
            }
            soft_break = encoding == Encoding::QuotedPrintable
                && line[..line.len() - 2].trim_ascii_end().ends_with(b"=");
        }
    }

    fn finish(mut self) -> Result<(), StreamError> {
        let mut buffer = vec![0; BLOCK];
        loop {
            let count = self.reader.read(&mut buffer)?;
            if count == 0 {
                return (self.check)();
            }
            self.advance(count)?;
        }
    }
}

fn transfer_encoding(headers: &[u8]) -> Option<&[u8]> {
    headers.split(|byte| *byte == b'\n').find_map(|line| {
        let (name, value) = header_pair(line)?;
        name.eq_ignore_ascii_case(b"content-transfer-encoding")
            .then_some(value.trim_ascii())
    })
}

fn multipart_marker(
    part: &mail_parser::Message<'_>,
    headers: &[u8],
    subtype: &str,
) -> Result<Vec<u8>, StreamError> {
    let content_type = part.content_type().ok_or(StreamError::Unsupported)?;
    if !content_type.ctype().eq_ignore_ascii_case("multipart")
        || !content_type
            .subtype()
            .is_some_and(|value| value.eq_ignore_ascii_case(subtype))
        || transfer_encoding(headers).is_some()
    {
        return Err(StreamError::Unsupported);
    }
    let boundary = content_type
        .attribute("boundary")
        .ok_or(StreamError::Unsupported)?;
    if boundary.is_empty()
        || boundary.len() > 70
        || !boundary
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"'()+_,-./:=?".contains(&byte))
    {
        return Err(StreamError::Unsupported);
    }
    Ok(format!("--{boundary}").into_bytes())
}

fn header_pair(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let offset = line.iter().position(|byte| *byte == b':')?;
    Some((&line[..offset], &line[offset + 1..]))
}

fn contains_marker(line: &[u8], marker: &[u8]) -> bool {
    line.windows(marker.len()).any(|window| window == marker)
}

struct Decoder {
    input: Vec<u8>,
    output: Vec<u8>,
    decoded: usize,
    padded: bool,
}

impl Decoder {
    fn new() -> Self {
        Self {
            input: Vec::with_capacity(BLOCK),
            output: vec![0; BLOCK],
            decoded: 0,
            padded: false,
        }
    }

    fn push(
        &mut self,
        line: &[u8],
        writer: &mut dyn Write,
        limit: usize,
    ) -> Result<(), StreamError> {
        for &byte in &line[..line.len() - 2] {
            if matches!(byte, b' ' | b'\t') {
                continue;
            }
            if self.padded {
                return Err(StreamError::Malformed);
            }
            self.input.push(byte);
            if self.input.len() == BLOCK {
                self.flush(writer, limit)?;
            }
        }
        Ok(())
    }

    fn flush(&mut self, writer: &mut dyn Write, limit: usize) -> Result<(), StreamError> {
        if self.input.is_empty() {
            return Ok(());
        }
        let length = STANDARD
            .decode_slice(&self.input, &mut self.output)
            .map_err(|_| StreamError::Malformed)?;
        if length > limit.saturating_sub(self.decoded) {
            return Err(StreamError::AttachmentLimit);
        }
        writer.write_all(&self.output[..length])?;
        self.decoded += length;
        self.padded = self.input.ends_with(b"=");
        self.input.clear();
        Ok(())
    }

    fn reset(&mut self) {
        self.decoded = 0;
        self.padded = false;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaf {
    Text,
    InlineImage,
    Attachment,
}

/// 检查正文及二进制附件的头部约束。
fn validate_part_headers(
    part: &mail_parser::Message<'_>,
    headers: &[u8],
    leaf: Leaf,
) -> Result<Encoding, StreamError> {
    let content = part.content_type().ok_or(StreamError::Unsupported)?;
    let transfer = transfer_encoding(headers);
    let base64 = transfer.is_some_and(|value| value.eq_ignore_ascii_case(b"base64"));
    let quoted_printable =
        transfer.is_some_and(|value| value.eq_ignore_ascii_case(b"quoted-printable"));
    let disposition = part.content_disposition();
    let valid = match leaf {
        Leaf::Text => {
            content.ctype().eq_ignore_ascii_case("text")
                && content
                    .subtype()
                    .is_some_and(|value| matches!(value, "plain" | "html"))
                && disposition.is_none()
                && transfer.is_none_or(|value| {
                    [b"7bit".as_slice(), b"8bit", b"base64", b"quoted-printable"]
                        .iter()
                        .any(|allowed| value.eq_ignore_ascii_case(allowed))
                })
        }
        Leaf::InlineImage => {
            content.ctype().eq_ignore_ascii_case("image")
                && disposition.is_none_or(mail_parser::ContentType::is_inline)
                && base64
        }
        Leaf::Attachment => {
            ["application", "image", "audio", "video"]
                .iter()
                .any(|kind| content.ctype().eq_ignore_ascii_case(kind))
                && disposition.is_some_and(mail_parser::ContentType::is_attachment)
                && base64
        }
    };
    if !valid {
        return Err(StreamError::Unsupported);
    }
    Ok(if base64 {
        Encoding::Base64
    } else if quoted_printable {
        Encoding::QuotedPrintable
    } else {
        Encoding::Literal
    })
}

fn append_skeleton_headers(
    skeleton: &mut Vec<u8>,
    open: &[u8],
    headers: &[u8],
) -> Result<(), StreamError> {
    if skeleton.len() + open.len() + headers.len() + 80 > HEADER_LIMIT {
        return Err(StreamError::Unsupported);
    }
    skeleton.extend_from_slice(open);
    skeleton.extend_from_slice(headers);
    Ok(())
}

fn append_marker_body(skeleton: &mut Vec<u8>, encoding: Encoding, marker: &[u8]) {
    if encoding == Encoding::Base64 {
        skeleton.extend_from_slice(STANDARD.encode(marker).as_bytes());
    } else {
        skeleton.extend_from_slice(marker);
    }
    skeleton.extend_from_slice(b"\r\n");
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Multipart {
    Mixed,
    Alternative,
    Related,
}

impl Multipart {
    fn subtype(self) -> &'static str {
        match self {
            Self::Mixed => "mixed",
            Self::Alternative => "alternative",
            Self::Related => "related",
        }
    }
}

fn normalized_cid(value: &str) -> Option<&str> {
    let value = value.trim();
    let value = value
        .strip_prefix('<')
        .and_then(|inner| inner.strip_suffix('>'))
        .unwrap_or(value);
    (!value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'<' | b'>')))
    .then_some(value)
}

struct Related<'a> {
    start: Option<&'a str>,
    cids: HashSet<String>,
}

impl Related<'_> {
    fn leaf(&mut self, child: &mail_parser::Message<'_>, first: bool) -> Result<Leaf, StreamError> {
        let cid = child
            .content_id()
            .map(|id| normalized_cid(id).ok_or(StreamError::Unsupported))
            .transpose()?;
        if let Some(cid) = cid
            && !self.cids.insert(cid.to_owned())
        {
            return Err(StreamError::Unsupported);
        }
        if first {
            if !child.is_content_type("text", "html")
                || self.start.is_some_and(|start| cid != Some(start))
            {
                return Err(StreamError::Unsupported);
            }
            Ok(Leaf::Text)
        } else if cid.is_some() {
            Ok(Leaf::InlineImage)
        } else {
            Err(StreamError::Unsupported)
        }
    }
}

struct MimeScanner<'a, R, F> {
    source: Scanner<R, F>,
    parser: MessageParser,
    line: Vec<u8>,
    skeleton: Vec<u8>,
    decoder: Decoder,
    output: &'a mut dyn Write,
    index: usize,
    filename: &'a str,
    limit: usize,
    attachments: usize,
}

impl<R: BufRead, F: FnMut() -> Result<(), StreamError>> MimeScanner<'_, R, F> {
    fn container(
        &mut self,
        part: &mail_parser::Message<'_>,
        headers: &[u8],
        container: Multipart,
        ancestors: &[&[u8]],
    ) -> Result<(), StreamError> {
        if container != Multipart::Mixed
            && (part.content_disposition().is_some() || part.content_id().is_some())
        {
            return Err(StreamError::Unsupported);
        }
        let marker = multipart_marker(part, headers, container.subtype())?;
        if ancestors
            .iter()
            .any(|outer| contains_marker(&marker, outer) || contains_marker(outer, &marker))
        {
            return Err(StreamError::Unsupported);
        }
        let open = [marker.as_slice(), b"\r\n"].concat();
        let close = [marker.as_slice(), b"--\r\n"].concat();
        self.source
            .preamble(&mut self.line, &marker, &open, ancestors)?;
        let mut boundaries = vec![marker.as_slice()];
        boundaries.extend_from_slice(ancestors);

        let mut related = if container == Multipart::Related {
            let content = part.content_type().ok_or(StreamError::Unsupported)?;
            if !content
                .attribute("type")
                .is_some_and(|value| value.eq_ignore_ascii_case("text/html"))
            {
                return Err(StreamError::Unsupported);
            }
            let start = content
                .attribute("start")
                .map(|start| normalized_cid(start).ok_or(StreamError::Unsupported))
                .transpose()?;
            Some(Related {
                start,
                cids: HashSet::new(),
            })
        } else {
            None
        };
        for index in 0..PART_LIMIT {
            let headers = self.source.headers(&mut self.line, &boundaries)?;
            let child = self
                .parser
                .parse_headers(&headers)
                .ok_or(StreamError::Unsupported)?;
            append_skeleton_headers(&mut self.skeleton, &open, &headers)?;

            if let Some(related) = related.as_mut() {
                let leaf = related.leaf(&child, index == 0)?;
                self.leaf(&child, &headers, leaf, &boundaries)?;
            } else if container == Multipart::Mixed && index != 0 {
                self.leaf(&child, &headers, Leaf::Attachment, &boundaries)?;
            } else {
                self.body(&child, &headers, container, &boundaries)?;
            }

            if self.line == close {
                if self.skeleton.len() + close.len() > HEADER_LIMIT {
                    return Err(StreamError::Unsupported);
                }
                self.skeleton.extend_from_slice(&close);
                if let Some((parent, outer)) = ancestors.split_first() {
                    // 定位父级分隔符，同时排除更外层或已关闭容器的异常分隔符。
                    boundaries.truncate(1);
                    boundaries.extend_from_slice(outer);
                    return self.source.part_body(
                        &mut self.line,
                        parent,
                        &boundaries,
                        Encoding::Literal,
                        |_| Ok(()),
                    );
                }
                return Ok(());
            }
            if self.line != open {
                return Err(StreamError::Unsupported);
            }
        }
        Err(StreamError::Unsupported)
    }

    fn body(
        &mut self,
        part: &mail_parser::Message<'_>,
        headers: &[u8],
        parent: Multipart,
        boundaries: &[&[u8]],
    ) -> Result<(), StreamError> {
        let nested = if part.is_content_type("multipart", "related") {
            Multipart::Related
        } else if parent == Multipart::Mixed && part.is_content_type("multipart", "alternative") {
            Multipart::Alternative
        } else {
            return self.leaf(part, headers, Leaf::Text, boundaries);
        };
        self.container(part, headers, nested, boundaries)
            .map_err(|error| match error {
                StreamError::Malformed => StreamError::Unsupported,
                other => other,
            })
    }

    fn leaf(
        &mut self,
        part: &mail_parser::Message<'_>,
        headers: &[u8],
        leaf: Leaf,
        boundaries: &[&[u8]],
    ) -> Result<(), StreamError> {
        let encoding = validate_part_headers(part, headers, leaf)?;
        let target = if leaf == Leaf::Text {
            append_marker_body(&mut self.skeleton, encoding, b"body");
            false
        } else {
            let ordinal = self.attachments;
            self.attachments += 1;
            append_marker_body(&mut self.skeleton, encoding, ordinal.to_string().as_bytes());
            if ordinal == self.index
                && part.attachment_name().unwrap_or("attachment") != self.filename
            {
                return Err(StreamError::Unsupported);
            }
            ordinal == self.index
        };
        let mut sink = io::sink();
        let writer = if target { &mut *self.output } else { &mut sink };
        let limit = if target { self.limit } else { usize::MAX };
        let (marker, ancestors) = boundaries.split_first().ok_or(StreamError::Unsupported)?;
        self.source
            .part_body(&mut self.line, marker, ancestors, encoding, |line| {
                self.decoder.push(line, writer, limit)
            })?;
        if encoding == Encoding::Base64 {
            self.decoder.flush(writer, limit)?;
            self.decoder.reset();
        }
        Ok(())
    }

    fn verify(&self) -> Result<(), StreamError> {
        let message = self
            .parser
            .parse(&self.skeleton)
            .ok_or(StreamError::Unsupported)?;
        if self.index >= self.attachments || message.attachments().count() != self.attachments {
            return Err(StreamError::Unsupported);
        }
        for (index, part) in message.attachments().enumerate() {
            if !matches!(part.body, PartType::Binary(_) | PartType::InlineBinary(_))
                || part.contents() != index.to_string().as_bytes()
                || (index == self.index
                    && part.attachment_name().unwrap_or("attachment") != self.filename)
            {
                return Err(StreamError::Unsupported);
            }
        }
        Ok(())
    }
}

/// 以原始 MIME 头和唯一负载标记验证附件身份，兼容已识别的内联图片布局。
pub(super) fn copy_verified_attachment(
    reader: impl BufRead,
    output: &mut dyn Write,
    index: usize,
    filename: &str,
    limit: usize,
    check: impl FnMut() -> Result<(), StreamError>,
) -> Result<(), StreamError> {
    let mut source = Scanner {
        reader,
        check,
        scanned: 0,
        next_check: 0,
    };
    let mut line = Vec::new();
    let headers = source.headers(&mut line, &[])?;
    let parser = MessageParser::default();
    let root = parser
        .parse_headers(&headers)
        .ok_or(StreamError::Unsupported)?;
    let mut scan = MimeScanner {
        source,
        parser,
        line,
        skeleton: headers.clone(),
        decoder: Decoder::new(),
        output,
        index,
        filename,
        limit,
        attachments: 0,
    };
    scan.container(&root, &headers, Multipart::Mixed, &[])?;
    scan.verify()?;
    scan.source.finish()
}
#[cfg(test)]
mod tests {
    use super::*;

    fn message(attachments: &[(&str, &str)]) -> Vec<u8> {
        let mut raw = b"MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nBody\r\n".to_vec();
        for (filename, base64) in attachments {
            write!(raw, "--b\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{filename}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{base64}\r\n").unwrap();
        }
        raw.extend_from_slice(b"--b--\r\n");
        raw
    }

    #[test]
    fn duplicate_names_use_parser_attachment_order() {
        let raw = message(&[("same.bin", "YQ=="), ("same.bin", "YgBj\r\nZA==")]);
        let expected = MessageParser::default()
            .parse(&raw)
            .unwrap()
            .attachments()
            .nth(1)
            .unwrap()
            .contents()
            .to_vec();
        let mut out = Vec::new();
        copy_verified_attachment(raw.as_slice(), &mut out, 1, "same.bin", 40, || Ok(())).unwrap();
        assert_eq!(out, expected);
        assert_eq!(out, b"b\0cd");
    }

    fn related_message(alternative: bool) -> String {
        let mut raw = String::from(
            "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=mix\r\n\r\n--mix\r\n",
        );
        if alternative {
            raw.push_str("Content-Type: multipart/alternative; boundary=alt\r\n\r\n--alt\r\nContent-Type: text/plain\r\n\r\nplain\r\n--alt\r\n");
        }
        raw.push_str(concat!(
            "Content-Type: multipart/related; boundary=rel; type=\"text/html\"; start=\"<root>\"\r\n\r\n",
            "--rel\r\nContent-Type: text/html\r\nContent-ID: <root>\r\n\r\n<img src=\"cid:one\"><img src=\"cid:two\">\r\n",
            "--rel\r\nContent-Type: image/png; name=same.bin\r\nContent-Disposition: inline; filename=same.bin\r\nContent-ID: <one>\r\nContent-Transfer-Encoding: base64\r\n\r\nYQ==\r\n",
            "--rel\r\nContent-Type: image/png; name=same.bin\r\nContent-ID: <two>\r\nContent-Transfer-Encoding: base64\r\n\r\nYg==\r\n",
            "--rel--\r\n",
        ));
        if alternative {
            raw.push_str("--alt--\r\n");
        }
        for encoded in ["Yw==", "ZA=="] {
            use std::fmt::Write as _;
            write!(raw, "--mix\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=same.bin\r\nContent-Transfer-Encoding: base64\r\n\r\n{encoded}\r\n").unwrap();
        }
        raw.push_str("--mix--\r\n");
        raw
    }

    #[test]
    fn related_images_and_outer_duplicates_share_one_parser_order() {
        for alternative in [false, true] {
            let raw = related_message(alternative);
            let message = MessageParser::default().parse(raw.as_bytes()).unwrap();
            assert_eq!(message.attachments().count(), 4);
            for (index, expected) in [b"a", b"b", b"c", b"d"].into_iter().enumerate() {
                let part = message.attachments().nth(index).unwrap();
                assert_eq!(part.attachment_name(), Some("same.bin"));
                assert_eq!(part.contents(), expected);
                let mut saved = Vec::new();
                copy_verified_attachment(raw.as_bytes(), &mut saved, index, "same.bin", 1, || {
                    Ok(())
                })
                .unwrap();
                assert_eq!(saved, expected);
            }
        }
    }

    #[test]
    fn ambiguous_related_root_cids_and_boundaries_are_not_published() {
        let raw = related_message(true);
        for invalid in [
            raw.replace("type=\"text/html\"", "type=\"text/plain\""),
            raw.replace("start=\"<root>\"", "start=\"<two>\""),
            raw.replace("Content-ID: <two>", "Content-ID: <one>"),
            raw.replace("--rel--\r\n--alt--\r\n", ""),
            raw.replace("--rel--\r\n", "--mix\r\n--rel--\r\n"),
        ] {
            let mut saved = Vec::new();
            assert!(matches!(
                copy_verified_attachment(invalid.as_bytes(), &mut saved, 3, "same.bin", 1, || Ok(
                    ()
                )),
                Err(StreamError::Unsupported)
            ));
            assert!(saved.is_empty());
        }
    }

    #[test]
    fn alternative_body_keeps_duplicate_attachment_order() {
        let flat = message(&[("same.bin", "YQ=="), ("same.bin", "YgBj\r\nZA==")]);
        let start = flat.windows(5).position(|part| part == b"--b\r\n").unwrap() + 5;
        let end = start
            + flat[start..]
                .windows(5)
                .position(|part| part == b"--b\r\n")
                .unwrap();
        let inner = b"Content-Type: multipart/alternative;\r\n boundary=a\r\n\r\n--a\r\nContent-Type: text/plain\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nBody=20text\r\n--a\r\nContent-Type: text/html\r\n\r\n<p>Body text</p>\r\n--a--\r\n";
        let raw = [&flat[..start], inner, &flat[end..]].concat();
        let parsed = MessageParser::default().parse(&raw).unwrap();
        let expected = parsed.attachments().nth(1).unwrap().contents();
        let mut out = Vec::new();
        copy_verified_attachment(raw.as_slice(), &mut out, 1, "same.bin", 40, || Ok(())).unwrap();
        assert_eq!(out, expected);
        assert_eq!(out, b"b\0cd");

        // 内层缺失结束行时，外层边界必须触发有界兼容解析。
        let mut truncated = raw;
        let close = b"--a--\r\n";
        let at = truncated
            .windows(close.len())
            .position(|part| part == close)
            .unwrap();
        truncated.drain(at..at + close.len());
        let mut out = Vec::new();
        assert!(matches!(
            copy_verified_attachment(truncated.as_slice(), &mut out, 1, "same.bin", 40, || Ok(())),
            Err(StreamError::Unsupported)
        ));
        assert!(out.is_empty());
    }

    #[test]
    fn wrong_identity_and_complex_mime_leave_stream_unverified() {
        let raw = message(&[("same.bin", "YQ==")]);
        assert!(matches!(
            copy_verified_attachment(
                raw.as_slice(),
                &mut Vec::new(),
                0,
                "different.bin",
                40,
                || Ok(())
            ),
            Err(StreamError::Unsupported)
        ));
        let nested = b"Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: multipart/alternative; boundary=a\r\n\r\n--a--\r\n--b--\r\n";
        assert!(matches!(
            copy_verified_attachment(nested.as_slice(), &mut Vec::new(), 0, "x", 40, || Ok(())),
            Err(StreamError::Unsupported)
        ));
    }

    #[test]
    fn truncation_and_invalid_base64_are_errors() {
        let mut raw = message(&[("same.bin", "YQ==")]);
        raw.truncate(raw.len() - b"--b--\r\n".len());
        assert!(matches!(
            copy_verified_attachment(
                raw.as_slice(),
                &mut Vec::new(),
                0,
                "same.bin",
                40,
                || Ok(())
            ),
            Err(StreamError::Malformed)
        ));
        let raw = message(&[("same.bin", "YQ=")]);
        assert!(matches!(
            copy_verified_attachment(
                raw.as_slice(),
                &mut Vec::new(),
                0,
                "same.bin",
                40,
                || Ok(())
            ),
            Err(StreamError::Malformed)
        ));
    }

    #[test]
    fn enforces_decoded_quota_and_honors_cancellation() {
        let encoded = "YWFh".repeat(BLOCK / 4);
        let raw = message(&[("large.bin", &encoded)]);
        let mut output = Vec::new();
        assert!(matches!(
            copy_verified_attachment(
                raw.as_slice(),
                &mut output,
                0,
                "large.bin",
                BLOCK / 2,
                || Ok(())
            ),
            Err(StreamError::AttachmentLimit)
        ));
        assert!(output.is_empty());
        let unwrapped = encoded.repeat(48);
        let wrapped = unwrapped
            .as_bytes()
            .chunks(76)
            .map(|row| std::str::from_utf8(row).unwrap())
            .collect::<Vec<_>>()
            .join("\r\n");
        let raw = message(&[("large.bin", &wrapped)]);
        let mut checkpoints = 0;
        let result = copy_verified_attachment(
            raw.as_slice(),
            &mut output,
            0,
            "large.bin",
            usize::MAX,
            || {
                checkpoints += 1;
                if checkpoints >= 2 {
                    Err(StreamError::Cancelled)
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(result, Err(StreamError::Cancelled)));
        assert!(output.len() < unwrapped.len() / 4 * 3);
    }

    #[test]
    fn output_io_failure_propagates_before_publication() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::from(io::ErrorKind::StorageFull))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let raw = message(&[("same.bin", "YQ==")]);
        assert!(matches!(
            copy_verified_attachment(raw.as_slice(), &mut Full, 0, "same.bin", 40, || Ok(())),
            Err(StreamError::Io(error)) if error.kind() == io::ErrorKind::StorageFull
        ));
    }

    #[test]
    fn raw_scan_budget_has_a_separate_error() {
        let mut scanner = Scanner {
            reader: &b""[..],
            check: || Ok(()),
            scanned: SCAN_LIMIT - 1,
            next_check: SCAN_LIMIT + 1,
        };
        scanner.advance(1).unwrap();
        assert!(matches!(scanner.advance(1), Err(StreamError::ScanLimit)));
    }
}
