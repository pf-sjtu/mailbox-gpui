//! 附件暂存、另存路径和系统打开限制。
use super::{
    AppError, AttachmentRequest, AttachmentSaveResult, Path, PathBuf, attachment_unavailable,
    create_download_dir, persist_unique_path, sanitize_filename, save_io, save_to,
};

pub(super) enum SaveTarget {
    Downloads,
    Directory(PathBuf),
    Exact(PathBuf),
}

impl SaveTarget {
    pub(super) fn directory(&self) -> Result<PathBuf, AppError> {
        match self {
            Self::Downloads => create_download_dir(),
            Self::Directory(path) => Ok(path.clone()),
            Self::Exact(path) if path.is_absolute() && path.file_name().is_some() => path
                .parent()
                .map(Path::to_owned)
                .ok_or_else(|| attachment_unavailable("INVALID_DESTINATION")),
            Self::Exact(_) => Err(attachment_unavailable("INVALID_DESTINATION")),
        }
    }
}

pub(super) fn publish_to(
    target: &SaveTarget,
    directory: &Path,
    filename: &str,
    staged: tempfile::NamedTempFile,
) -> Result<PathBuf, AppError> {
    if let SaveTarget::Exact(path) = target {
        staged.persist_noclobber(path).map_err(|error| {
            if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                AppError::validation("ATTACHMENT_PATH_EXISTS", "Destination already exists.")
            } else {
                save_io(&error.error)
            }
        })?;
        return Ok(path.clone());
    }
    persist_unique_path(directory, &sanitize_filename(filename), staged)
        .map_err(|error| save_io(&error))
}

/// 返回适合在系统保存对话框中建议的附件名。
#[must_use]
pub fn suggested_attachment_name(name: &str) -> String {
    sanitize_filename(name)
}

/// 仅对常用文档、图片和媒体启用系统打开，防止直接执行邮件附件。
#[must_use]
pub fn attachment_can_open(name: &str) -> bool {
    let name = sanitize_filename(name);
    Path::new(&name)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "txt"
                    | "csv"
                    | "tsv"
                    | "pdf"
                    | "docx"
                    | "xlsx"
                    | "pptx"
                    | "odt"
                    | "ods"
                    | "odp"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "gif"
                    | "webp"
                    | "bmp"
                    | "tif"
                    | "tiff"
                    | "mp3"
                    | "wav"
                    | "mp4"
            )
        })
}

/// 通过原有校验与暂存链路写入用户选定的路径。
///
/// # Errors
///
/// 选择器无效、目标已存在、应用锁定或读写失败时返回错误。
pub async fn message_attachment_save_as(
    request: AttachmentRequest,
    path: PathBuf,
) -> Result<AttachmentSaveResult, AppError> {
    save_to(request, SaveTarget::Exact(path)).await
}

/// 已验证并暂存的附件。持有期间保留文件，释放时回收目录。
pub struct PreparedAttachment {
    path: PathBuf,
    _directory: tempfile::TempDir,
}

impl PreparedAttachment {
    /// 系统默认程序打开时使用的本机路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// 将附件保存到独立临时目录，供桌面宿主按需打开。
///
/// # Errors
///
/// 文件类型不适合直接打开，或者附件校验、锁状态、读写失败时返回错误。
pub async fn message_attachment_prepare_open(
    request: AttachmentRequest,
) -> Result<PreparedAttachment, AppError> {
    if !attachment_can_open(&request.filename) {
        return Err(attachment_unavailable("UNSAFE_ATTACHMENT_TYPE"));
    }
    let directory = tempfile::Builder::new()
        .prefix("mailbox-attachment-")
        .tempdir()
        .map_err(|error| save_io(&error))?;
    let saved = save_to(request, SaveTarget::Directory(directory.path().to_owned())).await?;
    if !attachment_can_open(&saved.filename) {
        return Err(attachment_unavailable("UNSAFE_ATTACHMENT_TYPE"));
    }
    Ok(PreparedAttachment {
        path: PathBuf::from(saved.path),
        _directory: directory,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn attachment_open_rejects_executable_extensions() {
        assert!(attachment_can_open("report.v2.PDF"));
        for name in [
            "report.pdf.exe",
            "report.url",
            "report.lnk",
            "report.docm",
            "report.svg",
        ] {
            assert!(!attachment_can_open(name));
        }
    }

    #[test]
    fn explicit_attachment_destination_never_clobbers_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("selected.txt");
        let target = SaveTarget::Exact(path.clone());
        std::fs::write(&path, "original").unwrap();
        let mut staged = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
        staged.write_all(b"decoded").unwrap();
        assert!(publish_to(&target, directory.path(), "remote.txt", staged).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
    }

    #[test]
    fn attachment_destinations_publish_into_the_selected_or_owned_directory() {
        let directory = tempfile::tempdir().unwrap();
        let custom = directory.path().join("chosen-name.txt");
        for (target, expected) in [
            (SaveTarget::Exact(custom.clone()), custom),
            (
                SaveTarget::Directory(directory.path().to_owned()),
                directory.path().join("mail-name.txt"),
            ),
        ] {
            let mut staged = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
            staged.write_all(b"decoded").unwrap();
            let path = publish_to(&target, directory.path(), "mail-name.txt", staged).unwrap();
            assert_eq!(path, expected);
            assert_eq!(std::fs::read(path).unwrap(), b"decoded");
        }
    }
}
