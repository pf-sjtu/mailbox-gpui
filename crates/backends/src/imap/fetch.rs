use super::*;
use qresync::ReconcileSnapshot;

pub(super) mod checked;

/// 在已建立且已 `EXAMINE` 的会话上执行消费器给出的拉取指令。
pub(crate) async fn execute_fetch_directive(
    session: &mut ImapSession,
    mailbox: &str,
    status: &ImapMailboxStatus,
    batch_limit: u32,
    directive: ImapFetchDirective,
    consumer: &mut dyn ImapEnvelopeBatchConsumer,
    snapshot: Option<ReconcileSnapshot>,
) -> AppResult<()> {
    let chunk = batch_limit.clamp(1, 200) as usize;
    match directive {
        ImapFetchDirective::Skip => Ok(()),
        ImapFetchDirective::UidTail { start_uid } => {
            let Some(uid_next) = status.uid_next else {
                return Ok(());
            };
            let final_uid = u32::try_from(uid_next.saturating_sub(1).min(u64::from(u32::MAX)))
                .unwrap_or(u32::MAX);
            let chunk_u32 = u32::try_from(chunk).unwrap_or(u32::MAX).max(1);
            let mut next = start_uid;
            while next <= final_uid {
                let end = next
                    .saturating_add(chunk_u32)
                    .saturating_sub(1)
                    .min(final_uid);
                let rows =
                    fetch_directive_batch(session, mailbox, &format!("{next}:{end}"), snapshot)
                        .await?;
                consumer.consume(rows).await?;
                if end == u32::MAX {
                    break;
                }
                next = end.saturating_add(1);
            }
            Ok(())
        }
        ImapFetchDirective::SinceDays {
            imap_date,
            max_uids,
        } => {
            let ids = if let Some(snapshot) = snapshot {
                checked::search_since(session, snapshot, &imap_date).await?
            } else {
                imap_command_with_deadline(
                    "UID SEARCH",
                    session.uid_search(format!("SINCE {imap_date}")),
                )
                .await?
                .into_iter()
                .collect()
            };
            let mut uids = ids
                .into_iter()
                .filter(|uid| status.uid_next.is_none_or(|next| u64::from(*uid) < next))
                .collect::<Vec<_>>();
            uids.sort_unstable();
            if let Some(max) = max_uids.filter(|n| *n > 0)
                && uids.len() > max
            {
                uids = uids.split_off(uids.len() - max);
            }
            for part in uids.chunks(chunk) {
                let mut missing = part.to_vec();
                consumer.retain_missing_history_uids(&mut missing).await?;
                if missing.is_empty() {
                    continue;
                }
                let rows =
                    fetch_directive_batch(session, mailbox, &format_uid_set(&missing), snapshot)
                        .await?;
                consumer.consume(rows).await?;
            }
            Ok(())
        }
    }
}

async fn fetch_directive_batch(
    session: &mut ImapSession,
    mailbox: &str,
    uid_set: &str,
    snapshot: Option<ReconcileSnapshot>,
) -> AppResult<Vec<ImapEnvelope>> {
    if let Some(snapshot) = snapshot {
        checked::envelopes(session, snapshot, mailbox, uid_set).await
    } else {
        fetch_envelopes_on_session(session, mailbox, uid_set).await
    }
}

/// QQ 等服务端偶发畸形 ENVELOPE 会让 imap-proto 在解析整批 `* n FETCH` 时失败。
/// 失败时**迭代**二分 UID 集；单 UID 仍失败则降级为无 ENVELOPE 的最小 FETCH。
pub(crate) async fn fetch_envelopes_on_session(
    session: &mut ImapSession,
    mailbox: &str,
    uid_set: &str,
) -> AppResult<Vec<ImapEnvelope>> {
    let mut pending = vec![uid_set.to_owned()];
    let mut out = Vec::new();
    let mut steps = 0u32;
    while let Some(set) = pending.pop() {
        steps = steps.saturating_add(1);
        if steps > 512 {
            // 极端坏箱：停止二分，改最小 FETCH 尽量捞剩余
            out.extend(fetch_envelopes_minimal_fallback(session, mailbox, &set).await?);
            continue;
        }
        match uid_fetch_parse(session, &set, ENVELOPE_FETCH_ITEMS).await {
            Ok(fetches) => {
                out.extend(
                    fetches
                        .into_iter()
                        .filter_map(|fetch| imap_envelope_from_fetch(mailbox, &fetch)),
                );
            }
            Err(error) if is_app_imap_parse_error(&error) => {
                if let Some((left, right)) = split_uid_set(&set) {
                    pending.push(right);
                    pending.push(left);
                } else {
                    out.extend(fetch_envelopes_minimal_fallback(session, mailbox, &set).await?);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(out)
}

pub(crate) async fn fetch_envelopes_minimal_fallback(
    session: &mut ImapSession,
    mailbox: &str,
    uid_set: &str,
) -> AppResult<Vec<ImapEnvelope>> {
    match uid_fetch_parse(session, uid_set, MINIMAL_FETCH_ITEMS).await {
        Ok(fetches) => Ok(fetches
            .into_iter()
            .filter_map(|fetch| imap_envelope_minimal_from_fetch(mailbox, &fetch))
            .collect()),
        Err(error) if is_app_imap_parse_error(&error) => {
            // 单条彻底不可解析：跳过，不让整账户失败
            Ok(Vec::new())
        }
        Err(error) => Err(error),
    }
}

/// 把 UID 集合一分为二，供解析失败时二分重试。
///
/// 支持：`a:b` 连续区间、`a,b,c` 列表、或混合（按 `,` 切半）。
/// 单 UID 或无法再切时返回 `None`。
#[must_use]
pub(crate) fn split_uid_set(uid_set: &str) -> Option<(String, String)> {
    let s = uid_set.trim();
    if s.is_empty() {
        return None;
    }
    if let Some((a, b)) = s.split_once(':')
        && !s.contains(',')
    {
        let start: u32 = a.trim().parse().ok()?;
        let end: u32 = b.trim().parse().ok()?;
        if start >= end {
            return None;
        }
        let mid = start + (end - start) / 2;
        if mid < start || mid >= end {
            return None;
        }
        return Some((format!("{start}:{mid}"), format!("{}:{end}", mid + 1)));
    }
    let parts: Vec<&str> = s
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 2 {
        return None;
    }
    let mid = parts.len() / 2;
    Some((parts[..mid].join(","), parts[mid..].join(",")))
}

pub(crate) async fn fetch_flags_on_session(
    session: &mut ImapSession,
    mailbox: &str,
    uid_set: &str,
    changed_since: Option<u64>,
) -> AppResult<Vec<ImapUidFlags>> {
    let query = changed_since.map_or_else(
        || "(UID FLAGS)".to_owned(),
        |modseq| format!("(UID FLAGS) (CHANGEDSINCE {modseq})"),
    );
    let mut pending = vec![uid_set.to_owned()];
    let mut out = Vec::new();
    let mut steps = 0u32;
    while let Some(set) = pending.pop() {
        steps = steps.saturating_add(1);
        if steps > 512 {
            break;
        }
        match uid_fetch_parse(session, &set, &query).await {
            Ok(fetches) => {
                out.extend(
                    fetches
                        .into_iter()
                        .filter_map(|fetch| imap_uid_flags_from_fetch(mailbox, &fetch)),
                );
            }
            Err(error) if is_app_imap_parse_error(&error) => {
                if let Some((left, right)) = split_uid_set(&set) {
                    pending.push(right);
                    pending.push(left);
                }
                // 单 UID FLAGS 仍失败：跳过
            }
            Err(error) => return Err(error),
        }
    }
    Ok(out)
}

/// 生成单趟对账所需的 IMAP 命令序列（CONDSTORE 增量 vs 全量单趟回退）。
#[must_use]
pub fn plan_condstore_flag_commands(
    highest_modseq: Option<u64>,
    changed_since: Option<u64>,
) -> Vec<String> {
    if highest_modseq.is_some_and(|modseq| modseq > 0)
        && let Some(since) = changed_since.filter(|modseq| *modseq > 0)
    {
        return vec![
            "UID SEARCH ALL".to_owned(),
            format!("UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE {since})"),
        ];
    }
    vec!["UID FETCH 1:* (UID FLAGS)".to_owned()]
}

pub(crate) async fn uid_search_all_on_session(session: &mut ImapSession) -> AppResult<Vec<u32>> {
    let ids = imap_command_with_deadline("UID SEARCH", session.uid_search("ALL")).await?;
    let mut uids = ids.into_iter().collect::<Vec<_>>();
    uids.sort_unstable();
    uids.dedup();
    Ok(uids)
}

/// 单趟对账 FLAGS：CONDSTORE 可用且 `changed_since > 0` 时执行 `UID SEARCH ALL` +
/// `UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE <modseq>)`；否则执行单趟 `UID FETCH 1:* (UID FLAGS)`。
pub(crate) async fn reconcile_flags_single_pass_on_session(
    session: &mut ImapSession,
    mailbox: &str,
    local_uids: &[u32],
    changed_since: Option<u64>,
    batch_limit: u32,
) -> AppResult<(Vec<ImapUidFlags>, Option<Vec<ImapUidFlags>>)> {
    if let Some(modseq) = changed_since.filter(|value| *value > 0) {
        let remote_uids = uid_search_all_on_session(session).await?;
        let all_uids = remote_uids
            .into_iter()
            .map(|uid| ImapUidFlags {
                mailbox: mailbox.to_owned(),
                uid,
                seen: false,
                flagged: false,
            })
            .collect::<Vec<_>>();
        match fetch_flags_on_session(session, mailbox, "1:*", Some(modseq)).await {
            Ok(mut changed) => {
                changed.sort_by_key(|flags| flags.uid);
                return Ok((all_uids, Some(changed)));
            }
            Err(error) if !matches!(error, AppError::Network { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    let mut all_flags = fetch_flags_on_session(session, mailbox, "1:*", None).await?;
    if all_flags.is_empty() && !local_uids.is_empty() {
        let chunk = batch_limit.clamp(1, 200) as usize;
        for part in local_uids.chunks(chunk) {
            let uid_set = format_uid_set(part);
            all_flags.extend(fetch_flags_on_session(session, mailbox, &uid_set, None).await?);
        }
    }
    all_flags.sort_by_key(|flags| flags.uid);
    Ok((all_flags, None))
}

/// 把 UID 列表压成 IMAP 序列集（相邻合并为区间）。
pub(crate) fn format_uid_set(uids: &[u32]) -> String {
    if uids.is_empty() {
        return String::new();
    }
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts = Vec::new();
    let mut start = sorted[0];
    let mut prev = sorted[0];
    for &uid in &sorted[1..] {
        if uid == prev.saturating_add(1) {
            prev = uid;
            continue;
        }
        if start == prev {
            parts.push(start.to_string());
        } else {
            parts.push(format!("{start}:{prev}"));
        }
        start = uid;
        prev = uid;
    }
    if start == prev {
        parts.push(start.to_string());
    } else {
        parts.push(format!("{start}:{prev}"));
    }
    parts.join(",")
}
