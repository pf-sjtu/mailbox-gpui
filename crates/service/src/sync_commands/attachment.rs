//! 附件按需读取，邮件正文 DTO 只携带元数据。
use super::*;
use crate::platform::BinaryPayload;
use mail_parser::MessagePart;
use mailbox_core::AppError;
use std::io::{BufReader, Write as _};
use std::path::{Path, PathBuf};
use tokio::sync::Semaphore;

mod cancel;
mod destinations;
#[cfg(all(test, windows, feature = "sqlcipher"))]
mod keyring_tests;
pub mod remote;
mod stream;
use cancel::{SaveControl, SaveRegistration};
pub use destinations::{
    PreparedAttachment, attachment_can_open, message_attachment_prepare_open,
    message_attachment_save_as, suggested_attachment_name,
};
use destinations::{SaveTarget, publish_to};
use stream::StreamError;

const MEMORY_LIMIT: usize = 25 * 1024 * 1024;
const SAVE_LIMIT: usize = 256 * 1024 * 1024;
const COMPAT_MIME_LIMIT: usize = 96 * 1024 * 1024;
static ATTACHMENT_WORK: Semaphore = Semaphore::const_new(1);
/// 附件请求参数。
#[derive(Deserialize)]
pub struct AttachmentRequest {
    /// 邮件标识。
    pub message_id: String,
    /// 文件名。
    pub filename: String,
    /// 附件序号。
    #[serde(default)]
    pub attachment_index: Option<usize>,
    /// 远端附件标识。
    #[serde(default)]
    pub remote_attachment_id: Option<String>,
    /// 请求标识。
    #[serde(default)]
    pub request_id: Option<String>,
}

/// 附件内容。
#[derive(Serialize)]
pub struct AttachmentContent {
    /// 文件名。
    pub filename: String,
    /// MIME类型。
    pub mime_type: String,
    /// Base64 编码的内容。
    pub content_base64: String,
}

/// 附件保存结果。
#[derive(Serialize)]
pub struct AttachmentSaveResult {
    /// 落盘的绝对路径（前端 toast 展示用）。
    pub path: String,
    /// 文件名。
    pub filename: String,
}

/// 读取本地附件的 Base64 内容。
///
/// # Errors
///
/// 附件标识、应用锁、内容或存取过程无法通过校验时返回结构化业务错误。
pub async fn message_attachment_get(
    request: AttachmentRequest,
) -> Result<AttachmentContent, AppError> {
    let filename = request.filename.clone();
    process_cached_attachment(request, MEMORY_LIMIT, move |part| {
        Ok(AttachmentContent {
            filename,
            mime_type: attachment_mime_type(part),
            content_base64: BASE64.encode(part.contents()),
        })
    })
    .await
}

/// 应用错误信息数据。
pub type AppErrorDto = AppCommandErrorDto;

/// 二进制 IPC：直接返回原始字节，避免 Base64/JSON 数组序列化开销。
///
/// # Errors
///
/// 附件标识、应用锁、内容或存取过程无法通过校验时返回结构化业务错误。
pub async fn message_attachment_bytes(
    request: AttachmentRequest,
) -> Result<BinaryPayload, AppErrorDto> {
    if request.remote_attachment_id.is_some() {
        // 与 base64 取件保持一致：远端附件只能直接落盘，不参与内存路径。
        return Err(AppCommandErrorDto::from_app_error(AppError::validation(
            "ATTACHMENT_REMOTE_SAVE_ONLY",
            "请将远端附件直接保存到磁盘",
        )));
    }
    // 有下标时走骨架流式解码：只解码目标附件，不再把整封（上限 96MiB）读入并全解析。
    let content_type = mime_guess::from_path(&request.filename)
        .first_or_octet_stream()
        .essence_str()
        .to_owned();
    let bytes = match request.attachment_index {
        Some(index) => {
            let filename = request.filename.clone();
            process_cached_blob(request.message_id.clone(), None, move |blobs, reference| {
                stream_attachment_bytes(blobs, reference, index, &filename)
            })
            .await
            .map_err(AppCommandErrorDto::from_app_error)?
        }
        None => {
            process_cached_attachment(request, MEMORY_LIMIT, |part| Ok(part.contents().to_vec()))
                .await
                .map_err(AppCommandErrorDto::from_app_error)?
        }
    };
    build_attachment_response(bytes, content_type)
}

/// 只取一个附件的内存字节。骨架验证通过时按段解码（峰值≈附件本身）；
/// 骨架不可用或格式超出扫描器能力时退回有界的完整解析。
fn stream_attachment_bytes(
    blobs: &BlobStore,
    reference: &str,
    index: usize,
    filename: &str,
) -> Result<Vec<u8>, AppError> {
    let parsed_fallback = |blobs: &BlobStore| {
        let bytes = blobs
            .read_complete_bounded(reference, COMPAT_MIME_LIMIT)
            .map_err(cached_read_error)?;
        read_attachment(&bytes, filename, Some(index), MEMORY_LIMIT, |part| {
            Ok(part.contents().to_vec())
        })
    };
    let Some(reader) = blobs
        .open_verified_read_stream(reference, stream::SCAN_LIMIT as u64, &mut || Ok(()))
        .map_err(cached_stream_open_error)?
    else {
        return parsed_fallback(blobs);
    };
    let mut collected = Vec::new();
    match stream::copy_verified_attachment(
        BufReader::new(reader),
        &mut collected,
        index,
        filename,
        MEMORY_LIMIT,
        || Ok(()),
    ) {
        Ok(()) => Ok(collected),
        Err(StreamError::Unsupported) => parsed_fallback(blobs),
        Err(error) => Err(stream_error(error)),
    }
}

pub(crate) fn build_attachment_response(
    bytes: Vec<u8>,
    content_type: String,
) -> Result<BinaryPayload, AppErrorDto> {
    if bytes.len() > MEMORY_LIMIT {
        return Err(AppCommandErrorDto::from_app_error(AppError::validation(
            "ATTACHMENT_MEMORY_LIMIT",
            "附件超过 25MiB，暂不通过内存下载",
        )));
    }
    Ok(BinaryPayload {
        bytes,
        content_type,
    })
}

/// 将附件保存到磁盘，并返回保存后的路径。
/// `exports/`），同名自动加 ` (n)` 后缀，保存后在资源管理器中定位。
///
/// # Errors
///
/// 附件标识、应用锁、内容或存取过程无法通过校验时返回结构化业务错误。
pub async fn message_attachment_save(
    request: AttachmentRequest,
) -> Result<AttachmentSaveResult, AppError> {
    save_to(request, SaveTarget::Downloads).await
}

async fn save_to(
    request: AttachmentRequest,
    target: SaveTarget,
) -> Result<AttachmentSaveResult, AppError> {
    let registration = SaveRegistration::new(request.request_id.as_deref())?;
    if let Some(remote_id) = request.remote_attachment_id.as_deref() {
        if request.attachment_index.is_some() {
            return Err(AppError::validation(
                "ATTACHMENT_SELECTOR_INVALID",
                "附件标识冲突",
            ));
        }
        return remote::save(
            &request.message_id,
            remote_id,
            &registration.control,
            target,
        )
        .await;
    }
    let control = Arc::clone(&registration.control);
    let filename = request.filename.clone();
    let index = request.attachment_index;
    process_cached_blob(
        request.message_id,
        Some(&registration.control),
        move |blobs, reference| {
            let dir = target.directory()?;
            let staged =
                stage_cached_attachment(blobs, reference, &filename, index, &control, &dir)?;
            control.begin_publish().map_err(stream_error)?;
            let path = publish_to(&target, &dir, &filename, staged)?;
            Ok(saved_attachment(&path, &filename))
        },
    )
    .await
}

/// 取消邮件附件。
///
/// # Errors
///
/// 附件标识、应用锁、内容或存取过程无法通过校验时返回结构化业务错误。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn message_attachment_cancel(request_id: String) -> Result<bool, AppError> {
    cancel::cancel_request(&request_id)
}

/// 仅供原生本地验收：复用正式远端清单和保存链路，不弹出文件管理器。
pub(super) async fn diagnostic_remote_attachment_save(
    message_id: Uuid,
    directory: PathBuf,
) -> Result<u64, AppError> {
    let result = async {
        let mut contents = std::fs::read_dir(&directory).map_err(|error| save_io(&error))?;
        if contents.next().is_some() {
            return Err(AppError::validation(
                "DIAGNOSTIC_ATTACHMENT_DIRECTORY",
                "附件诊断要求空的专用目录",
            ));
        }
        let request_id = Uuid::new_v4().to_string();
        let registration = SaveRegistration::new(Some(&request_id))?;
        let saved = remote::diagnostic_save(message_id, directory, &registration.control).await?;
        std::fs::metadata(saved.path)
            .map(|metadata| metadata.len())
            .map_err(|error| save_io(&error))
    }
    .await;
    result.map_err(|error| {
        let code = match error {
            AppError::Network { code, .. }
            | AppError::Auth { code, .. }
            | AppError::Validation { code, .. }
            | AppError::Storage { code, .. }
            | AppError::NotFound { code, .. }
            | AppError::Internal { code, .. } => code,
        };
        AppError::validation(code, "本地附件诊断失败")
    })
}

#[cfg(test)]
fn save_cached_attachment_to(
    blobs: &BlobStore,
    reference: &str,
    filename: &str,
    index: Option<usize>,
    control: &SaveControl,
    dir: &Path,
) -> Result<PathBuf, AppError> {
    let staged = stage_cached_attachment(blobs, reference, filename, index, control, dir)?;
    let clean_name = sanitize_filename(filename);
    control.begin_publish().map_err(stream_error)?;
    persist_unique_path(dir, &clean_name, staged).map_err(|error| save_io(&error))
}

pub(crate) async fn save_exact(
    message_id: String,
    filename: String,
    index: usize,
    path: PathBuf,
) -> Result<(), AppError> {
    let registration = SaveRegistration::new(None)?;
    let control = Arc::clone(&registration.control);
    process_cached_blob(
        message_id,
        Some(&registration.control),
        move |blobs, reference| {
            let dir = path
                .parent()
                .ok_or_else(|| attachment_unavailable("INVALID_DESTINATION"))?;
            let staged =
                stage_cached_attachment(blobs, reference, &filename, Some(index), &control, dir)?;
            control.begin_publish().map_err(stream_error)?;
            staged.persist_noclobber(&path).map_err(|error| {
                if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                    AppError::validation("ATTACHMENT_PATH_EXISTS", "Destination already exists.")
                } else {
                    save_io(&error.error)
                }
            })?;
            Ok(())
        },
    )
    .await
}

fn stage_cached_attachment(
    blobs: &BlobStore,
    reference: &str,
    filename: &str,
    index: Option<usize>,
    control: &SaveControl,
    dir: &Path,
) -> Result<tempfile::NamedTempFile, AppError> {
    let mut staged = attachment_tempfile(dir).map_err(|error| save_io(&error))?;
    let streamed = if let Some(index) = index {
        if let Some(reader) = blobs
            .open_verified_read_stream(reference, stream::SCAN_LIMIT as u64, &mut || {
                control.check().map_err(stream_error)
            })
            .map_err(cached_stream_open_error)?
        {
            match stream::copy_verified_attachment(
                BufReader::new(reader),
                &mut staged,
                index,
                filename,
                SAVE_LIMIT,
                || control.check(),
            ) {
                Ok(()) => true,
                Err(StreamError::Unsupported) => false,
                Err(error) => return Err(stream_error(error)),
            }
        } else {
            false
        }
    } else {
        false
    };
    if !streamed {
        // 骨架验证失败时丢弃已写出的段，完整解析只允许在有界兼容预算内执行。
        drop(staged);
        control.check().map_err(stream_error)?;
        let bytes = blobs
            .read_complete_bounded(reference, COMPAT_MIME_LIMIT)
            .map_err(cached_read_error)?;
        staged = attachment_tempfile(dir).map_err(|error| save_io(&error))?;
        read_attachment(&bytes, filename, index, SAVE_LIMIT, |part| {
            for block in part.contents().chunks(1024 * 1024) {
                control.check().map_err(stream_error)?;
                staged.write_all(block).map_err(|error| save_io(&error))?;
            }
            Ok(())
        })?;
    }
    staged
        .as_file()
        .sync_all()
        .map_err(|error| save_io(&error))?;
    Ok(staged)
}

/// 共享取件路径：要求 `body_ref` 存在且为完整正文（partial=1 的 triage
/// 「仅文本合成体」不含附件部件，直接给出明确错误而非解析歧义）。
async fn process_cached_attachment<T: Send + 'static>(
    request: AttachmentRequest,
    limit: usize,
    consume: impl FnOnce(&MessagePart<'_>) -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    if request.remote_attachment_id.is_some() {
        return Err(AppError::validation(
            "ATTACHMENT_REMOTE_SAVE_ONLY",
            "请将远端附件直接保存到磁盘",
        ));
    }
    process_cached_blob(request.message_id, None, move |blobs, reference| {
        let bytes = blobs
            .read_complete_bounded(reference, COMPAT_MIME_LIMIT)
            .map_err(cached_read_error)?;
        crate::require_app_unlocked().map_err(|_| attachment_unavailable("APP_LOCKED"))?;
        read_attachment(
            &bytes,
            &request.filename,
            request.attachment_index,
            limit,
            |part| {
                crate::require_app_unlocked().map_err(|_| attachment_unavailable("APP_LOCKED"))?;
                consume(part)
            },
        )
    })
    .await
}

async fn process_cached_blob<T: Send + 'static>(
    message_id: String,
    control: Option<&SaveControl>,
    consume: impl FnOnce(&BlobStore, &str) -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    crate::require_app_unlocked().map_err(|_| AppError::validation("APP_LOCKED", "应用已锁定"))?;
    let message = Uuid::parse_str(&message_id)
        .map_err(|_| AppError::validation("INVALID_MESSAGE_ID", "邮件标识无效"))?;
    let permit = if let Some(control) = control {
        control.check().map_err(stream_error)?;
        tokio::select! {
            () = control.changed.notified() => return Err(stream_error(StreamError::Cancelled)),
            permit = ATTACHMENT_WORK.acquire() => permit,
        }
    } else {
        ATTACHMENT_WORK.acquire().await
    }
    .map_err(|_| attachment_unavailable("ATTACHMENT_UNAVAILABLE"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        crate::require_app_unlocked().map_err(|_| attachment_unavailable("APP_LOCKED"))?;
        let paths = AppPaths::default_paths()
            .map_err(|_| attachment_unavailable("ATTACHMENT_UNAVAILABLE"))?;
        with_cached_blob(&paths, &AppSecretStore, message, consume)
    })
    .await
    .map_err(|_| attachment_unavailable("ATTACHMENT_UNAVAILABLE"))?
}

fn with_cached_blob<T>(
    paths: &AppPaths,
    credentials: &dyn SecretStore,
    message: Uuid,
    consume: impl FnOnce(&BlobStore, &str) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let unavailable = |_| attachment_unavailable("ATTACHMENT_UNAVAILABLE");
    let store = MailboxStore::open_app_database_read_only_with_credentials(paths, credentials)
        .map_err(unavailable)?;
    let (reference, partial) = store
        .message_body_ref_state(message)
        .map_err(unavailable)?
        .ok_or_else(|| attachment_unavailable("ATTACHMENT_BODY_NOT_CACHED"))?;
    if partial {
        return Err(attachment_unavailable("ATTACHMENT_BODY_PARTIAL"));
    }
    let blobs =
        BlobStore::open_app_blobs_with_credentials(paths, credentials).map_err(unavailable)?;
    let _reading = blobs
        .acquire_inflight_guard(&reference)
        .map_err(unavailable)?;
    consume(&blobs, &reference)
}

/// 统一把内部错误收敛成用户可读错误；结构性 code 原样透传。
fn attachment_unavailable(error: &str) -> AppError {
    match error {
        "APP_LOCKED" => AppError::validation("APP_LOCKED", "应用已锁定"),
        "ATTACHMENT_MEMORY_LIMIT" => AppError::validation(
            "ATTACHMENT_MEMORY_LIMIT",
            "附件超过 25MiB，请直接保存到磁盘",
        ),
        "ATTACHMENT_SAVE_LIMIT" => {
            AppError::validation("ATTACHMENT_SAVE_LIMIT", "附件超过 256MiB，暂不保存")
        }
        "ATTACHMENT_SAVE_IO" => AppError::validation("ATTACHMENT_SAVE_IO", "无法保存附件"),
        "ATTACHMENT_BODY_NOT_CACHED" => AppError::validation(
            "ATTACHMENT_UNAVAILABLE",
            "正文尚未完整缓存，请先打开邮件正文",
        ),
        "ATTACHMENT_BODY_PARTIAL" => AppError::validation(
            "ATTACHMENT_UNAVAILABLE",
            "本地缓存的是 AI 预取的正文片段，请重新打开该邮件以下载完整正文",
        ),
        _ => AppError::validation("ATTACHMENT_UNAVAILABLE", "无法读取附件"),
    }
}

fn save_io(error: &std::io::Error) -> AppError {
    AppError::validation("ATTACHMENT_SAVE_IO", format!("写入附件失败: {error}"))
}

fn cached_read_error(error: AppError) -> AppError {
    if matches!(error, AppError::Validation { code, .. } if code == "BLOB_READ_LIMIT") {
        AppError::validation(
            "ATTACHMENT_MIME_LIMIT",
            "此附件的正文布局需要完整解析，已超过安全大小，无法保存",
        )
    } else {
        attachment_unavailable("ATTACHMENT_UNAVAILABLE")
    }
}

fn cached_stream_open_error(error: AppError) -> AppError {
    match &error {
        AppError::Validation { code, .. }
            if matches!(code.as_str(), "ATTACHMENT_CANCELLED" | "APP_LOCKED") =>
        {
            error
        }
        AppError::Validation { code, .. } if code == "BLOB_READ_LIMIT" => {
            stream_error(StreamError::ScanLimit)
        }
        _ => cached_read_error(error),
    }
}

fn stream_error(error: StreamError) -> AppError {
    match error {
        StreamError::AttachmentLimit => attachment_unavailable("ATTACHMENT_SAVE_LIMIT"),
        StreamError::ScanLimit => {
            AppError::validation("ATTACHMENT_SCAN_LIMIT", "邮件超过附件扫描上限")
        }
        StreamError::Cancelled => AppError::validation("ATTACHMENT_CANCELLED", "已取消附件保存"),
        StreamError::Locked => attachment_unavailable("APP_LOCKED"),
        StreamError::Malformed => {
            AppError::validation("ATTACHMENT_MIME_INVALID", "附件数据不完整或编码无效")
        }
        StreamError::Io(error) => save_io(&error),
        StreamError::Unsupported => attachment_unavailable("ATTACHMENT_UNAVAILABLE"),
    }
}

fn read_attachment<T>(
    bytes: &[u8],
    filename: &str,
    index: Option<usize>,
    limit: usize,
    consume: impl FnOnce(&MessagePart<'_>) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let message = MessageParser::default()
        .parse(bytes)
        .ok_or_else(|| attachment_unavailable("INVALID_MIME"))?;
    let mut matches = message
        .attachments()
        .enumerate()
        .filter(|(part_index, part)| {
            index.map_or_else(
                || part.attachment_name().unwrap_or("attachment") == filename,
                |index| index == *part_index,
            )
        })
        .map(|(_, part)| part);
    let missing = || attachment_unavailable("ATTACHMENT_AMBIGUOUS_OR_MISSING");
    let part = matches.next().ok_or_else(missing)?;
    if matches.next().is_some() {
        return Err(missing());
    }
    if part.is_encoding_problem {
        return Err(stream_error(StreamError::Malformed));
    }
    let bytes = part.contents();
    if bytes.len() > limit {
        return Err(attachment_unavailable(if limit == SAVE_LIMIT {
            "ATTACHMENT_SAVE_LIMIT"
        } else {
            "ATTACHMENT_MEMORY_LIMIT"
        }));
    }
    consume(part)
}

fn attachment_mime_type(part: &MessagePart<'_>) -> String {
    part.content_type().map_or_else(
        || "application/octet-stream".into(),
        |ct| format!("{}/{}", ct.ctype(), ct.subtype().unwrap_or("octet-stream")),
    )
}

/// 用户「下载」目录：`%USERPROFILE%\Downloads`（Windows 桌面默认）。
fn downloads_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| Path::new(&home).join("Downloads"))
}

fn create_download_dir() -> Result<PathBuf, AppError> {
    let dir = downloads_dir().unwrap_or_else(|| {
        AppPaths::default_paths().map_or_else(
            |_| PathBuf::from("."),
            |paths| paths.config_dir().join("exports"),
        )
    });
    std::fs::create_dir_all(&dir).map_err(|error| {
        AppError::validation("ATTACHMENT_SAVE_DIR", format!("创建下载目录失败: {error}"))
    })?;
    Ok(dir)
}

/// 只构造保存结果。打开文件管理器属于 UI 副作用，由桌面宿主在保存成功后调用
/// [`reveal_in_file_manager`]，避免测试与 Agent 接口在临时目录上弹出资源管理器。
fn saved_attachment(path: &Path, original: &str) -> AttachmentSaveResult {
    AttachmentSaveResult {
        path: path.to_string_lossy().into_owned(),
        filename: path.file_name().map_or_else(
            || original.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
    }
}

/// 剔除路径分隔与 Windows 保留字符；空名回退 `attachment`。
fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control()
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_end_matches('.').trim().to_owned();
    if cleaned.is_empty() {
        "attachment".to_owned()
    } else {
        cleaned
    }
}

/// 同名冲突时生成 `name (1).ext` / `name (2).ext`…
#[cfg(test)]
fn write_to_unique_path(dir: &Path, filename: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let mut file = attachment_tempfile(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    persist_unique_path(dir, filename, file)
}

fn attachment_tempfile(dir: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    tempfile::Builder::new()
        .prefix(".mailbox-attachment-")
        .suffix(".part")
        .tempfile_in(dir)
}

fn persist_unique_path(
    dir: &Path,
    filename: &str,
    mut file: tempfile::NamedTempFile,
) -> std::io::Result<PathBuf> {
    let (stem, ext) = filename.rsplit_once('.').unwrap_or((filename, ""));
    for counter in 0..1000u32 {
        let candidate = if counter == 0 {
            dir.join(filename)
        } else if ext.is_empty() {
            dir.join(format!("{stem} ({counter})"))
        } else {
            dir.join(format!("{stem} ({counter}).{ext}"))
        };
        match file.persist_noclobber(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                file = error.file;
            }
            Err(error) => return Err(error.error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "附件文件名冲突过多",
    ))
}

/// 在系统文件管理器中选中已保存文件（Windows: explorer /select）。仅供桌面宿主调用。
pub fn reveal_in_file_manager(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer.exe")
            .arg("/select,")
            .arg(path)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "sqlcipher")]
    #[test]
    fn late_invalid_part_discards_the_staged_related_image() {
        let raw = concat!(
            "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\n",
            "Content-Type: multipart/related; boundary=y; type=\"text/html\"\r\n\r\n--y\r\n",
            "Content-Type: text/html\r\n\r\n<img src=\"cid:one\">\r\n--y\r\n",
            "Content-Type: image/png; name=same.png\r\nContent-ID: <one>\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\nc2VsZWN0ZWQ=\r\n--y--\r\n--x\r\n",
            "Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=same.png\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n!bad\r\n--x--\r\n",
        );
        let mut staged = Vec::new();
        assert!(matches!(
            super::stream::copy_verified_attachment(
                raw.as_bytes(),
                &mut staged,
                0,
                "same.png",
                80,
                || Ok(())
            ),
            Err(super::StreamError::Malformed)
        ));
        assert_eq!(staged, b"selected");

        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("exports");
        std::fs::create_dir(&output).unwrap();
        let blobs = super::BlobStore::open(root.path().join("blobs")).unwrap();
        let reference = blobs
            .put_message_body(uuid::Uuid::new_v4(), raw.as_bytes())
            .unwrap();
        assert!(matches!(
            super::save_cached_attachment_to(
                &blobs, &reference, "same.png", Some(0),
                &super::SaveControl::unlocked_for_test(), &output
            ),
            Err(mailbox_core::AppError::Validation { code, .. }) if code == "ATTACHMENT_MIME_INVALID"
        ));
        assert_eq!(std::fs::read_dir(&output).unwrap().count(), 0);
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn encrypted_cached_save_verifies_before_publishing_the_indexed_attachment() {
        use sha2::{Digest as _, Sha256};

        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("exports");
        let blobs = super::BlobStore::open_with_key(root.path().join("blobs"), [7; 32]).unwrap();
        let mut raw = Vec::with_capacity(super::COMPAT_MIME_LIMIT + 64 * 1024);
        raw.extend_from_slice(
            b"MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\n",
        );
        let line = [b'x'; 4094];
        while raw.len() <= super::COMPAT_MIME_LIMIT {
            raw.extend_from_slice(&line);
            raw.extend_from_slice(b"\r\n");
        }
        for encoded in [b"ZGVjb3k=".as_slice(), b"c2VsZWN0ZWQ=".as_slice()] {
            raw.extend_from_slice(b"--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=duplicate.bin\r\nContent-Transfer-Encoding: base64\r\n\r\n");
            raw.extend_from_slice(encoded);
            raw.extend_from_slice(b"\r\n");
        }
        raw.extend_from_slice(b"--x--\r\n");
        let reference = blobs.put_message_body(uuid::Uuid::new_v4(), &raw).unwrap();
        drop(raw);
        let source = blobs.root().join(&reference);
        let ciphertext = std::fs::read(&source).unwrap();
        assert!(ciphertext.starts_with(b"MBX1"));
        std::fs::create_dir(&output).unwrap();

        let save = |blobs: &super::BlobStore, control: &super::SaveControl| {
            super::save_cached_attachment_to(
                blobs,
                &reference,
                "duplicate.bin",
                Some(1),
                control,
                &output,
            )
        };
        let wrong_key = super::BlobStore::open_decrypting(blobs.root(), [8; 32]).unwrap();
        assert!(matches!(
            save(&wrong_key, &super::SaveControl::unlocked_for_test()),
            Err(mailbox_core::AppError::Validation { code, .. }) if code == "ATTACHMENT_UNAVAILABLE"
        ));
        let mut tampered = ciphertext.clone();
        *tampered.last_mut().unwrap() ^= 1;
        std::fs::write(&source, tampered).unwrap();
        assert!(matches!(
            save(&blobs, &super::SaveControl::unlocked_for_test()),
            Err(mailbox_core::AppError::Validation { code, .. }) if code == "ATTACHMENT_UNAVAILABLE"
        ));
        std::fs::write(&source, &ciphertext).unwrap();
        let request = uuid::Uuid::new_v4().to_string();
        let registration = super::SaveRegistration::new(Some(&request)).unwrap();
        assert!(super::cancel::cancel_request(&request).unwrap());
        assert!(matches!(
            save(&blobs, &registration.control),
            Err(mailbox_core::AppError::Validation { code, .. }) if code == "ATTACHMENT_CANCELLED"
        ));
        assert_eq!(std::fs::read_dir(&output).unwrap().count(), 0);
        assert_eq!(std::fs::read(&source).unwrap(), ciphertext);

        let path = save(&blobs, &super::SaveControl::unlocked_for_test()).unwrap();
        let saved = std::fs::read(path).unwrap();
        assert_eq!(Sha256::digest(saved), Sha256::digest(b"selected"));
        assert_eq!(std::fs::read_dir(&output).unwrap().count(), 1);
    }

    #[test]
    fn reads_requested_attachment_without_mutating_body() {
        let raw = b"MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nhello\r\n--x\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=note.txt\r\n\r\nworld\r\n--x--\r\n";
        let extract = |part: &mail_parser::MessagePart<'_>| {
            Ok((super::attachment_mime_type(part), part.contents().to_vec()))
        };
        let (mime, bytes) =
            super::read_attachment(raw, "note.txt", None, super::MEMORY_LIMIT, extract)
                .expect("attachment");
        assert_eq!(mime, "text/plain");
        assert_eq!(bytes, b"world");
        assert!(
            super::read_attachment(raw, "missing", None, super::MEMORY_LIMIT, extract).is_err()
        );
        assert!(
            super::read_attachment(raw, "note.txt", Some(0), super::MEMORY_LIMIT, extract).is_ok()
        );
        assert!(matches!(
            super::read_attachment(raw, "note.txt", Some(0), 4, extract),
            Err(mailbox_core::AppError::Validation { code, .. }) if code == "ATTACHMENT_MEMORY_LIMIT"
        ));
    }

    #[test]
    fn sanitize_and_dedup_filename() {
        assert_eq!(super::sanitize_filename("a/b\\c.txt"), "a_b_c.txt");
        assert_eq!(super::sanitize_filename("  ..  "), "attachment");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("r.txt"), b"x").unwrap();
        let path = super::write_to_unique_path(dir.path(), "r.txt", b"y").unwrap();
        assert_eq!(path.file_name().unwrap(), "r (1).txt");
        assert_eq!(std::fs::read(dir.path().join("r.txt")).unwrap(), b"x");
        assert_eq!(std::fs::read(path).unwrap(), b"y");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn binary_ipc_response_preserves_raw_bytes_and_enforces_limit() {
        let payload = vec![0_u8, 159, 146, 150, 255];
        let response =
            super::build_attachment_response(payload.clone(), "application/octet-stream".into())
                .expect("raw response");
        assert_eq!(response.bytes, payload);
        assert_eq!(response.content_type, "application/octet-stream");
        let oversized = vec![0_u8; 25 * 1024 * 1024 + 1];
        let err = super::build_attachment_response(oversized, "application/octet-stream".into())
            .expect_err("reject >25MiB");
        assert_eq!(err.code, "ATTACHMENT_MEMORY_LIMIT");
    }

    #[tokio::test]
    async fn message_attachment_bytes_returns_structured_app_error_dto() {
        let err = super::message_attachment_bytes(super::AttachmentRequest {
            message_id: "not-a-uuid".to_owned(),
            filename: "bin.dat".to_owned(),
            attachment_index: None,
            remote_attachment_id: None,
            request_id: None,
        })
        .await
        .expect_err("invalid request fails");
        assert!(!err.code.is_empty());
    }

    #[tokio::test]
    async fn a_remote_selector_never_falls_back_to_local_mime() {
        let remote = uuid::Uuid::new_v4().to_string();
        let request = |attachment_index| super::AttachmentRequest {
            message_id: uuid::Uuid::new_v4().to_string(),
            filename: "same.dat".to_owned(),
            attachment_index,
            remote_attachment_id: Some(remote.clone()),
            request_id: None,
        };
        let error = super::message_attachment_save(request(Some(0)))
            .await
            .err()
            .unwrap();
        assert!(
            matches!(error, mailbox_core::AppError::Validation { code, .. } if code == "ATTACHMENT_SELECTOR_INVALID")
        );
        let error = super::message_attachment_get(request(None))
            .await
            .err()
            .unwrap();
        assert!(
            matches!(error, mailbox_core::AppError::Validation { code, .. } if code == "ATTACHMENT_REMOTE_SAVE_ONLY")
        );
    }

    #[tokio::test]
    async fn remote_selector_is_rejected_on_the_binary_ipc_too() {
        let request = super::AttachmentRequest {
            message_id: uuid::Uuid::new_v4().to_string(),
            filename: "same.dat".to_owned(),
            attachment_index: Some(0),
            remote_attachment_id: Some(uuid::Uuid::new_v4().to_string()),
            request_id: None,
        };
        let error = super::message_attachment_bytes(request)
            .await
            .err()
            .unwrap();
        assert_eq!(error.code, "ATTACHMENT_REMOTE_SAVE_ONLY");
    }
}
