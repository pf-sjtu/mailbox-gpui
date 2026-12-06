use mailbox_core::AppPaths;
use mailbox_storage::{
    migrate_storage_encryption_from_offline_copy, restore_storage_encryption_migration,
};
use serde::Deserialize;
use std::{
    ffi::{OsStr, OsString},
    io::Read as _,
    path::Path,
};

const MAX_CREDENTIAL_INPUT_BYTES: u64 = 16_384;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Keys {
    source_passphrase: Option<String>,
    destination_passphrase: Option<String>,
}

fn read_keys() -> Result<Keys, String> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(MAX_CREDENTIAL_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取迁移口令输入。")?;
    if bytes.len() as u64 > MAX_CREDENTIAL_INPUT_BYTES {
        return Err("迁移口令输入超出大小限制。".to_owned());
    }
    serde_json::from_slice(&bytes).map_err(|_| "无法识别迁移口令输入。".to_owned())
}

pub(super) fn run(command: &str, mut args: impl Iterator<Item = OsString>) -> i32 {
    let result = match (args.next(), args.next(), args.next(), args.next()) {
        (Some(source), Some(destination), Some(mode), None)
            if command == "--storage-encryption-prepare" =>
        {
            prepare(Path::new(&source), Path::new(&destination), &mode)
        }
        (Some(source), Some(destination), None, None)
            if command == "--storage-encryption-restore" =>
        {
            restore(Path::new(&source), Path::new(&destination))
        }
        _ => Err("请提供离线来源、新目标目录及转换目标状态。".to_owned()),
    };
    report(result)
}

pub(super) fn run_switch(mut args: impl Iterator<Item = OsString>) -> i32 {
    let action = args.next();
    let archive = args.next();
    let result = (|| {
        let action = action
            .as_deref()
            .and_then(OsStr::to_str)
            .ok_or("请提供离线切换动作。")?;
        if args.next().is_some()
            || (action == "activate") != archive.is_some()
            || !matches!(
                action,
                "activate" | "resume" | "rollback" | "finish" | "status"
            )
        {
            return Err("用法为 activate <备份>、resume、rollback、finish 或 status。".into());
        }
        let key = if action == "activate" {
            let keys = read_keys()?;
            if keys.source_passphrase.is_some() {
                return Err("应用切换只输入候选的目标口令。".into());
            }
            keys.destination_passphrase
        } else {
            None
        };
        let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
        mailbox_storage::run_storage_encryption_switch(
            &paths,
            action,
            archive.as_deref().map(Path::new),
            key.as_deref(),
        )
    })();
    report(result)
}

fn report(result: Result<serde_json::Value, String>) -> i32 {
    match result {
        Ok(result) => {
            println!("{result}");
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn prepare(source: &Path, destination: &Path, mode: &OsStr) -> Result<serde_json::Value, String> {
    let encrypt = match mode.to_str() {
        Some("encrypted") => true,
        Some("plaintext") => false,
        _ => return Err("目标状态必须为 encrypted 或 plaintext。".to_owned()),
    };
    let keys = read_keys()?;
    if keys.destination_passphrase.is_some() != encrypt {
        return Err("目标状态与所提供的新口令不一致。".to_owned());
    }
    let active = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let (schema_version, files) = migrate_storage_encryption_from_offline_copy(
        source,
        destination,
        &active.config_dir(),
        keys.source_passphrase.as_deref(),
        keys.destination_passphrase.as_deref(),
    )?;
    Ok(serde_json::json!({
        "status": "verified",
        "schema_version": schema_version,
        "files": files,
        "encrypted": encrypt,
    }))
}

fn restore(source: &Path, destination: &Path) -> Result<serde_json::Value, String> {
    let keys = read_keys()?;
    if keys.destination_passphrase.is_some() {
        return Err("异目录恢复只需输入备份口令。".to_owned());
    }
    let active = AppPaths::default_paths().map_err(|error| error.to_string())?;
    restore_storage_encryption_migration(
        source,
        destination,
        &active.config_dir(),
        keys.source_passphrase.as_deref(),
    )?;
    Ok(serde_json::json!({ "status": "restored" }))
}
