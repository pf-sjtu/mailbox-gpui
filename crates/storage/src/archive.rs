//! 离线备份、校验与异目录恢复。

use crate::AppSecretStore;
use crate::{MailboxStore, StorageHealth};
use mailbox_core::{AppPaths, SecretStore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

const MANIFEST: &str = "mailbox-backup.json";
const BACKUP_COMPLETE: &str = "mailbox-backup.complete";
const RESTORE_COMPLETE: &str = "mailbox-restore.complete";
const DATABASE: &str = "mailbox.sqlite";
const WAL: &str = "mailbox.sqlite-wal";
const SETTINGS: &str = "settings.json";
const ENCRYPTION_SWITCH_JOURNAL: &str = "storage-encryption-switch.json";

mod encryption_migration;
mod recovery;
#[cfg(feature = "sqlcipher")]
mod switch;
pub use encryption_migration::migrate_storage_encryption_from_offline_copy;
pub use encryption_migration::restore_storage_encryption_migration;
pub use recovery::recover_storage_backup_from_offline_copy;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileDigest {
    bytes: u64,
    sha256: String,
}

#[derive(Serialize, Deserialize)]
struct BackupManifest {
    version: u32,
    schema_version: u32,
    database_encrypted: bool,
    referenced_blobs: usize,
    files: BTreeMap<String, FileDigest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conversion_source_sha256: Option<String>,
}

/// 当前资料是否处于必须继续或回滚的离线加密切换。
///
/// # Errors
///
/// 切换记录无法可靠读取时返回错误，调用方应停止开库。
pub fn storage_encryption_switch_pending(root: &Path) -> Result<bool, String> {
    #[cfg(feature = "sqlcipher")]
    {
        switch::pending(root)
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        regular_file(&root.join(ENCRYPTION_SWITCH_JOURNAL))
    }
}

/// 运行活动资料的离线加密切换。只有开始切换时需要准备好的备份和目标口令。
///
/// # Errors
///
/// 活动实例、过期来源、无效凭据或无法安全继续时返回错误。
pub fn run_storage_encryption_switch(
    paths: &AppPaths,
    action: &str,
    archive: Option<&Path>,
    key: Option<&str>,
) -> Result<serde_json::Value, String> {
    #[cfg(feature = "sqlcipher")]
    {
        switch::run(&paths.config_dir(), action, archive, key, &AppSecretStore)
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (paths, action, archive, key);
        Err("SQLCIPHER_UNAVAILABLE: 当前构建不支持活动库切换。".to_owned())
    }
}

/// 捕获已退出应用的数据目录，在新目录写入备份与校验清单。
///
/// # Errors
///
/// 应用仍在运行、来源异常、目标存在或校验失败时返回错误。
pub fn create_storage_backup(paths: &AppPaths, destination: &Path) -> Result<(), String> {
    create_storage_backup_with_credentials(paths, destination, &AppSecretStore)
}

fn create_storage_backup_with_credentials(
    paths: &AppPaths,
    destination: &Path,
    credentials: &dyn SecretStore,
) -> Result<(), String> {
    let source = paths
        .config_dir()
        .canonicalize()
        .map_err(|error| format!("无法确认应用数据目录：{error}"))?;
    let destination = normalized_destination(destination)?;
    if destination.starts_with(&source) {
        return Err("请将备份存到应用数据目录之外。".to_owned());
    }
    let _lock = lock_backup_source(&source)?;
    if storage_encryption_switch_pending(&source)? {
        return Err("活动资料的加密切换未完成，无法创建备份。".to_owned());
    }
    capture_backup(&source, &destination, credentials)
}

fn lock_backup_source(source: &Path) -> Result<File, String> {
    let lock_path = source.join("runtime.lock");
    regular_file(&lock_path)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path)
        .map_err(io_error)?;
    lock.try_lock()
        .map_err(|_| "请从托盘退出 Mailbox，再运行离线备份。".to_owned())?;
    Ok(lock)
}

fn capture_backup(
    source: &Path,
    destination: &Path,
    credentials: &dyn SecretStore,
) -> Result<(), String> {
    recovery::require_no_unfinished_transaction(source)?;
    if !regular_file(&source.join(DATABASE))? {
        return Err("应用数据目录没有可备份的数据库。".to_owned());
    }
    let files = inventory(source, false)?;
    fs::create_dir(destination).map_err(io_error)?;
    copy_files(source, destination, &files)?;
    if inventory(destination, true)? != files {
        return Err("备份文件校验失败，目录尚未完成。".to_owned());
    }
    let report = inspect_backup_database(destination, credentials)?;
    validate_health(&report)?;
    publish_backup(destination, files, &report, None)
}

fn publish_backup(
    destination: &Path,
    files: BTreeMap<String, FileDigest>,
    report: &StorageHealth,
    conversion_source_sha256: Option<String>,
) -> Result<(), String> {
    let manifest = BackupManifest {
        version: 1,
        schema_version: report.schema_version,
        database_encrypted: !MailboxStore::looks_like_plaintext_sqlite(destination.join(DATABASE)),
        referenced_blobs: report.referenced_blobs,
        files,
        conversion_source_sha256,
    };
    let mut manifest_file = create_file(&destination.join(MANIFEST))?;
    serde_json::to_writer_pretty(&mut manifest_file, &manifest)
        .map_err(|error| error.to_string())?;
    manifest_file.sync_all().map_err(io_error)?;
    // 以独占创建的完成标记发布备份。任一步中断或失败都留在未完成状态。
    create_file(&destination.join(BACKUP_COMPLETE))?
        .sync_all()
        .map_err(io_error)
}

fn normalized_destination(destination: &Path) -> Result<PathBuf, String> {
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = parent
        .canonicalize()
        .map_err(|error| format!("无法确认目标父目录：{error}"))?;
    let name = destination
        .file_name()
        .ok_or_else(|| "请指定新的备份目录名。".to_owned())?;
    Ok(parent.join(name))
}

fn copy_files(
    source: &Path,
    destination: &Path,
    files: &BTreeMap<String, FileDigest>,
) -> Result<(), String> {
    for path in files.keys() {
        let target = destination.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        let mut input = File::open(source.join(path)).map_err(io_error)?;
        let mut copied = create_file(&target)?;
        io::copy(&mut input, &mut copied).map_err(|error| format!("无法复制备份文件：{error}"))?;
        copied.sync_all().map_err(io_error)?;
    }
    Ok(())
}

/// 校验备份并恢复到一个全新的非活动数据目录。
///
/// # Errors
///
/// 备份校验失败、路径冲突或目标无法创建时返回错误。
pub fn restore_storage_backup(
    archive: &Path,
    destination: &Path,
    active: &Path,
) -> Result<(), String> {
    let manifest = verify_backup(archive, &AppSecretStore)?;
    restore_from_manifest(archive, destination, active, &manifest.files)
}

fn restore_from_manifest(
    archive: &Path,
    destination: &Path,
    active: &Path,
    files: &BTreeMap<String, FileDigest>,
) -> Result<(), String> {
    let destination = normalized_destination(destination)?;
    let active = match active.canonicalize() {
        Ok(path) => Some(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            normalized_destination(active).ok()
        }
        Err(error) => return Err(io_error(error)),
    };
    if active.is_some_and(|active| destination.starts_with(active))
        || destination.starts_with(archive.canonicalize().map_err(io_error)?)
    {
        return Err("恢复目录必须位于备份和当前应用数据目录之外。".to_owned());
    }
    restore_verified_files(archive, &destination, files)
}

fn restore_verified_files(
    archive: &Path,
    destination: &Path,
    files: &BTreeMap<String, FileDigest>,
) -> Result<(), String> {
    fs::create_dir(destination).map_err(io_error)?;
    copy_files(archive, destination, files)?;
    if &inventory(destination, false)? != files {
        return Err("恢复文件校验失败。请保留原备份。".to_owned());
    }
    create_file(&destination.join(RESTORE_COMPLETE))?
        .sync_all()
        .map_err(io_error)
}

/// 验证备份的内容、数据库和 blob 引用，返回 schema 与文件数。
///
/// # Errors
///
/// 文件校验失败、数据库不可读或缺少解密口令时返回错误。
pub fn verify_storage_backup(root: &Path) -> Result<(u32, usize), String> {
    let manifest = verify_backup(root, &AppSecretStore)?;
    Ok((manifest.schema_version, manifest.files.len()))
}

fn verify_backup(root: &Path, credentials: &dyn SecretStore) -> Result<BackupManifest, String> {
    if !regular_file(&root.join(MANIFEST))? || !regular_file(&root.join(BACKUP_COMPLETE))? {
        return Err("缺少备份清单，目录可能没有完成备份。".to_owned());
    }
    let manifest: BackupManifest =
        serde_json::from_reader(File::open(root.join(MANIFEST)).map_err(io_error)?)
            .map_err(|error| error.to_string())?;
    if manifest.version != 1 {
        return Err("此版本无法识别备份清单。".to_owned());
    }
    if inventory(root, true)? != manifest.files {
        return Err("备份文件的集合、长度或 SHA-256 不符。".to_owned());
    }
    let report = inspect_backup_database(root, credentials)?;
    validate_health(&report)?;
    if manifest.schema_version != report.schema_version
        || manifest.referenced_blobs != report.referenced_blobs
        || manifest.database_encrypted
            == MailboxStore::looks_like_plaintext_sqlite(root.join(DATABASE))
    {
        return Err("备份清单与数据库元数据不符。".to_owned());
    }
    Ok(manifest)
}

fn inspect_backup_database(
    root: &Path,
    credentials: &dyn SecretStore,
) -> Result<StorageHealth, String> {
    // WAL 读取可能创建 SHM。只在临时目录打开数据库，保留备份字节不变。
    let temp = tempfile::tempdir().map_err(io_error)?;
    for name in [DATABASE, WAL, SETTINGS] {
        let file = root.join(name);
        if regular_file(&file)? {
            fs::copy(file, temp.path().join(name)).map_err(io_error)?;
        }
    }
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open_app_database_read_only_with_credentials(&paths, credentials)
        .map_err(|error| error.to_string())?;
    store
        .storage_health(&root.join("blobs"), usize::MAX)
        .map_err(|error| error.to_string())
}

fn validate_health(report: &StorageHealth) -> Result<(), String> {
    if report.missing_blobs > 0
        || report.unsafe_blob_paths > 0
        || report.foreign_key_violations > 0
        || report.search_mismatched_rows > 0
    {
        return Err(format!(
            "备份一致性校验失败：缺失文件 {}，不安全路径 {}，外键违规 {}，FTS 映射错配 {}。",
            report.missing_blobs,
            report.unsafe_blob_paths,
            report.foreign_key_violations,
            report.search_mismatched_rows
        ));
    }
    Ok(())
}

fn inventory(root: &Path, strict: bool) -> Result<BTreeMap<String, FileDigest>, String> {
    let mut files = BTreeMap::new();
    if strict {
        for entry in fs::read_dir(root).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            if ![DATABASE, WAL, SETTINGS, MANIFEST, BACKUP_COMPLETE, "blobs"]
                .iter()
                .any(|name| entry.file_name() == *name)
            {
                return Err("备份目录含有清单范围以外的文件。".to_owned());
            }
        }
    }
    for name in [DATABASE, WAL, SETTINGS] {
        let file = root.join(name);
        if regular_file(&file)? {
            files.insert(name.to_owned(), digest(&file)?);
        }
    }
    if !files.contains_key(DATABASE) {
        return Err("备份目录缺少数据库文件。".to_owned());
    }
    let blob_dir = root.join("blobs");
    let mut directories: Vec<PathBuf> = if blob_dir.try_exists().map_err(io_error)? {
        vec![blob_dir]
    } else {
        Vec::new()
    };
    while let Some(directory) = directories.pop() {
        let metadata = fs::symlink_metadata(&directory).map_err(io_error)?;
        if !metadata.is_dir() || is_indirection(&metadata) {
            return Err("拒绝备份符号链接或非目录的 blob 路径。".to_owned());
        }
        for entry in fs::read_dir(directory).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).map_err(io_error)?;
            if is_indirection(&metadata) {
                return Err("拒绝备份符号链接或重解析点。".to_owned());
            }
            if metadata.is_dir() {
                directories.push(path);
            } else if metadata.is_file() {
                let relative = path
                    .strip_prefix(root)
                    .map_err(|error| error.to_string())?
                    .to_str()
                    .ok_or_else(|| "备份文件名无法表示为 UTF-8。".to_owned())?
                    .replace('\\', "/");
                files.insert(relative, digest(&path)?);
            } else {
                return Err("拒绝备份符号链接或特殊文件。".to_owned());
            }
        }
    }
    Ok(files)
}

fn regular_file(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() && !is_indirection(&metadata) => Ok(true),
        Ok(_) => Err("备份数据路径包含符号链接、目录或特殊文件。".to_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io_error(error)),
    }
}

fn require_no_pending_onboarding(source: &Path) -> Result<(), String> {
    let directory = source.join("account_onboarding");
    match fs::symlink_metadata(&directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io_error(error)),
        Ok(metadata) if !metadata.is_dir() || is_indirection(&metadata) => {
            return Err("账户接入恢复路径必须是物理目录。".to_owned());
        }
        Ok(_) => {}
    }
    for entry in fs::read_dir(directory).map_err(io_error)? {
        let path = entry.map_err(io_error)?.path();
        if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        {
            return Err("来源含未完成账户接入。请先继续或中止接入，再重新备份。".to_owned());
        }
    }
    Ok(())
}

fn create_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(io_error)
}

#[cfg(windows)]
fn is_indirection(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_indirection(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn digest(path: &Path) -> Result<FileDigest, String> {
    let mut file = File::open(path).map_err(io_error)?;
    let mut buffer = vec![0; 64 * 1024];
    let mut hasher = Sha256::new();
    let mut bytes = 0u64;
    loop {
        let read = file.read(&mut buffer).map_err(io_error)?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        hasher.update(&buffer[..read]);
    }
    let mut sha256 = String::with_capacity(64);
    for byte in hasher.finalize() {
        let _ = write!(sha256, "{byte:02x}");
    }
    Ok(FileDigest { bytes, sha256 })
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "用作 std::io::Result::map_err 的转换函数"
)]
fn io_error(error: io::Error) -> String {
    error.to_string()
}

#[cfg(all(test, feature = "sqlcipher"))]
mod encrypted_archive_tests;

#[cfg(test)]
mod tests;
