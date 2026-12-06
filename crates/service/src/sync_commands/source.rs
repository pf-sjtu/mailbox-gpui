//! 已缓存邮件的原始头部和 EML 导出。

use super::*;
use std::io::{Read, Write};

const HEADER_LIMIT: usize = 64 * 1024;
const EXPORT_LIMIT: usize = 8 * 1024 * 1024;

/// 邮件来源请求参数。
#[derive(Deserialize)]
pub struct MessageSourceRequest {
    /// 邮件标识。
    pub message_id: Uuid,
    /// 导出文件名。
    #[serde(default)]
    pub export_filename: Option<String>,
}

/// 邮件来源数据。
#[derive(Serialize)]
pub struct MessageSourceDto {
    /// 状态。
    pub status: &'static str,
    /// 邮件头。
    pub headers: Option<String>,
    /// RFC 5322 Message-ID。
    pub rfc_message_id: Option<String>,
    /// 导出路径。
    pub export_path: Option<String>,
}

fn unavailable(status: &'static str) -> MessageSourceDto {
    MessageSourceDto {
        status,
        headers: None,
        rfc_message_id: None,
        export_path: None,
    }
}

pub(super) fn raw_headers(bytes: &[u8]) -> Option<&[u8]> {
    let end = bytes
        .windows(2)
        .position(|window| window == b"\n\n")
        .into_iter()
        .chain(bytes.windows(4).position(|window| window == b"\r\n\r\n"))
        .min()?;
    let headers = &bytes[..end];
    let first = headers.split(|byte| *byte == b'\n').next()?;
    let colon = first.iter().position(|byte| *byte == b':')?;
    (colon > 0 && first[..colon].iter().all(|byte| (33..=126).contains(byte))).then_some(headers)
}

/// 读取缓存邮件头，或将原始邮件导出为 EML。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn message_source(request: MessageSourceRequest) -> Result<MessageSourceDto, String> {
    crate::require_app_unlocked()?;
    tokio::task::spawn_blocking(move || {
        crate::require_app_unlocked()?;
        let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
        let store =
            MailboxStore::open_app_database_read_only(&paths).map_err(|error| error.to_string())?;
        let Some((reference, partial)) = store
            .message_body_ref_state(request.message_id)
            .map_err(|error| error.to_string())?
        else {
            return Ok(unavailable("missing"));
        };
        if partial {
            return Ok(unavailable("partial"));
        }
        if reference.starts_with(crate::ews_sync::EWS_BODY_REF_PREFIX) {
            return Ok(unavailable("missing"));
        }

        let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
        let exporting = request.export_filename.is_some();
        let raw = match blobs
            .open_read_stream(&reference)
            .map_err(|error| error.to_string())?
        {
            Some(reader) if !exporting => {
                let mut head = Vec::new();
                reader
                    .take(HEADER_LIMIT as u64)
                    .read_to_end(&mut head)
                    .map_err(|error| error.to_string())?;
                head
            }
            _ => match blobs.read_complete_bounded(&reference, EXPORT_LIMIT) {
                Ok(raw) => raw,
                Err(AppError::Validation { code, .. }) if code == "BLOB_READ_LIMIT" => {
                    return Ok(unavailable(if exporting {
                        "export_limit"
                    } else {
                        "unavailable"
                    }));
                }
                Err(error) => return Err(error.to_string()),
            },
        };
        let Some(headers) = raw_headers(&raw[..raw.len().min(HEADER_LIMIT)]) else {
            return Ok(unavailable("unavailable"));
        };

        crate::require_app_unlocked()?;
        let rfc_message_id = MessageParser::default()
            .parse(&raw[..raw.len().min(HEADER_LIMIT)])
            .and_then(|parsed| parsed.message_id().map(str::to_owned));
        let export_path = request
            .export_filename
            .as_deref()
            .map(|name| save_original(request.message_id, name, &raw))
            .transpose()?;
        Ok(MessageSourceDto {
            status: "complete",
            headers: Some(String::from_utf8_lossy(headers).into_owned()),
            rfc_message_id,
            export_path,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

fn save_original(id: Uuid, name: &str, raw: &[u8]) -> Result<String, String> {
    crate::require_app_unlocked()?;
    let directory = dirs::download_dir().ok_or("无法定位系统下载目录")?;
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let stem: String = name
        .chars()
        .map(|ch| {
            if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .take(72)
        .collect();
    let stem = stem.trim().trim_matches('.');
    let stem = if stem.is_empty() { "message" } else { stem };
    let id = id.simple().to_string();
    let path = directory.join(format!(
        "{stem}-{}-{}.eml",
        &id[..8],
        Uuid::new_v4().simple()
    ));
    let mut file =
        tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
    file.write_all(raw)
        .and_then(|()| file.as_file().sync_all())
        .map_err(|error| error.to_string())?;
    crate::require_app_unlocked()?;
    file.persist_noclobber(&path)
        .map_err(|error| error.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_headers_exclude_body_and_reject_bare_html() {
        assert_eq!(
            raw_headers(b"From: example@example.org\r\nX-Test: value\r\n\r\nbody"),
            Some(&b"From: example@example.org\r\nX-Test: value"[..])
        );
        assert_eq!(raw_headers(b"Subject: x\n\nbody"), Some(&b"Subject: x"[..]));
        assert_eq!(raw_headers(b"<div>cached text</div>\n\nbody"), None);
    }
}
