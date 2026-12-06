use super::*;

pub(crate) fn validate_pop3_command(command: &str) -> AppResult<()> {
    if command.contains('\r') || command.contains('\n') {
        return Err(AppError::validation(
            "POP3_COMMAND_INVALID",
            "pop3 command must not contain line breaks",
        ));
    }
    Ok(())
}

pub(crate) fn validate_pop3_folder(folder_id: FolderId, inbox_id: FolderId) -> AppResult<()> {
    if folder_id == inbox_id {
        Ok(())
    } else {
        Err(AppError::validation(
            "POP3_FOLDER_UNSUPPORTED",
            "pop3 backend only exposes a synthetic inbox folder",
        ))
    }
}

pub(crate) fn pop3_inbox_folder(account_id: AccountId, folder_id: FolderId) -> Folder {
    Folder {
        id: folder_id,
        account_id,
        name: "Inbox".to_owned(),
        path: POP3_INBOX_PATH.to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    }
}

pub(crate) fn pop3_inbox_id(account_id: AccountId) -> FolderId {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("mailbox:pop3:{account_id}:inbox").as_bytes(),
    )
}

pub(crate) fn pop3_message_id(account_id: AccountId, folder_id: FolderId, uidl: &str) -> MessageId {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("mailbox:pop3:{account_id}:{folder_id}:{uidl}").as_bytes(),
    )
}
