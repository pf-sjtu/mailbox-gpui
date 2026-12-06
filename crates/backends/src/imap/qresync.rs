use super::*;
use async_imap::imap_proto::{
    AttributeValue, Capability, MailboxDatum, Response, ResponseCode, Status,
};
use std::{collections::HashSet, fmt::Debug, ops::RangeInclusive};
use tokio::io::{AsyncRead, AsyncWrite};

#[derive(Clone, Copy, Debug)]
pub(crate) struct ReconcileSnapshot {
    pub(crate) uid_validity: u32,
    pub(crate) highest_modseq: Option<u64>,
}

impl ReconcileSnapshot {
    fn check_response(self, response: &Response<'_>) -> AppResult<()> {
        let (code, information) = match response {
            Response::Data {
                code, information, ..
            }
            | Response::Done {
                code, information, ..
            } => (code.as_ref(), information.as_deref()),
            _ => return Ok(()),
        };
        if matches!(code, Some(ResponseCode::UidValidity(actual)) if *actual != self.uid_validity) {
            return Err(AppError::Network {
                code: "IMAP_RECONCILE_UIDVALIDITY_CHANGED".to_owned(),
                message: "IMAP 对账期间 UIDVALIDITY 变化，需重新选择文件夹。".to_owned(),
                retryable: true,
            });
        }
        if let Some(expected) = self.highest_modseq
            && (matches!(code, Some(ResponseCode::HighestModSeq(actual)) if *actual < expected)
                // 锁定版本的 imap-proto 未识别 NOMODSEQ，会保留在文本开头。
                || code.is_none() && information.and_then(|value| value.get(..10))
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("[NOMODSEQ]")))
        {
            return Err(AppError::Network {
                code: "IMAP_RECONCILE_MODSEQ_CHANGED".to_owned(),
                message: "IMAP 对账的修改序列与选箱快照不一致，需重新选择文件夹。".to_owned(),
                retryable: true,
            });
        }
        Ok(())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Delta {
    vanished: Vec<RangeInclusive<u32>>,
    flags: Vec<ImapUidFlags>,
    invalid: bool,
    fetched: bool,
}

impl Delta {
    fn accept(&mut self, response: &Response<'_>, mailbox: &str, upper: u32, since: u64) {
        match response {
            Response::Vanished { earlier, uids } => {
                if (*earlier && self.fetched)
                    || uids.is_empty()
                    || uids
                        .iter()
                        .any(|uid| uid.is_empty() || *uid.start() == 0 || *uid.end() > upper)
                {
                    self.invalid = true;
                    return;
                }
                self.vanished.extend(uids.iter().cloned());
            }
            Response::Fetch(_, attributes) => {
                self.fetched = true;
                if let Some(flags) = complete_flags(attributes, mailbox, upper, Some(since)) {
                    self.flags.push(flags);
                } else {
                    self.invalid = true;
                }
            }
            Response::Expunge(_) | Response::Continue { .. } => self.invalid = true,
            _ => {}
        }
    }

    fn checked(mut self) -> Option<VerifiedImapReconciliation> {
        if self.invalid {
            return None;
        }
        self.vanished.sort_unstable_by_key(|range| *range.start());
        let mut merged: Vec<RangeInclusive<u32>> = Vec::new();
        for range in self.vanished {
            if let Some(last) = merged.last_mut()
                && *range.start() <= last.end().saturating_add(1)
            {
                *last = *last.start()..=(*last.end()).max(*range.end());
            } else {
                merged.push(range);
            }
        }
        if self.flags.iter().any(|flags| {
            let index = merged.partition_point(|range| *range.end() < flags.uid);
            merged
                .get(index)
                .is_some_and(|range| range.contains(&flags.uid))
        }) {
            return None;
        }
        Some(VerifiedImapReconciliation::Delta {
            vanished: merged,
            flags: self.flags,
        })
    }
}

fn complete_flags(
    attributes: &[AttributeValue<'_>],
    mailbox: &str,
    upper: u32,
    changed_since: Option<u64>,
) -> Option<ImapUidFlags> {
    let (mut uid, mut flags, mut modseq) = (None, None, None);
    for attribute in attributes {
        match attribute {
            AttributeValue::Uid(value) if uid.replace(*value).is_some() => return None,
            AttributeValue::Flags(value) if flags.replace(value).is_some() => return None,
            AttributeValue::ModSeq(value) if modseq.replace(*value).is_some() => return None,
            _ => {}
        }
    }
    let uid = uid.filter(|uid| (1..=upper).contains(uid))?;
    if changed_since.is_some_and(|since| modseq.is_none_or(|value| value <= since)) {
        return None;
    }
    let flags = flags?;
    let contains = |name| flags.iter().any(|flag| flag.eq_ignore_ascii_case(name));
    Some(ImapUidFlags {
        mailbox: mailbox.to_owned(),
        uid,
        seen: contains("\\Seen"),
        flagged: contains("\\Flagged"),
    })
}

fn stream_error() -> AppError {
    AppError::Network {
        code: "IMAP_RECONCILE_STREAM".to_owned(),
        message: "IMAP 对账命令的响应未能完整读取，需重新连接。".to_owned(),
        retryable: true,
    }
}

pub(super) async fn run_checked<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<T>,
    command: &str,
    snapshot: Option<ReconcileSnapshot>,
    mut accept: impl FnMut(&Response<'_>, &[u8]) + Send,
) -> AppResult<bool> {
    tokio::time::timeout(IMAP_COMMAND_DEADLINE, async {
        let tag = session
            .run_command(command)
            .await
            .map_err(|_| stream_error())?;
        loop {
            let data = session
                .read_response()
                .await
                .map_err(|_| stream_error())?
                .ok_or_else(stream_error)?;
            let response = data.parsed();
            if let Some(snapshot) = snapshot {
                snapshot.check_response(response)?;
            }
            match response {
                Response::Done {
                    tag: actual,
                    status,
                    ..
                } if *actual == tag => {
                    accept(response, data.borrow_owner());
                    return match status {
                        Status::Ok => Ok(true),
                        Status::No | Status::Bad => Ok(false),
                        _ => Err(stream_error()),
                    };
                }
                Response::Done { .. }
                | Response::Continue { .. }
                | Response::Data {
                    status: Status::Bye,
                    ..
                } => {
                    return Err(stream_error());
                }
                _ => accept(response, data.borrow_owner()),
            }
        }
    })
    .await
    .map_err(|_| stream_error())?
}

pub(crate) async fn enable_qresync<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<T>,
) -> AppResult<bool> {
    let mut supported = false;
    if !run_checked(session, "CAPABILITY", None, |response, _| {
        if let Response::Capabilities(caps) = response {
            supported = has_qresync(caps);
        }
    })
    .await?
        || !supported
    {
        return Ok(false);
    }

    let mut enabled = false;
    let accepted = run_checked(session, "ENABLE QRESYNC", None, |response, raw| {
        if let Response::Capabilities(caps) = response
            && raw
                .get(..10)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"* ENABLED "))
        {
            enabled |= has_qresync(caps);
        }
    })
    .await?;
    Ok(accepted && enabled)
}

fn has_qresync(capabilities: &[Capability<'_>]) -> bool {
    capabilities
        .iter()
        .any(|cap| matches!(cap, Capability::Atom(value) if value.eq_ignore_ascii_case("QRESYNC")))
}

pub(crate) async fn fetch_delta<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<T>,
    mailbox: &str,
    snapshot: ReconcileSnapshot,
    upper: u32,
    since: u64,
) -> AppResult<Option<VerifiedImapReconciliation>> {
    if upper == 0
        || since == 0
        || snapshot
            .highest_modseq
            .is_none_or(|highest| highest < since)
    {
        return Ok(None);
    }
    let mut delta = Delta::default();
    let command = format!("UID FETCH 1:{upper} (UID FLAGS MODSEQ) (CHANGEDSINCE {since} VANISHED)");
    let accepted = run_checked(session, &command, Some(snapshot), |response, _| {
        delta.accept(response, mailbox, upper, since);
    })
    .await?;
    Ok(if accepted { delta.checked() } else { None })
}

pub(crate) async fn fetch_verified_full<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<T>,
    mailbox: &str,
    snapshot: ReconcileSnapshot,
    upper: u32,
    exists: u32,
) -> AppResult<VerifiedImapReconciliation> {
    let mut members = None;
    let mut repeated = false;
    let accepted = run_checked(session, "UID SEARCH ALL", Some(snapshot), |response, _| {
        if let Response::MailboxData(MailboxDatum::Search(uids)) = response {
            repeated |= members.is_some();
            members = Some(
                uids.iter()
                    .copied()
                    .filter(|uid| *uid <= upper)
                    .collect::<HashSet<_>>(),
            );
        }
    })
    .await?;
    let Some(members) = members.filter(|members| {
        accepted && !repeated && !members.contains(&0) && members.len() >= exists as usize
    }) else {
        return Err(snapshot_error());
    };
    if members.is_empty() {
        return Ok(VerifiedImapReconciliation::Full {
            upper,
            flags: Vec::new(),
        });
    }

    let mut flags = Vec::new();
    let mut invalid = false;
    let command = format!("UID FETCH 1:{upper} (UID FLAGS)");
    let accepted = run_checked(session, &command, Some(snapshot), |response, _| {
        if let Response::Fetch(_, attributes) = response {
            if let Some(row) = complete_flags(attributes, mailbox, upper, None) {
                flags.push(row);
            } else {
                invalid = true;
            }
        }
    })
    .await?;
    let observed = flags.iter().map(|row| row.uid).collect::<HashSet<_>>();
    if !accepted || invalid || observed != members {
        return Err(snapshot_error());
    }
    Ok(VerifiedImapReconciliation::Full { upper, flags })
}

fn snapshot_error() -> AppError {
    AppError::Network {
        code: "IMAP_RECONCILE_SNAPSHOT_INCOMPLETE".to_owned(),
        message: "IMAP 对账快照不完整，本轮未应用删除或标记变化。".to_owned(),
        retryable: true,
    }
}

#[cfg(test)]
mod tests;
