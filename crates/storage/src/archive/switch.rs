use super::encryption_migration::conversion::{OfflineKey, verify_blob_payloads};
use super::*;
use mailbox_core::{CredentialKind, CredentialTarget};
use uuid::Uuid;

const JOURNAL: &str = ENCRYPTION_SWITCH_JOURNAL;
const HISTORY: &str = "storage-encryption-history";
const DATA: [&str; 5] = [DATABASE, WAL, "mailbox.sqlite-shm", SETTINGS, "blobs"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Preparing,
    Applying,
    Activated,
    RollingBack,
    RolledBack,
    Finishing,
}

#[derive(Debug, Serialize, Deserialize)]
struct Switch {
    version: u32,
    id: Uuid,
    next_key: Uuid,
    phase: Phase,
    original: String,
    target: String,
    original_entries: [bool; 5],
    target_entries: [bool; 5],
    has_old_key: bool,
    has_new_key: bool,
}

fn start(
    root: &Path,
    archive: &Path,
    new_key: Option<&str>,
    credentials: &dyn SecretStore,
) -> Result<Switch, String> {
    if read_state(root)?.is_some() {
        return Err("已有存量切换记录。请先恢复或结束该记录。".to_owned());
    }
    super::recovery::require_no_unfinished_transaction(root)?;
    let archive = archive.canonicalize().map_err(io_error)?;
    if super::recovery::paths_overlap(root, &archive) {
        return Err("候选备份必须位于活动资料目录之外。".to_owned());
    }
    let old_key = get_key(credentials, &active_key())?;
    let original_files = inventory(root, false)?;
    let original = fingerprint(&original_files)?;
    let manifest = verify_backup(&archive, &OfflineKey(new_key))?;
    if manifest.conversion_source_sha256.as_deref() != Some(&original)
        || manifest.database_encrypted != new_key.is_some()
    {
        return Err("候选与活动资料来源不一致，或目标口令与加密状态不符。".to_owned());
    }
    let settings = mailbox_core::AppConfig::load_from_paths(&AppPaths::from_config_dir(&archive))
        .map_err(|error| error.to_string())?;
    let (plain_blobs, encrypted_blobs) =
        crate::BlobStore::encryption_inventory(&archive.join("blobs"))
            .map_err(|error| error.to_string())?;
    if settings.database_encryption.enabled != manifest.database_encrypted
        || if manifest.database_encrypted {
            plain_blobs > 0
        } else {
            encrypted_blobs > 0
        }
    {
        return Err("候选设置和 blob 的加密状态必须与目标数据库一致。".to_owned());
    }
    validate_current(root, &original_files, old_key.as_deref())?;
    verify_blob_payloads(&archive, &manifest.files, new_key)?;
    let mut state = Switch {
        version: 1,
        id: Uuid::new_v4(),
        next_key: Uuid::new_v4(),
        phase: Phase::Preparing,
        original,
        target: fingerprint(&manifest.files)?,
        original_entries: entries(root)?,
        target_entries: [false; 5],
        has_old_key: old_key.is_some(),
        has_new_key: new_key.is_some(),
    };
    save_state(root, &state)?;
    let case = case_dir(root, state.id)?;
    let next = case.join("next");
    fs::create_dir(&next).map_err(io_error)?;
    fs::create_dir(case.join("previous")).map_err(io_error)?;
    copy_files(&archive, &next, &manifest.files)?;
    if inventory(&next, false)? != manifest.files || inventory(root, false)? != original_files {
        return Err("切换暂存的文件与验证结果不符。请先回滚。".to_owned());
    }
    set_key(credentials, &staged_key(state.id), old_key.as_deref())?;
    set_key(credentials, &staged_key(state.next_key), new_key)?;
    state.target_entries = entries(&next)?;
    state.phase = Phase::Applying;
    save_state(root, &state)?;
    apply(root, &case, state, credentials)
}

fn validate_current(
    root: &Path,
    files: &BTreeMap<String, FileDigest>,
    key: Option<&str>,
) -> Result<(), String> {
    validate_health(&inspect_backup_database(root, &OfflineKey(key))?)?;
    verify_blob_payloads(root, files, key)
}

fn staged_key(id: Uuid) -> CredentialTarget {
    CredentialTarget::new(id, CredentialKind::DbPassphrase)
}

fn get_key(
    credentials: &dyn SecretStore,
    key: &CredentialTarget,
) -> Result<Option<String>, String> {
    credentials
        .get_secret(key)
        .map_err(|_| "无法读取切换凭据。".to_owned())
}

fn load_staged_key(
    credentials: &dyn SecretStore,
    id: Uuid,
    expected: bool,
) -> Result<Option<String>, String> {
    let secret = get_key(credentials, &staged_key(id))?;
    if secret.is_some() != expected {
        return Err("切换凭据缺失或状态异常，活动资料仍被保护。".to_owned());
    }
    Ok(secret)
}

fn set_key(
    credentials: &dyn SecretStore,
    target: &CredentialTarget,
    value: Option<&str>,
) -> Result<(), String> {
    if let Some(value) = value {
        credentials.set_secret(target, value)
    } else {
        credentials.delete_secret(target).map(|_| ())
    }
    .map_err(|_| "无法写入切换凭据。".to_owned())?;
    if get_key(credentials, target)?.as_deref() != value {
        return Err("切换凭据写入后复核不一致。".to_owned());
    }
    Ok(())
}

fn apply(
    root: &Path,
    case: &Path,
    mut state: Switch,
    credentials: &dyn SecretStore,
) -> Result<Switch, String> {
    let old_key = load_staged_key(credentials, state.id, state.has_old_key)?;
    let next_key = load_staged_key(credentials, state.next_key, state.has_new_key)?;
    let permitted_keys = [old_key.as_deref(), next_key.as_deref()];
    require_active_key(credentials, &permitted_keys)?;
    let previous = case.join("previous");
    let next = case.join("next");
    require_directory(&previous)?;
    require_directory(&next)?;
    for (index, name) in DATA.iter().enumerate() {
        if state.original_entries[index] && !data_present(&previous, name)? {
            move_entry(root, &previous, name)?;
        }
        if state.target_entries[index] && data_present(&next, name)? {
            move_entry(&next, root, name)?;
        }
    }
    let current = confirm_profile(root, &state.target, state.target_entries)?;
    let original = confirm_profile(&previous, &state.original, state.original_entries)?;
    validate_current(&previous, &original, old_key.as_deref())?;
    validate_current(root, &current, next_key.as_deref())?;
    require_active_key(credentials, &permitted_keys)?;
    set_key(credentials, &active_key(), next_key.as_deref())?;
    state.phase = Phase::Activated;
    save_state(root, &state)?;
    Ok(state)
}

fn rollback(root: &Path, credentials: &dyn SecretStore) -> Result<Switch, String> {
    let mut state = read_state(root)?.ok_or("没有可回滚的切换记录。")?;
    match state.phase {
        Phase::Preparing => {
            let files = confirm_profile(root, &state.original, state.original_entries)?;
            validate_current(
                root,
                &files,
                get_key(credentials, &active_key())?.as_deref(),
            )?;
        }
        Phase::Applying | Phase::Activated | Phase::RollingBack => {
            let old_key = load_staged_key(credentials, state.id, state.has_old_key)?;
            let next_key = load_staged_key(credentials, state.next_key, state.has_new_key)?;
            let permitted_keys = [old_key.as_deref(), next_key.as_deref()];
            require_active_key(credentials, &permitted_keys)?;
            if state.phase == Phase::Activated {
                confirm_profile(root, &state.target, state.target_entries)?;
                require_active_key(credentials, &[next_key.as_deref()])?;
            }
            state.phase = Phase::RollingBack;
            save_state(root, &state)?;
            let case = case_dir(root, state.id)?;
            reverse_files(root, &case, &state)?;
            let files = confirm_profile(root, &state.original, state.original_entries)?;
            validate_current(root, &files, old_key.as_deref())?;
            require_active_key(credentials, &permitted_keys)?;
            set_key(credentials, &active_key(), old_key.as_deref())?;
        }
        Phase::RolledBack => return Ok(state),
        Phase::Finishing => return Err("切换记录正在归档，不能再回滚。".to_owned()),
    }
    state.phase = Phase::RolledBack;
    save_state(root, &state)?;
    Ok(state)
}

fn require_active_key(
    credentials: &dyn SecretStore,
    permitted: &[Option<&str>],
) -> Result<(), String> {
    if !permitted.contains(&get_key(credentials, &active_key())?.as_deref()) {
        return Err("活动口令已变化，拒绝覆盖后来设置的凭据。".to_owned());
    }
    Ok(())
}

fn reverse_files(root: &Path, case: &Path, state: &Switch) -> Result<(), String> {
    let previous = case.join("previous");
    let next = case.join("next");
    require_directory(&previous)?;
    require_directory(&next)?;
    for (index, name) in DATA.iter().enumerate() {
        let saved = data_present(&previous, name)?;
        if (saved || !state.original_entries[index])
            && state.target_entries[index]
            && !data_present(&next, name)?
        {
            move_entry(root, &next, name)?;
        }
        if saved {
            move_entry(&previous, root, name)?;
        }
    }
    Ok(())
}

fn finish(root: &Path, credentials: &dyn SecretStore) -> Result<serde_json::Value, String> {
    let mut state = read_state(root)?.ok_or("没有可归档的切换记录。")?;
    if !matches!(
        state.phase,
        Phase::Activated | Phase::RolledBack | Phase::Finishing
    ) {
        return Err("文件切换尚未稳定，不能归档记录。".to_owned());
    }
    let case = case_dir(root, state.id)?;
    state.phase = Phase::Finishing;
    save_state(root, &state)?;
    set_key(credentials, &staged_key(state.id), None)?;
    set_key(credentials, &staged_key(state.next_key), None)?;
    move_entry(root, &case, JOURNAL)?;
    Ok(serde_json::json!({"phase": "finished", "case_id": state.id}))
}

pub(super) fn pending(root: &Path) -> Result<bool, String> {
    Ok(read_state(root)?.is_some_and(|state| {
        matches!(
            state.phase,
            Phase::Preparing | Phase::Applying | Phase::RollingBack
        )
    }))
}

pub(super) fn run(
    root: &Path,
    command: &str,
    archive: Option<&Path>,
    key: Option<&str>,
    credentials: &dyn SecretStore,
) -> Result<serde_json::Value, String> {
    if command == "status" {
        return Ok(match read_state(root)? {
            Some(state) => serde_json::json!({"phase": state.phase, "case_id": state.id}),
            None => serde_json::json!({"phase": "idle"}),
        });
    }
    require_directory(root)?;
    let root = &root.canonicalize().map_err(io_error)?;
    let _lock = lock_backup_source(root)?;
    let state = match command {
        "activate" => start(
            root,
            archive.ok_or("请提供已验证的迁移备份。")?,
            key,
            credentials,
        )?,
        "resume" => {
            let state = read_state(root)?.ok_or("没有可继续的切换记录。")?;
            match state.phase {
                Phase::Activated => state,
                Phase::Applying => apply(root, &case_dir(root, state.id)?, state, credentials)?,
                _ => return Err("当前切换不能继续应用，请先查看状态或回滚。".to_owned()),
            }
        }
        "rollback" => rollback(root, credentials)?,
        "finish" => return finish(root, credentials),
        _ => return Err("未知的离线切换动作。".to_owned()),
    };
    Ok(serde_json::json!({"phase": state.phase, "case_id": state.id}))
}

pub(super) fn fingerprint(files: &BTreeMap<String, FileDigest>) -> Result<String, String> {
    let encoded = serde_json::to_vec(files).map_err(|_| "无法计算切换指纹。")?;
    let mut hex = String::new();
    for byte in Sha256::digest(encoded) {
        write!(&mut hex, "{byte:02x}").map_err(|_| "无法编码切换指纹。")?;
    }
    Ok(hex)
}

fn active_key() -> CredentialTarget {
    CredentialTarget::new(Uuid::nil(), CredentialKind::DbPassphrase)
}

mod filesystem;
use filesystem::*;

#[cfg(test)]
mod tests;
