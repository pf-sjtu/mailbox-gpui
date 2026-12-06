//! 从原始 MIME 部件恢复未声明或误标的文本字符集。
use mail_parser::{
    Encoding, Message, MimeHeaders, PartType,
    decoders::{
        base64::base64_decode, charsets::map::charset_decoder,
        quoted_printable::quoted_printable_decode,
    },
};
use std::borrow::Cow;

pub(super) fn repair_text_parts(message: &mut Message<'_>) {
    for part in &mut message.parts {
        let (html, text) = match &part.body {
            PartType::Html(text) => (true, text),
            PartType::Text(text) => (false, text),
            _ => continue,
        };
        let declared = part.content_type().and_then(|ct| ct.attribute("charset"));
        let legacy_declared = declared.is_some_and(|label| {
            !["utf-8", "utf8", "ascii", "us-ascii"]
                .iter()
                .any(|value| label.eq_ignore_ascii_case(value))
                && charset_decoder(label.as_bytes()).is_some()
        });
        // 单字节编码可能读完误标的中文而不产生替换字符。
        let html_mismatch = html && legacy_declared && {
            let opening =
                text[..text.floor_char_boundary(text.len().min(8192))].to_ascii_lowercase();
            html_charset(&opening).is_some_and(|label| {
                charset_decoder(label.as_bytes()).is_some()
                    && declared.is_some_and(|declared| !declared.eq_ignore_ascii_case(label))
            })
        };
        if !html_mismatch
            && !text.contains('\u{fffd}')
            && !text.chars().any(|ch| matches!(ch, '\u{0080}'..='\u{009f}'))
        {
            continue;
        }
        if legacy_declared && !html_mismatch {
            continue;
        }
        let Some(raw) = message
            .raw_message
            .get(part.offset_body as usize..part.offset_end as usize)
        else {
            continue;
        };
        let bytes = match part.encoding {
            Encoding::Base64 => base64_decode(raw).map(Cow::Owned),
            Encoding::QuotedPrintable => quoted_printable_decode(raw).map(Cow::Owned),
            Encoding::None => Some(Cow::Borrowed(raw)),
        };
        if let Some(bytes) = bytes
            && let Some(decoded) = decode_undeclared(&bytes, html)
        {
            part.body = if html {
                PartType::Html(Cow::Owned(decoded))
            } else {
                PartType::Text(Cow::Owned(decoded))
            };
        }
    }
}

pub(super) fn decode_bare_html(raw: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(raw) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => {
            decode_undeclared(raw, true).map_or_else(|| String::from_utf8_lossy(raw), Cow::Owned)
        }
    }
}

fn decode_undeclared(bytes: &[u8], html: bool) -> Option<String> {
    // SOAP Body 转存为 UTF-8 后仍可能保留较早的 HTML meta。
    if let Ok(text) = std::str::from_utf8(bytes) {
        return (!text.contains('\u{fffd}')).then(|| text.to_owned());
    }
    if html {
        let header = String::from_utf8_lossy(&bytes[..bytes.len().min(8192)]).to_ascii_lowercase();
        if let Some(decoder) =
            html_charset(&header).and_then(|label| charset_decoder(label.as_bytes()))
        {
            let text = decoder(bytes);
            if !text.contains('\u{fffd}') {
                return Some(text);
            }
        }
    }
    let text = charset_decoder(b"gb18030")?(bytes);
    let is_han = |ch: char| matches!(ch, '\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{323af}');
    let adjacent_han = text
        .chars()
        .zip(text.chars().skip(1))
        .any(|(left, right)| is_han(left) && is_han(right));
    (!text.contains('\u{fffd}') && adjacent_han).then_some(text)
}

fn html_charset(mut header: &str) -> Option<&str> {
    while let Some((_, tag)) = header.split_once('<') {
        if let Some(comment) = tag.strip_prefix("!--") {
            header = comment.split_once("-->")?.1;
            continue;
        }
        let end = tag_end(tag)?;
        let (mark, rest) = tag.split_at(end);
        header = &rest[1..];
        let mut attrs = mark.splitn(2, |ch: char| ch.is_ascii_whitespace() || ch == '/');
        match attrs.next()? {
            "body" => break,
            name @ ("script" | "style" | "title" | "textarea") => {
                header = header.split_once(&format!("</{name}"))?.1;
            }
            "meta" => {
                if let Some(label) = meta_charset(attrs.next().unwrap_or_default()) {
                    return Some(label);
                }
            }
            _ => {}
        }
    }
    None
}

fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (index, ch) in tag.char_indices() {
        match quote {
            Some(delimiter) if delimiter == ch => quote = None,
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch == '>' => return Some(index),
            _ => {}
        }
    }
    None
}

fn meta_charset(mut attrs: &str) -> Option<&str> {
    let mut content = None;
    let mut content_type = false;
    loop {
        attrs = attrs.trim_ascii_start();
        if attrs.is_empty() || attrs == "/" {
            break;
        }
        let end = attrs
            .find(|ch: char| ch.is_ascii_whitespace() || ch == '=')
            .unwrap_or(attrs.len());
        let (name, tail) = attrs.split_at(end);
        attrs = tail.trim_ascii_start();
        let Some(value) = attrs.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_ascii_start();
        let (value, tail) = if let Some(delimiter @ (b'\'' | b'"')) = value.as_bytes().first() {
            value[1..].split_once(char::from(*delimiter))?
        } else {
            let end = value
                .find(|ch: char| ch.is_ascii_whitespace() || ch == '/')
                .unwrap_or(value.len());
            value.split_at(end)
        };
        attrs = tail;
        match name {
            "charset" => return Some(value.trim_ascii()),
            "http-equiv" => content_type = value.trim_ascii() == "content-type",
            "content" => content = Some(value),
            _ => {}
        }
    }
    if !content_type {
        return None;
    }
    content?.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        (name.trim_ascii() == "charset").then(|| value.trim_ascii().trim_matches(['\'', '"']))
    })
}
