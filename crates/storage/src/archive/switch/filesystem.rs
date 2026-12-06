use super::*;
use std::io::Write as _;

pub(super) fn read_state(root: &Path) -> Result<Option<Switch>, String> {
    let path = root.join(JOURNAL);
    if !regular_file(&path)? {
        return Ok(None);
    }
    let state: Switch = serde_json::from_reader(File::open(path).map_err(io_error)?)
        .map_err(|_| "无法识别存量切换记录。")?;
    if state.version != 1
        || state.id.is_nil()
        || state.next_key.is_nil()
        || state.id == state.next_key
    {
        return Err("存量切换记录有无效版本或凭据引用。".to_owned());
    }
    Ok(Some(state))
}

pub(super) fn save_state(root: &Path, state: &Switch) -> Result<(), String> {
    let path = root.join(JOURNAL);
    regular_file(&path)?;
    let mut temp = tempfile::NamedTempFile::new_in(root).map_err(io_error)?;
    serde_json::to_writer(&mut temp, state).map_err(|_| "无法编码存量切换记录。")?;
    temp.flush()
        .and_then(|()| temp.as_file().sync_all())
        .map_err(io_error)?;
    temp.persist(path).map_err(|error| io_error(error.error))?;
    Ok(())
}

pub(super) fn require_directory(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(io_error)?;
    if is_indirection(&meta) || !meta.is_dir() {
        return Err("切换路径必须是本地物理目录。".to_owned());
    }
    Ok(())
}

pub(super) fn case_dir(root: &Path, id: Uuid) -> Result<PathBuf, String> {
    let history = root.join(HISTORY);
    ensure_directory(&history)?;
    let case = history.join(id.to_string());
    ensure_directory(&case)?;
    Ok(case)
}

fn ensure_directory(path: &Path) -> Result<(), String> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => require_directory(path),
        Err(error) => Err(io_error(error)),
    }
}

pub(super) fn data_present(root: &Path, name: &str) -> Result<bool, String> {
    let path = root.join(name);
    if name != "blobs" {
        return regular_file(&path);
    }
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_dir() && !is_indirection(&meta) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Ok(_) => Err("切换目录含重解析点或无效 blob 路径。".to_owned()),
        Err(error) => Err(io_error(error)),
    }
}

pub(super) fn entries(root: &Path) -> Result<[bool; 5], String> {
    let mut presence = [false; 5];
    for (index, name) in DATA.iter().enumerate() {
        presence[index] = data_present(root, name)?;
    }
    Ok(presence)
}

pub(super) fn confirm_profile(
    root: &Path,
    expected: &str,
    expected_entries: [bool; 5],
) -> Result<BTreeMap<String, FileDigest>, String> {
    let files = inventory(root, false)?;
    if entries(root)? != expected_entries || fingerprint(&files)? != expected {
        return Err("资料文件与切换指纹不符，保留原件和回滚目录。".to_owned());
    }
    Ok(files)
}

pub(super) fn move_entry(source: &Path, destination: &Path, name: &str) -> Result<(), String> {
    if !data_present(source, name)? || data_present(destination, name)? {
        return Err(format!("无法安全移动 {name}，源文件缺失或目标已存在。"));
    }
    fs::rename(source.join(name), destination.join(name)).map_err(io_error)?;
    #[cfg(test)]
    super::tests::after_move()?;
    Ok(())
}
