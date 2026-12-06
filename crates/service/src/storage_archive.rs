//! 离线备份入口与只读库健康检查。

use mailbox_core::{AppConfig, AppPaths};
use mailbox_storage::{
    MailboxStore, StorageHealth, create_storage_backup, recover_storage_backup_from_offline_copy,
    restore_storage_backup, verify_storage_backup,
};
use serde::Serialize;
use std::path::Path;
mod encryption;
#[cfg(test)]
mod tests;

/// 存储健康数据。
#[derive(Debug, Serialize)]
pub struct StorageHealthDto {
    /// 检查。
    #[serde(flatten)]
    pub check: StorageHealth,
    /// 缓存预算字节。
    pub cache_budget_bytes: u64,
}

/// 检查存储健康。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn storage_health_check() -> Result<StorageHealthDto, String> {
    crate::require_app_unlocked()?;
    crate::platform::spawn_blocking(|| {
        let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
        let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
        let store =
            MailboxStore::open_app_database_read_only(&paths).map_err(|error| error.to_string())?;
        let check = store
            .storage_health(&paths.blob_dir(), 200_000)
            .map_err(|error| error.to_string())?;
        crate::require_app_unlocked()?;
        Ok(StorageHealthDto {
            check,
            cache_budget_bytes: config.storage.body_cache_max_bytes,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

pub(crate) fn run_cli(mut args: impl Iterator<Item = std::ffi::OsString>) -> Option<i32> {
    let command = args.next()?;
    let command = command.to_str()?;
    if matches!(
        command,
        "--storage-encryption-prepare" | "--storage-encryption-restore"
    ) {
        return Some(encryption::run(command, args));
    }
    if command == "--storage-encryption-switch" {
        return Some(encryption::run_switch(args));
    }
    if !matches!(
        command,
        "--storage-backup"
            | "--storage-backup-verify"
            | "--storage-backup-restore"
            | "--storage-backup-recover-legacy-identities"
    ) {
        return None;
    }
    let result = match (args.next(), args.next(), args.next()) {
        (Some(source), Some(destination), None)
            if command == "--storage-backup-recover-legacy-identities" =>
        {
            let paths = AppPaths::default_paths().map_err(|error| error.to_string());
            paths
                .and_then(|paths| {
                    recover_storage_backup_from_offline_copy(
                        Path::new(&source),
                        Path::new(&destination),
                        &paths.config_dir(),
                    )
                })
                .map(|()| {
                    println!(
                        "离线副本已保全，恢复备份和异目录复验已完成：{}",
                        Path::new(&destination).display()
                    );
                })
        }
        (Some(path), Some(destination), None) if command == "--storage-backup-restore" => {
            run_restore(Path::new(&path), Path::new(&destination))
        }
        (Some(path), None, None) => run_command(command, Path::new(&path)),
        _ => Err("请提供备份目录。异目录恢复还需要一个尚不存在的目标目录。".to_owned()),
    };
    if let Err(error) = result {
        eprintln!("{error}");
        return Some(1);
    }
    Some(0)
}

pub(crate) fn ensure_startup_storage_ready() -> Result<(), String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    if mailbox_storage::storage_encryption_switch_pending(&paths.config_dir())? {
        return Err(
            "资料加密切换未完成。请运行 --storage-encryption-switch status 并继续或回滚。"
                .to_owned(),
        );
    }
    Ok(())
}

fn run_command(command: &str, path: &Path) -> Result<(), String> {
    match command {
        "--storage-backup" => {
            let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
            create_storage_backup(&paths, path)?;
            println!("备份已创建并验证：{}", path.display());
        }
        "--storage-backup-verify" => {
            let (schema, files) = verify_storage_backup(path)?;
            println!("备份校验通过，schema {schema}，{files} 个文件。");
        }
        _ => return Err("未知的备份命令。".to_owned()),
    }
    Ok(())
}

fn run_restore(archive: &Path, destination: &Path) -> Result<(), String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    restore_storage_backup(archive, destination, &paths.config_dir())?;
    println!("已恢复到新的数据目录：{}", destination.display());
    Ok(())
}
