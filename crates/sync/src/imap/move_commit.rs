use super::*;

/// 仅在网络MOVE成功后调用；本地失败不能使整段MOVE重新执行。
pub(super) fn finalize_remote_move(
    store: &Arc<Mutex<MailboxStore>>,
    account: AccountId,
    message: MessageId,
    target: mailbox_core::FolderId,
    outcome: &ImapMoveOutcome,
) -> AppResult<()> {
    commit_move(store, account, message, target, outcome).map_err(|_| {
        mailbox_backends::imap::imap_write_outcome_unknown("MOVE completed; local commit failed")
    })
}

fn commit_move(
    store: &Arc<Mutex<MailboxStore>>,
    account: AccountId,
    message: MessageId,
    target: mailbox_core::FolderId,
    outcome: &ImapMoveOutcome,
) -> AppResult<()> {
    let store = lock_store(store)?;
    store.move_message_to_folder(message, target)?;
    if let (Some(new_uid), Some(uid_validity)) = (outcome.new_uid, outcome.uid_validity)
        && let Ok(uid) = u32::try_from(new_uid)
        && uid > 0
    {
        store.upsert_imap_message_uid(&ImapMessageUid {
            account_id: account,
            folder_id: target,
            message_id: message,
            uid_validity,
            uid,
        })?;
    } else {
        store.delete_imap_message_uid(message)?;
    }
    Ok(())
}
