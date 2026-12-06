use super::*;

pub(crate) fn mail_rule_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MailRule> {
    let match_kind: String = row.get(5)?;
    let conditions_json: String = row.get(6)?;
    let actions_json: String = row.get(7)?;
    let conditions = serde_json::from_str(&conditions_json)
        .map_err(|error| app_error_to_rusqlite_error(6, json_storage_error(&error)))?;
    let actions = serde_json::from_str(&actions_json)
        .map_err(|error| app_error_to_rusqlite_error(7, json_storage_error(&error)))?;
    Ok(MailRule {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        name: row.get(2)?,
        enabled: row.get::<_, i64>(3)? != 0,
        priority: row.get(4)?,
        match_kind: RuleMatchKind::parse(&match_kind).ok_or_else(|| {
            app_error_to_rusqlite_error(
                5,
                AppError::validation("RULE_MATCH_KIND_INVALID", match_kind.clone()),
            )
        })?,
        conditions,
        actions,
        stop_after_match: row.get::<_, i64>(8)? != 0,
    })
}

pub(crate) fn forward_target_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ForwardTarget> {
    let status: String = row.get(3)?;
    Ok(ForwardTarget {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        address: row.get(2)?,
        status: ForwardStatus::parse(&status).ok_or_else(|| {
            app_error_to_rusqlite_error(
                3,
                AppError::validation("FORWARD_STATUS_INVALID", status.clone()),
            )
        })?,
        keep_copy: row.get::<_, i64>(4)? != 0,
    })
}

pub(crate) fn account_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: parse_uuid_column(row, 0)?,
        email: row.get(1)?,
        display_name: row.get(2)?,
        protocol: parse_protocol_kind(&row.get::<_, String>(3)?)
            .map_err(|error| app_error_to_rusqlite_error(3, error))?,
        auth_type: parse_auth_type(&row.get::<_, String>(4)?)
            .map_err(|error| app_error_to_rusqlite_error(4, error))?,
        status: parse_account_status(&row.get::<_, String>(5)?)
            .map_err(|error| app_error_to_rusqlite_error(5, error))?,
    })
}

pub(crate) fn identity_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Identity> {
    let reply_to_address = row.get::<_, Option<String>>(4)?;
    Ok(Identity {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        display_name: row.get(2)?,
        reply_to: reply_to_address.map(|address| mailbox_core::EmailAddress {
            display_name: row.get(3).ok().flatten(),
            address,
        }),
        signature_id: parse_optional_uuid_column(row, 5)?,
        is_default: row.get::<_, i64>(6)? != 0,
    })
}

pub(crate) fn signature_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Signature> {
    Ok(Signature {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        name: row.get(2)?,
        text_body: row.get(3)?,
        html_body: row.get(4)?,
    })
}

pub(crate) fn mail_template_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MailTemplate> {
    Ok(MailTemplate {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        name: row.get(2)?,
        subject: row.get(3)?,
        text_body: row.get(4)?,
        html_body: row.get(5)?,
    })
}

pub(crate) fn folder_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Folder> {
    Ok(Folder {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        name: row.get(2)?,
        path: row.get(3)?,
        special_use: parse_special_use(row.get(4)?)
            .map_err(|error| app_error_to_rusqlite_error(4, error))?,
        subscribed: row.get::<_, i64>(5)? != 0,
        parent_id: parse_optional_uuid_column(row, 6)?,
    })
}

/// 从文件夹 path 推导父 path（IMAP/UTF-7 路径用 separator）。
#[must_use]
#[allow(dead_code)]
pub(crate) fn parent_path_of(path: &str, separator: char) -> Option<&str> {
    let path = path.trim_end_matches(separator);
    if path.is_empty() {
        return None;
    }
    // ews: 自定义夹不用 separator 层级
    if path.starts_with("ews:") {
        return None;
    }
    path.rfind(separator)
        .map(|idx| &path[..idx])
        .filter(|p| !p.is_empty())
}

pub(crate) fn folder_local_meta_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<FolderLocalMeta> {
    Ok(FolderLocalMeta {
        folder_id: parse_uuid_column(row, 0)?,
        color: row.get(1)?,
        local_only: row.get::<_, i64>(2)? != 0,
        sort_order: row.get(3)?,
    })
}

pub(crate) fn saved_search_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SavedSearch> {
    Ok(SavedSearch {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_optional_uuid_column(row, 1)?,
        name: row.get(2)?,
        query: row.get(3)?,
        color: row.get(4)?,
        sort_order: row.get(5)?,
    })
}

pub(crate) fn sender_filter_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SenderFilter> {
    let kind: String = row.get(2)?;
    let scope: String = row.get(3)?;
    Ok(SenderFilter {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_optional_uuid_column(row, 1)?,
        kind: SenderFilterKind::parse(&kind).ok_or_else(|| {
            app_error_to_rusqlite_error(
                2,
                AppError::validation("SENDER_FILTER_KIND_INVALID", kind.clone()),
            )
        })?,
        scope: SenderFilterScope::parse(&scope).ok_or_else(|| {
            app_error_to_rusqlite_error(
                3,
                AppError::validation("SENDER_FILTER_SCOPE_INVALID", scope.clone()),
            )
        })?,
        pattern: row.get(4)?,
    })
}

pub(crate) fn message_envelope_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<MessageEnvelope> {
    Ok(MessageEnvelope {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        folder_id: parse_uuid_column(row, 2)?,
        from: mailbox_core::EmailAddress {
            display_name: row.get(3)?,
            address: row.get(4)?,
        },
        subject: row.get(5)?,
        snippet: row.get(6)?,
        seen: row.get::<_, i64>(7)? != 0,
        flagged: row.get::<_, i64>(8)? != 0,
        pinned: row.get::<_, i64>(9)? != 0,
        has_attachment: row.get::<_, i64>(10)? != 0,
        date_epoch: row.get(11)?,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    })
}
