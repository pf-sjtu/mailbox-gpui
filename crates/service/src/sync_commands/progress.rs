use super::*;

pub(crate) fn emit_sync_progress(app: Option<&AppHost>, mut event: SyncProgressEventDto) {
    if let Ok(account) = Uuid::parse_str(&event.account_id) {
        crate::runtime::diagnostic_stage(account, &event.phase);
    }
    crate::runtime::progress(&event.phase, event.inserted_so_far);
    let Some(app) = app else {
        return;
    };
    event.run_id = crate::runtime::current_run_id();
    app.emit(crate::platform::AppEvent::SyncProgress(event));
}

/// 例行同步跳过机器/临时/不可选夹（`Out-<UUID>` / `tmpaliases.*` / UUID 名等）。
///
/// **不**跳过 Junk/Trash：垃圾箱常有验证码与误伤邮件，跳过会导致侧栏有夹、列表恒空。
/// Junk/Trash 的性能护栏在同步后的对账阶段（`skip_reconcile`），而非整夹不拉信封。
pub(crate) fn should_skip_routine_folder_sync(folder: &Folder) -> bool {
    let name = folder.name.trim();
    let path = folder.path.trim();
    // Outlook 临时 Out- 夹、临时邮箱别名
    if name.starts_with("tmpaliases.") || path.starts_with("tmpaliases.") {
        return true;
    }
    if name.starts_with("Out-") || path.starts_with("Out-") {
        return true;
    }
    // UUID 形杂项（与前端 isMachineFolder 对齐）
    if is_uuid_like_folder_name(name) {
        return true;
    }
    // QQ「其他文件夹」父节点等：不可选或无 UID 元数据，EXAMINE/SEARCH 极慢无收益
    if name == "其他文件夹" || path == "&UXZO1mWHTvZZOQ-" {
        return true;
    }
    false
}

pub(crate) fn is_uuid_like_folder_name(name: &str) -> bool {
    // 8-4-4-4-12 hex，或 Out- 前缀已处理；纯 UUID 名
    let s = name.trim();
    if s.len() < 32 {
        return false;
    }
    let hexish = |c: char| c.is_ascii_hexdigit() || c == '-';
    s.chars().all(hexish) && s.chars().filter(|c| *c == '-').count() >= 4
}
