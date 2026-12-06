use super::*;
use tokio::io::{AsyncRead, AsyncWrite};

/// STORE 已确认，EXPUNGE 未确认。
pub const IMAP_EMPTY_MARKED_DELETED: &str = "IMAP_EMPTY_MARKED_DELETED";

pub(super) async fn copy_step<T>(
    session: &mut async_imap::Session<T>,
    uid: &str,
    target: &str,
) -> AppResult<()>
where
    T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    session
        .uid_copy(uid, target)
        .await
        .map_err(|error| imap_write_error("UID COPY", error))
}

pub(super) async fn append_step<T>(
    session: &mut async_imap::Session<T>,
    mailbox: &str,
    content: &[u8],
) -> AppResult<()>
where
    T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    session
        .append(mailbox, Some(r"(\Draft \Seen)"), None, content)
        .await
        .map_err(|error| imap_write_error("APPEND", error))
}

pub(super) async fn move_steps<T>(
    session: &mut async_imap::Session<T>,
    method: ImapMoveMethod,
    uid: &str,
    target: &str,
) -> AppResult<()>
where
    T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    match method {
        ImapMoveMethod::UidMove => session
            .uid_mv(uid, target)
            .await
            .map_err(|error| definite_move_rejection(imap_write_error("UID MOVE", error)))?,
        ImapMoveMethod::CopyUidExpunge => {
            copy_step(session, uid, target)
                .await
                .map_err(definite_move_rejection)?;
            // async-imap 的流式 STORE/EXPUNGE 可吞掉 tagged NO；必须检查最终完成状态。
            session
                .run_command_and_check_ok(format!("UID STORE {uid} +FLAGS.SILENT (\\Deleted)"))
                .await
                .map_err(|_| imap_write_outcome_unknown("MOVE COPY completed; UID STORE failed"))?;
            session
                .run_command_and_check_ok(format!("UID EXPUNGE {uid}"))
                .await
                .map_err(|_| {
                    imap_write_outcome_unknown("MOVE COPY completed; UID EXPUNGE failed")
                })?;
        }
    }
    Ok(())
}

fn definite_move_rejection(error: AppError) -> AppError {
    match error {
        AppError::Network { code, message, .. } if code == "IMAP_COMMAND_FAILED" => {
            AppError::validation("IMAP_MOVE_REJECTED", message)
        }
        other => other,
    }
}

pub(super) async fn flag_step<T>(
    session: &mut async_imap::Session<T>,
    uid: &str,
    query: &str,
) -> Result<(), async_imap::error::Error>
where
    T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    session
        .run_command_and_check_ok(format!("UID STORE {uid} {query}"))
        .await
}

pub(super) async fn empty_steps<T>(
    session: &mut async_imap::Session<T>,
    uidplus: bool,
    expected_count: u32,
) -> AppResult<()>
where
    T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    let uids = imap_command_with_deadline("UID SEARCH", session.uid_search("ALL")).await?;
    if uids.len() != expected_count as usize {
        return Err(AppError::validation(
            "EMPTY_FOLDER_COUNT_CHANGED",
            "The message count changed. Verify the current count and confirm again.",
        ));
    }
    let Some(max_uid) = uids.iter().max() else {
        return Ok(());
    };
    let set = format!("1:{max_uid}");
    tokio::time::timeout(
        Duration::from_secs(12),
        flag_step(session, &set, "+FLAGS.SILENT (\\Deleted)"),
    )
    .await
    .map_err(|_| imap_write_outcome_unknown("UID STORE"))?
    .map_err(|error| imap_write_error("UID STORE", error))?;
    let expunge = if uidplus {
        format!("UID EXPUNGE {set}")
    } else {
        "EXPUNGE".to_owned()
    };
    let detail = match tokio::time::timeout(
        Duration::from_secs(12),
        session.run_command_and_check_ok(expunge),
    )
    .await
    {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(error)) => imap_write_error("EXPUNGE", error).to_string(),
        Err(_) => "EXPUNGE timed out".to_owned(),
    };
    Err(AppError::Network {
        code: IMAP_EMPTY_MARKED_DELETED.to_owned(),
        message: detail,
        retryable: false,
    })
}

pub(super) async fn delete_steps<T>(
    session: &mut async_imap::Session<T>,
    uid: &str,
) -> AppResult<()>
where
    T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    match flag_step(session, uid, "+FLAGS.SILENT (\\Deleted)").await {
        Ok(()) => {}
        Err(error) if imap_error_uid_already_gone(&error) => return Ok(()),
        Err(error) => return Err(imap_command_error(error)),
    }
    match session
        .run_command_and_check_ok(format!("UID EXPUNGE {uid}"))
        .await
    {
        Ok(()) => {}
        Err(error) if imap_error_uid_already_gone(&error) => {}
        Err(error) => return Err(imap_command_error(error)),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
