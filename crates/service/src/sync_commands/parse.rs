// 从 sync_commands.rs 拆出的 helper。
#![allow(clippy::too_many_lines)]
#[allow(clippy::wildcard_imports)]
use super::*;
use mail_parser::Message;
use std::collections::HashMap;

mod charset;
mod cid;

pub(super) fn has_cid_reference(html: Option<&str>) -> bool {
    html.is_some_and(|document| cid::references(document).next().is_some())
}

pub(super) fn parse_rfc822(raw: &[u8]) -> Option<Message<'_>> {
    if raw_starts_with_html(raw) {
        return None;
    }
    let mut message = MessageParser::default().parse(raw)?;
    charset::repair_text_parts(&mut message);
    Some(message)
}

pub(crate) fn raw_starts_with_html(raw: &[u8]) -> bool {
    // 裸 HTML 是历史缓存格式。正常 RFC822 按原始字节判断，避免为二进制附件创建 UTF-8 副本。
    let start = raw.trim_ascii_start();
    match start.first() {
        Some(b'<') => true,
        Some(byte) if !byte.is_ascii() => {
            String::from_utf8_lossy(start).trim_start().starts_with('<')
        }
        _ => false,
    }
}

/// AI 只取正文文本，避免生成 HTML、附件 DTO 与 CID 的 Base64 副本。
pub(crate) fn parse_plain_message(raw: &[u8]) -> String {
    if raw_starts_with_html(raw) {
        return strip_html_to_text(&charset::decode_bare_html(raw));
    }
    let text = match parse_rfc822(raw) {
        Some(message) => body_text(&message),
        None => String::from_utf8_lossy(raw).into_owned(),
    };
    if looks_like_html(&text) {
        strip_html_to_text(&text)
    } else {
        text
    }
}

pub(super) fn render_message(
    raw: &[u8],
    parsed: Option<&Message<'_>>,
) -> (String, Option<String>, Vec<MailAttachmentDto>, bool) {
    let Some(message) = parsed else {
        let raw_text = charset::decode_bare_html(raw).into_owned();
        return if raw_text.trim_start().starts_with('<') {
            (
                strip_html_to_text(&raw_text),
                Some(raw_text),
                Vec::new(),
                false,
            )
        } else {
            (raw_text, None, Vec::new(), false)
        };
    };
    let text = body_text(message);
    let mut html = message.body_html(0).map(Cow::into_owned);
    let html_synthesized = html.is_some()
        && message
            .html_part(0)
            .is_some_and(|part| matches!(&part.body, mail_parser::PartType::Text(_)));

    let mut attachments = Vec::new();
    // cid -> data URI,用于把内联图片嵌入 HTML。
    let mut inline_images = HashMap::new();
    let cid_references: Vec<_> = html
        .as_deref()
        .into_iter()
        .flat_map(cid::references)
        .collect();
    for (attachment_index, part) in message.attachments().enumerate() {
        let bytes = part.contents();
        let mime = part.content_type().map_or_else(
            || "application/octet-stream".to_owned(),
            |ct| match ct.subtype() {
                Some(sub) => format!("{}/{sub}", ct.ctype()),
                None => ct.ctype().to_owned(),
            },
        );
        let content_id = part
            .content_id()
            .map(|cid| cid.trim().trim_matches(['<', '>']).to_owned());
        let is_inline = content_id.is_some()
            || part
                .content_disposition()
                .is_some_and(mail_parser::ContentType::is_inline);
        let filename = part
            .attachment_name()
            .map_or_else(|| "attachment".to_owned(), str::to_owned);

        if is_inline && mime.starts_with("image/") {
            // 只为正文实际引用的图片生成内嵌数据，附件元数据仍可用于保存原件。
            let inline_image_key = if let Some(cid) = &content_id
                && cid_references.iter().any(|(_, id)| id == cid.as_bytes())
            {
                inline_images.insert(
                    cid.clone(),
                    format!("data:{mime};base64,{}", BASE64.encode(bytes)),
                );
                Some(MailAttachmentDto::image_key(bytes))
            } else {
                None
            };
            attachments.push(MailAttachmentDto {
                attachment_index,
                filename,
                mime_type: mime,
                size: bytes.len() as u64,
                is_inline: true,
                content_id,
                inline_image_key,
                content_base64: String::new(),
            });
            continue;
        }

        // 普通附件按需 IPC 下载；读正文不复制所有附件的 base64。
        let content_base64 = String::new();
        attachments.push(MailAttachmentDto {
            attachment_index,
            filename,
            mime_type: mime,
            size: bytes.len() as u64,
            is_inline,
            content_id,
            inline_image_key: None,
            content_base64,
        });
    }

    if !inline_images.is_empty()
        && let Some(document) = html.as_mut()
    {
        *document = cid::resolve(document, cid_references, &inline_images);
    }

    let mut text = if text.is_empty() && html.is_none() {
        String::from_utf8_lossy(raw).into_owned()
    } else {
        text
    };
    // 兜底:历史缓存 blob 只存了解码后的裸 HTML 片段(无 MIME 头),
    // mail-parser 会把它整体当 text/plain → html=None,前端只能显示源码。
    // 此时把内容移到 html 走净化渲染,text 退化为去标签摘要(供回复引用)。
    if html.is_none() && looks_like_html(&text) {
        html = Some(text.clone());
        text = strip_html_to_text(&text);
    }
    (text, html, attachments, html_synthesized)
}

fn body_text(message: &Message<'_>) -> String {
    let text = message.body_text(0).unwrap_or_default();
    if text.contains('\u{fffd}')
        && let Some(part) = message.html_part(0)
        && let mail_parser::PartType::Html(html) = &part.body
        && !html.contains('\u{fffd}')
    {
        return mail_parser::decoders::html::html_to_text(html);
    }
    text.into_owned()
}

/// 粗判一段文本是否实为 HTML 标记(而非普通正文里偶含尖括号)。
pub(crate) fn looks_like_html(value: &str) -> bool {
    let trimmed = value.trim_start();
    if !trimmed.starts_with('<') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.contains("</")
        || lower.contains("<br")
        || lower.contains("<p")
        || lower.contains("<div")
        || lower.contains("<html")
}

/// 轻量去标签:供回复引用/摘要使用,不追求完整 HTML 语义。
pub(crate) fn strip_html_to_text(html: &str) -> String {
    let mut output = String::with_capacity(html.len() / 2);
    let mut in_tag = false;
    let mut chars = html.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '<' => {
                in_tag = true;
                // 块级/换行标签转换行,保持基本段落形态。
                let rest: String = chars
                    .clone()
                    .take(4)
                    .collect::<String>()
                    .to_ascii_lowercase();
                if rest.starts_with("br") || rest.starts_with("/p") || rest.starts_with("/div") {
                    output.push('\n');
                }
            }
            '>' => in_tag = false,
            _ if !in_tag => output.push(character),
            _ => {}
        }
    }
    // 常见实体最小集解码。
    let output = output
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    // 折叠多余空行。
    let mut result = String::with_capacity(output.len());
    let mut blank_run = 0;
    for line in output.lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run > 1 {
                continue;
            }
        } else {
            blank_run = 0;
        }
        result.push_str(line.trim_end());
        result.push('\n');
    }
    result.trim().to_owned()
}

/// 从已解析邮件提取 `Message-ID`、`In-Reply-To` 与 `References` 头。
pub(super) fn threading_headers(
    message: &Message<'_>,
) -> (Option<String>, Option<String>, Option<String>) {
    let rfc_message_id = message
        .message_id()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("<{}>", s.trim_matches(['<', '>'])));
    let in_reply_to = message
        .in_reply_to()
        .as_text_list()
        .and_then(|list| list.first())
        .map(std::convert::AsRef::as_ref)
        .or_else(|| message.in_reply_to().as_text())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("<{}>", s.trim_matches(['<', '>'])));
    let references = message.references().as_text_list().map(|list| {
        list.iter()
            .map(|s| format!("<{}>", s.trim().trim_matches(['<', '>'])))
            .collect::<Vec<_>>()
            .join(" ")
    });
    (
        rfc_message_id,
        in_reply_to,
        references.filter(|s| !s.is_empty()),
    )
}

/// 从已解析邮件提取 To/Cc 的显示名和地址，供 FTS 索引。
pub(crate) fn to_cc_addresses(message: &Message<'_>) -> String {
    mailbox_storage::join_search_values(
        [message.to(), message.cc()]
            .into_iter()
            .flatten()
            .flat_map(|h| h.iter())
            .map(|address| {
                [address.name(), address.address()]
                    .into_iter()
                    .flatten()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            }),
    )
}

pub(super) fn reply_headers(message: &Message<'_>) -> Option<ReplyHeadersDto> {
    let addresses = |header: Option<&mail_parser::Address<'_>>| {
        header
            .into_iter()
            .flat_map(|list| list.iter())
            .filter_map(|address| {
                let mailbox = address.address()?.trim();
                (!mailbox.is_empty()).then(|| EmailAddress {
                    display_name: address.name().map(str::to_owned),
                    address: mailbox.to_owned(),
                })
            })
            .collect()
    };
    let (to, cc, reply_to) = (message.to(), message.cc(), message.reply_to());
    (to.is_some() || cc.is_some() || reply_to.is_some()).then(|| ReplyHeadersDto {
        to: addresses(to),
        cc: addresses(cc),
        reply_to: addresses(reply_to),
    })
}

pub(super) async fn sync_pop3_branch(
    app: Option<&AppHost>,
    database: &mailbox_storage::DbService,
    account: &Account,
) -> Result<AccountSyncReportDto, String> {
    use super::sync_now::{emit_stage_event, load_sync_setup, simple_folder_report};
    let account_id = account.id;
    let (cfg, proxy, _, creds) = load_sync_setup(database, account).await?;
    emit_stage_event(
        app,
        account_id,
        "folder",
        Some("INBOX"),
        Some(1),
        Some(1),
        Some(0),
    );
    let conn = mailbox_backends::Pop3ConnectionConfig {
        account_id,
        host: cfg.incoming.host.clone(),
        port: cfg.incoming.port,
        security: cfg.incoming.security,
        timeout: NETWORK_TIMEOUT,
    };
    let (inbox, envelopes) = tokio::time::timeout(
        NETWORK_TIMEOUT,
        mailbox_backends::Pop3Backend::fetch_inbox_snapshot(
            conn,
            proxy,
            login_username(account, &cfg),
            creds.secret,
            50,
        ),
    )
    .await
    .map_err(|_| "POP3_SYNC_TIMEOUT".to_owned())?
    .map_err(|e| e.to_string())?;
    let inbox_db = inbox.clone();
    let (ins, skip) = database
        .write(move |store| {
            store.upsert_remote_folder(&inbox_db)?;
            let (mut ins, mut skip) = (0usize, 0usize);
            for env in &envelopes {
                if store.message_envelope(env.id).is_ok() {
                    skip += 1;
                } else {
                    store.insert_message_envelope_with_delivery(env, true)?;
                    ins += 1;
                }
            }
            Ok((ins, skip))
        })
        .await
        .map_err(|e| e.to_string())?;
    emit_stage_event(app, account_id, "done", None, Some(1), Some(1), Some(ins));
    Ok(AccountSyncReportDto {
        account_id: account_id.to_string(),
        folders_synced: 1,
        total_inserted: ins,
        folders: vec![simple_folder_report(
            inbox.id.to_string(),
            inbox.name,
            ins,
            skip,
            None,
        )],
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn cached_reader_decodes_transfer_encoding_before_charset() {
        use super::super::body::cached_body_dto;
        use super::BASE64;
        use base64::Engine as _;
        const FOOTER: &[u8] = b"\xd6\xd0\xce\xc4\xd2\xb3\xbd\xc5";
        for label in ["gb2312", "gbk", "gb18030", "utf-8", "unknown", ""] {
            let mut raw = format!("Content-Type: text/plain; charset=\"{label}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n").into_bytes();
            raw.extend_from_slice(BASE64.encode(FOOTER).as_bytes());
            assert_eq!(
                cached_body_dto(uuid::Uuid::nil(), &raw).text.trim(),
                "中文页脚",
                "{label}"
            );
        }
        let raw = b"Content-Type: text/plain; charset=gb18030\r\n\r\n\x95\x34\xb2\x35";
        assert_eq!(cached_body_dto(uuid::Uuid::nil(), raw).text, "𠮷");
        let utf8 =
            "Content-Type: text/html; charset=utf-8\r\n\r\n<meta charset=gb2312><p>中文页脚</p>";
        assert!(
            cached_body_dto(uuid::Uuid::nil(), utf8.as_bytes())
                .html
                .unwrap()
                .contains("中文页脚")
        );
        let wrong = b"Content-Type: text/html; charset=windows-1252\r\n\r\n<meta charset=gb2312><p>\xd6\xd0\xce\xc4\xd2\xb3\xbd\xc5</p>";
        assert!(
            cached_body_dto(uuid::Uuid::nil(), wrong)
                .html
                .unwrap()
                .contains("中文页脚")
        );
    }

    #[test]
    fn cached_related_html_decodes_quoted_printable_and_resolves_cid() {
        let raw = b"MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=rel\r\n\r\n\
            --rel\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n\
            <html><head><meta content=3D'text/html; charset=3Dgb2312' http-equiv=3D'Content-Type'></head>\r\n\
            <body><img src=3D'cid:poster@fixture' alt=3D'[image:poster.png]'>\r\n\
            <p>=D6=D0=CE=C4=D2=B3=BD=C5</p></body></html>\r\n\
            --rel\r\nContent-Type: image/png\r\nContent-ID: <poster@fixture>\r\n\
            Content-Disposition: inline; filename=poster.png\r\nContent-Transfer-Encoding: base64\r\n\r\nAQID\r\n--rel--\r\n";
        let body = super::super::body::cached_body_dto(uuid::Uuid::nil(), raw);
        let html = body.html.unwrap();
        assert!(html.contains("中文页脚"));
        assert!(html.contains("data:image/png;base64,AQID"));
        assert!(body.text.contains("中文页脚"));
        assert!(!body.text.contains("poster.png"));
        assert_eq!(
            body.attachments[0].inline_image_key,
            Some(super::MailAttachmentDto::image_key(&[1, 2, 3]))
        );
    }

    #[test]
    fn cached_reader_decodes_gb2312_declared_in_html_meta() {
        let raw = b"Content-Type: text/html\r\n\r\n<html><head><meta charset='gb2312'></head>\
            <body><p>\xd6\xd0\xce\xc4\xd2\xb3\xbd\xc5</p></body></html>";
        let body = super::super::body::cached_body_dto(uuid::Uuid::nil(), raw);
        assert!(body.html.unwrap().contains("中文页脚"));
        assert!(body.text.contains("中文页脚"));
    }

    #[test]
    fn cached_reader_preserves_html_origin() {
        use super::super::body::cached_body_dto;
        use uuid::Uuid;

        let cases: [(&[u8], bool); 3] = [
            (
                b"Subject: Re: Notes\r\nContent-Type: text/plain\r\n\r\nHi\r\n> Earlier",
                true,
            ),
            (
                b"Subject: Notes\r\nContent-Type: text/html\r\n\r\n<p>Notes</p>",
                false,
            ),
            (b"<p>Legacy HTML</p>", false),
        ];
        for (source, synthesized) in cases {
            let body = cached_body_dto(Uuid::nil(), source);
            assert!(body.html.is_some());
            assert_eq!(
                serde_json::to_value(body).unwrap()["html_synthesized"],
                synthesized
            );
        }
    }

    #[test]
    fn parse_threading_headers_extracts_message_id_in_reply_to_and_references() {
        let raw = b"Message-ID: <reply-2@example.com>\r\n\
In-Reply-To: <parent-1@example.com>\r\n\
References: <root-0@example.com> <parent-1@example.com>\r\n\
Subject: Re: Budget\r\n\r\nHello";
        let message = super::parse_rfc822(raw).unwrap();
        let (msg_id, in_reply_to, refs) = super::threading_headers(&message);
        assert_eq!(msg_id.as_deref(), Some("<reply-2@example.com>"));
        assert_eq!(in_reply_to.as_deref(), Some("<parent-1@example.com>"));
        assert_eq!(
            refs.as_deref(),
            Some("<root-0@example.com> <parent-1@example.com>")
        );
    }

    #[test]
    fn mime_reader_and_ai_share_text_without_exposing_attachment_payload() {
        let raw = b"To: Alice <alice@example.com>\r\nCc: bob@example.com\r\n\
Content-Type: multipart/mixed; boundary=parts\r\n\r\n\
--parts\r\nContent-Type: text/plain\r\n\r\nBody for reader\r\n\
--parts\r\nContent-Type: application/octet-stream\r\n\
Content-Disposition: attachment; filename=private.bin\r\n\r\nsecret attachment\r\n\
--parts--\r\n";
        let parsed = super::parse_rfc822(raw).unwrap();
        let (text, _, attachments, _) = super::render_message(raw, Some(&parsed));
        assert_eq!(super::parse_plain_message(raw), text);
        assert_eq!(text.trim(), "Body for reader");
        assert_eq!(attachments[0].filename, "private.bin");
        assert_eq!(
            super::to_cc_addresses(&parsed),
            "Alice alice@example.com\x1ebob@example.com"
        );
    }
}
