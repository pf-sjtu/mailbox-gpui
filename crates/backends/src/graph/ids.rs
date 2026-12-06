use super::*;

/// 由 Graph 文件夹 remote id 派生稳定本地 `FolderId`。
#[must_use]
pub fn graph_folder_id(account_id: AccountId, remote_id: &str) -> FolderId {
    Uuid::new_v5(
        &GRAPH_NAMESPACE,
        format!("folder:{account_id}:{remote_id}").as_bytes(),
    )
}

/// 由 Graph 邮件 remote id 派生稳定本地 `MessageId`。
#[must_use]
pub fn graph_message_id(account_id: AccountId, remote_id: &str) -> MessageId {
    Uuid::new_v5(
        &GRAPH_NAMESPACE,
        format!("message:{account_id}:{remote_id}").as_bytes(),
    )
}

/// 识别 Graph 知名文件夹（按 id 与显示名启发式）。
#[must_use]
pub fn graph_well_known_special_use(remote_id: &str, name: &str) -> Option<SpecialUse> {
    let well_known = mailbox_core::well_known_folder_role(remote_id);
    well_known.or_else(|| mailbox_core::special_use_from_exact_mailbox_name(name))
}

pub(crate) fn graph_requires_id_map(code: &str) -> AppError {
    AppError::Validation {
        code: code.to_owned(),
        message: "graph backend requires local-to-remote id mapping (parallel to jmap_message_ids)"
            .to_owned(),
    }
}
