use super::*;
use async_imap::imap_proto::{BodyContentCommon, BodyParams, ContentEncoding};

const MAX_ATTACHMENTS: usize = 256;
const MAX_DEPTH: usize = 32;

pub(super) fn collect(structure: &BodyStructure<'_>) -> ImapRemoteAttachmentList {
    let mut list = ImapRemoteAttachmentList {
        attachments: Vec::new(),
        requires_full: false,
    };
    visit(structure, &mut Vec::new(), false, &mut list);
    list
}

fn visit(
    structure: &BodyStructure<'_>,
    path: &mut Vec<u32>,
    related: bool,
    list: &mut ImapRemoteAttachmentList,
) {
    if path.len() > MAX_DEPTH || list.attachments.len() >= MAX_ATTACHMENTS {
        list.requires_full = true;
        return;
    }
    match structure {
        BodyStructure::Multipart { common, bodies, .. } => {
            if disposition(common, "inline") {
                return;
            }
            if disposition(common, "attachment") || filename(common).is_some() {
                list.requires_full = true;
                return;
            }
            let related = related || common.ty.subtype.eq_ignore_ascii_case("related");
            for (index, body) in bodies.iter().enumerate() {
                path.push(u32::try_from(index + 1).unwrap_or(u32::MAX));
                visit(body, path, related, list);
                path.pop();
            }
        }
        BodyStructure::Message { common, other, .. } => {
            if !is_inline(common, other.id.is_some(), related) {
                list.requires_full = true;
            }
        }
        BodyStructure::Basic { common, other, .. } | BodyStructure::Text { common, other, .. } => {
            if is_inline(common, other.id.is_some(), related) {
                return;
            }
            let name = filename(common);
            if !disposition(common, "attachment") && name.is_none() {
                return;
            }
            let encoding = match other.transfer_encoding {
                ContentEncoding::SevenBit | ContentEncoding::EightBit => Encoding::Direct,
                ContentEncoding::Base64 => Encoding::Base64,
                ContentEncoding::QuotedPrintable => Encoding::QuotedPrintable,
                ContentEncoding::Binary | ContentEncoding::Other(_) => {
                    list.requires_full = true;
                    return;
                }
            };
            if common.ty.ty.eq_ignore_ascii_case("message") {
                list.requires_full = true;
                return;
            }
            list.attachments.push(ImapRemoteAttachment {
                section: if path.is_empty() {
                    vec![1]
                } else {
                    path.clone()
                },
                filename: name.unwrap_or_else(|| "attachment".to_owned()),
                mime_type: format!("{}/{}", common.ty.ty, common.ty.subtype).to_ascii_lowercase(),
                encoded_size: other.octets,
                encoding,
            });
        }
    }
}

fn is_inline(common: &BodyContentCommon<'_>, has_content_id: bool, related: bool) -> bool {
    disposition(common, "inline")
        || !disposition(common, "attachment") && (has_content_id || related)
}

fn disposition(common: &BodyContentCommon<'_>, expected: &str) -> bool {
    common
        .disposition
        .as_ref()
        .is_some_and(|value| value.ty.eq_ignore_ascii_case(expected))
}

fn filename(common: &BodyContentCommon<'_>) -> Option<String> {
    common
        .disposition
        .as_ref()
        .and_then(|disposition| parameter(&disposition.params, "filename"))
        .or_else(|| parameter(&common.ty.params, "name"))
}

fn parameter(params: &BodyParams<'_>, name: &str) -> Option<String> {
    let params = params.as_ref()?;
    let value = |key: &str| {
        params
            .iter()
            .find(|(key_name, _)| key_name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value.as_ref())
    };
    let extended = format!("{name}*");
    let mut continued = String::new();
    let encoded;
    if let Some(first) = value(&format!("{extended}0*")) {
        continued.push_str(first);
        for index in 1..32 {
            if let Some(section) = value(&format!("{extended}{index}*")) {
                continued.push_str(section);
            } else {
                break;
            }
        }
        encoded = Some(continued.as_str());
    } else {
        encoded = value(&extended);
    }
    let cleaned = encoded
        .and_then(|encoded| {
            let (charset, tail) = encoded.split_once('\'')?;
            let (_, escaped) = tail.split_once('\'')?;
            let bytes = urlencoding::decode_binary(escaped.as_bytes());
            Some(decode_with_charset(charset, &bytes))
        })
        .or_else(|| value(name).map(decode_rfc2047))?;
    (!cleaned.trim().is_empty()).then_some(cleaned)
}
