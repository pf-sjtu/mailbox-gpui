//! 链接、图像和浏览器预览共用的输入约束。

use ammonia::{Builder, UrlRelative};
use gpui_kit::ImageFormat;
use std::{borrow::Cow, collections::HashSet, sync::Arc};
use url::Url;

use super::{DataImage, ImageSource, Link, Mailto};

pub(super) const MAX_MARKUP: usize = 1024 * 1024;
pub(super) const MAX_IMAGE_BYTES: usize = 256 * 1024;
const MAX_INLINE_IMAGE_BYTES: usize = 512 * 1024;
const MAX_PIXELS: u32 = 4_194_304;
// 保留邮件常见的旧式容器，供原生解析器判断分段和可见性。
const NATIVE_MAIL_TAGS: [&str; 10] = [
    "address", "article", "aside", "center", "font", "footer", "header", "main", "section", "small",
];

pub(super) fn bounded(markup: &str) -> &str {
    &markup[..markup.floor_char_boundary(MAX_MARKUP.min(markup.len()))]
}

pub(super) fn sanitize(markup: &str, preview: bool) -> String {
    let mut clean = Builder::default();
    clean
        .tags(
            [
                "a",
                "b",
                "blockquote",
                "br",
                "caption",
                "code",
                "dd",
                "del",
                "div",
                "dl",
                "dt",
                "em",
                "h1",
                "h2",
                "h3",
                "h4",
                "h5",
                "h6",
                "hr",
                "i",
                "img",
                "li",
                "ol",
                "p",
                "pre",
                "s",
                "span",
                "strike",
                "strong",
                "table",
                "tbody",
                "td",
                "tfoot",
                "th",
                "thead",
                "tr",
                "u",
                "ul",
            ]
            .into_iter()
            .collect(),
        )
        .clean_content_tags(
            [
                "script", "style", "iframe", "form", "object", "embed", "base", "meta", "template",
                "noscript", "svg", "math",
            ]
            .into_iter()
            .collect(),
        )
        .tag_attributes(
            [
                ("a", ["href", "name"].into_iter().collect()),
                ("img", ["src", "alt"].into_iter().collect()),
                ("ol", ["start"].into_iter().collect()),
                ("td", ["colspan", "rowspan"].into_iter().collect()),
                ("th", ["colspan", "rowspan"].into_iter().collect()),
                ("blockquote", ["type"].into_iter().collect()),
            ]
            .into_iter()
            .collect(),
        )
        .generic_attributes(if preview {
            ["id"].into_iter().collect()
        } else {
            ["class", "hidden", "id", "role", "style"]
                .into_iter()
                .collect()
        })
        .url_schemes(if preview {
            HashSet::from(["data"])
        } else {
            HashSet::from(["http", "https", "cid", "data", "mailto"])
        })
        .url_relative(UrlRelative::PassThrough)
        .link_rel(None)
        .attribute_filter(move |tag, attr, value| {
            let keep = match (tag, attr) {
                ("a", "href") if preview => value.starts_with('#') && value.len() <= 2048,
                ("img", "src") if preview => data_image(value).is_some(),
                ("a", "href") => value.len() <= 8192,
                ("img", "src") => value.len() <= MAX_MARKUP,
                (_, "style" | "hidden") => !preview,
                (_, "colspan" | "rowspan") if preview => {
                    value.parse::<u8>().is_ok_and(|n| (1..=12).contains(&n))
                }
                _ => value.len() <= 2048,
            };
            keep.then_some(Cow::Borrowed(value))
        });
    if !preview {
        clean.add_tags(NATIVE_MAIL_TAGS);
    }
    clean.clean(bounded(markup)).to_string()
}

pub(super) fn link(value: &str) -> Option<Link> {
    if let Some(id) = value.strip_prefix('#') {
        return (!id.is_empty()).then(|| Link::Anchor(decode(id)));
    }
    let url = Url::parse(value).ok()?;
    match url.scheme() {
        "http" | "https" => external(url).map(Link::External),
        "mailto" => Some(Link::Mailto(mailto(&url))),
        _ => None,
    }
}

fn external(url: Url) -> Option<Url> {
    (url.host_str().is_some() && url.username().is_empty() && url.password().is_none())
        .then_some(url)
}

fn decode(value: &str) -> String {
    // URL path 不使用表单编码。保留字面量加号和等号。
    let query = format!("v={}", value.replace('+', "%2B").replace('&', "%26"));
    url::form_urlencoded::parse(query.as_bytes())
        .next()
        .map_or_else(String::new, |(_, v)| v.into_owned())
}

fn addresses(value: &str) -> impl Iterator<Item = String> + '_ {
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains(char::is_control))
        .map(str::to_owned)
}

fn mailto(url: &Url) -> Mailto {
    let mut mail = Mailto {
        to: addresses(&decode(url.path())).collect(),
        ..Mailto::default()
    };
    for (key, value) in url.query_pairs() {
        match key.to_ascii_lowercase().as_str() {
            "to" => mail.to.extend(addresses(&value)),
            "cc" => mail.cc.extend(addresses(&value)),
            "bcc" => mail.bcc.extend(addresses(&value)),
            "subject" => mail.subject = value.replace(['\r', '\n', '\0'], ""),
            "body" => mail.body = value.replace('\0', ""),
            _ => {}
        }
    }
    mail
}

pub(super) fn remote_url(value: &str) -> Option<Url> {
    let url = if value.starts_with("//") {
        Url::parse(&format!("https:{value}")).ok()?
    } else {
        Url::parse(value).ok()?
    };
    matches!(url.scheme(), "http" | "https")
        .then_some(url)
        .and_then(external)
}

pub(super) fn image(value: &str) -> ImageSource {
    if let Some(remote) = remote_url(value) {
        return ImageSource::Remote(remote);
    }
    let Ok(url) = Url::parse(value) else {
        return ImageSource::Unavailable;
    };
    match url.scheme() {
        "cid" => {
            let id = decode(url.path());
            if !id.is_empty() && id.len() <= 512 && !id.contains(char::is_control) {
                return ImageSource::Cid(id);
            }
            ImageSource::Unavailable
        }
        "data" => data_image(value).map_or(ImageSource::Unavailable, ImageSource::DataUri),
        _ => ImageSource::Unavailable,
    }
}

fn data_image(value: &str) -> Option<DataImage> {
    let (head, encoded) = value.split_once(',')?;
    if encoded.len() > MAX_INLINE_IMAGE_BYTES.div_ceil(3) * 4 {
        return None;
    }
    let mime = match head.to_ascii_lowercase().as_str() {
        "data:image/png;base64" => "image/png",
        "data:image/jpeg;base64" => "image/jpeg",
        _ => return None,
    };
    raster_image(mime, decode_base64(encoded)?, MAX_INLINE_IMAGE_BYTES)
}

pub(super) fn raster_image(mime: &str, bytes: Vec<u8>, limit: usize) -> Option<DataImage> {
    if bytes.len() > limit {
        return None;
    }
    let (format, dimensions) = match mime {
        "image/png" => (
            ImageFormat::Png,
            png_size as fn(&[u8]) -> Option<(u32, u32)>,
        ),
        "image/jpeg" => (
            ImageFormat::Jpeg,
            jpeg_size as fn(&[u8]) -> Option<(u32, u32)>,
        ),
        _ => return None,
    };
    let (width, height) = dimensions(&bytes)?;
    if width == 0
        || height == 0
        || width > 4096
        || height > 4096
        || width.checked_mul(height)? > MAX_PIXELS
    {
        return None;
    }
    Some(DataImage {
        format,
        bytes: Arc::from(bytes),
        width: width.try_into().ok()?,
        height: height.try_into().ok()?,
    })
}

fn decode_base64(encoded: &str) -> Option<Vec<u8>> {
    let groups = encoded.as_bytes().chunks_exact(4);
    if !groups.remainder().is_empty() {
        return None;
    }
    let mut bytes = Vec::with_capacity(groups.len() * 3);
    let last = groups.len().saturating_sub(1);
    for (index, group) in groups.enumerate() {
        let a = sextet(group[0])?;
        let b = sextet(group[1])?;
        bytes.push(a << 2 | b >> 4);
        match (group[2], group[3]) {
            (b'=', b'=') if index == last && b.trailing_zeros() >= 4 => {}
            (c, b'=') if index == last => {
                let c = sextet(c)?;
                if c & 3 != 0 {
                    return None;
                }
                bytes.push(b << 4 | c >> 2);
            }
            (c, d) => {
                let c = sextet(c)?;
                bytes.push(b << 4 | c >> 2);
                bytes.push(c << 6 | sextet(d)?);
            }
        }
    }
    Some(bytes)
}

fn sextet(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR") {
        return None;
    }
    Some((
        u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?),
        u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?),
    ))
}

fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut rest = bytes.strip_prefix(&[0xff, 0xd8])?;
    while let Some(marker) = rest.strip_prefix(&[0xff]) {
        let marker = marker
            .iter()
            .position(|b| *b != 0xff)
            .map(|i| &marker[i..])?;
        let (&kind, segment) = marker.split_first()?;
        if matches!(kind, 0xda | 0xd9) {
            return None;
        }
        let size = usize::from(u16::from_be_bytes(segment.get(..2)?.try_into().ok()?));
        if size < 2 {
            return None;
        }
        if matches!(kind, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let head = segment.get(..size)?;
            let height = u16::from_be_bytes(head.get(3..5)?.try_into().ok()?);
            let width = u16::from_be_bytes(head.get(5..7)?.try_into().ok()?);
            return Some((u32::from(width), u32::from(height)));
        }
        rest = segment.get(size..)?;
    }
    None
}
