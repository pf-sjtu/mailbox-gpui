use super::preview::PREVIEW_FIELD;
use super::*;

/// 构造 `FindItem` 请求（按接收时间倒序取最新一页，DistinguishedFolderId）。
#[must_use]
pub fn build_find_item_request(
    server_version: &str,
    distinguished_folder_id: &str,
    max_entries: u32,
    offset: u32,
) -> String {
    build_find_item_request_parent(
        server_version,
        &format!(
            "<t:DistinguishedFolderId Id=\"{}\"/>",
            xml_escape(distinguished_folder_id)
        ),
        max_entries,
        offset,
    )
}

/// 构造 `FindItem`（按服务端 `FolderId`）。
#[must_use]
pub fn build_find_item_by_folder_id_request(
    server_version: &str,
    folder_id: &str,
    max_entries: u32,
    offset: u32,
) -> String {
    build_find_item_request_parent(
        server_version,
        &format!("<t:FolderId Id=\"{}\"/>", xml_escape(folder_id)),
        max_entries,
        offset,
    )
}

pub(crate) fn build_find_item_request_parent(
    server_version: &str,
    parent_folder_xml: &str,
    max_entries: u32,
    offset: u32,
) -> String {
    let body = format!(
        "<m:FindItem Traversal=\"Shallow\">\
<m:ItemShape><t:BaseShape>Default</t:BaseShape><t:AdditionalProperties>\
<t:FieldURI FieldURI=\"item:DateTimeReceived\"/><t:FieldURI FieldURI=\"item:DateTimeSent\"/>\
{PREVIEW_FIELD}</t:AdditionalProperties></m:ItemShape>\
<m:IndexedPageItemView MaxEntriesReturned=\"{max_entries}\" Offset=\"{offset}\" BasePoint=\"Beginning\"/>\
<m:SortOrder><t:FieldOrder Order=\"Descending\">\
<t:FieldURI FieldURI=\"item:DateTimeReceived\"/>\
</t:FieldOrder></m:SortOrder>\
<m:ParentFolderIds>{parent_folder_xml}</m:ParentFolderIds>\
</m:FindItem>"
    );
    soap_envelope(server_version, &body)
}

/// 构造 `CreateItem`（`SendAndSaveCopy` + MIME），用于 Exchange 发信。
#[must_use]
pub fn build_create_item_send_request(server_version: &str, rfc822: &[u8]) -> String {
    let mime_b64 = BASE64.encode(rfc822);
    let body = format!(
        "<m:CreateItem MessageDisposition=\"SendAndSaveCopy\">\
<m:SavedItemFolderId><t:DistinguishedFolderId Id=\"sentitems\"/></m:SavedItemFolderId>\
<m:Items><t:Message>\
<t:MimeContent CharacterSet=\"UTF-8\">{mime_b64}</t:MimeContent>\
</t:Message></m:Items></m:CreateItem>"
    );
    soap_envelope(server_version, &body)
}

/// 构造 `GetItem` 请求（取回正文；`Best` 优先 HTML）。
#[must_use]
pub fn build_get_item_request(server_version: &str, item_id: &str) -> String {
    build_get_item_request_with_shape(server_version, item_id, "Default", true).replace(
        "</m:ItemShape>",
        "<t:AdditionalProperties>\
<t:FieldURI FieldURI=\"message:ToRecipients\"/>\
<t:FieldURI FieldURI=\"message:CcRecipients\"/>\
<t:FieldURI FieldURI=\"message:ReplyTo\"/>\
</t:AdditionalProperties></m:ItemShape>",
    )
}

/// `GetItem` 仅取 Id/ChangeKey，避免 Default 形状在会议/特殊条目上失败。
#[must_use]
pub fn build_get_item_id_only_request(server_version: &str, item_id: &str) -> String {
    build_get_item_request_with_shape(server_version, item_id, "IdOnly", false)
}

/// 构造只读取稳定身份（ItemId、ChangeKey、ParentFolderId）的 `GetItem` 请求。
#[must_use]
pub fn build_get_item_identity_request(server_version: &str, item_id: &str) -> String {
    let body = format!(
        "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape>\
<t:AdditionalProperties><t:FieldURI FieldURI=\"item:ParentFolderId\"/>\
</t:AdditionalProperties></m:ItemShape><m:ItemIds><t:ItemId Id=\"{}\"/>\
</m:ItemIds></m:GetItem>",
        xml_escape(item_id)
    );
    soap_envelope(server_version, &body)
}

pub(crate) fn build_get_item_request_with_shape(
    server_version: &str,
    item_id: &str,
    base_shape: &str,
    include_body: bool,
) -> String {
    let extra = if include_body {
        "<t:IncludeMimeContent>false</t:IncludeMimeContent>\
<t:BodyType>Best</t:BodyType>"
    } else {
        ""
    };
    let body = format!(
        "<m:GetItem>\
<m:ItemShape><t:BaseShape>{base_shape}</t:BaseShape>{extra}</m:ItemShape>\
<m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds>\
</m:GetItem>",
        xml_escape(item_id)
    );
    soap_envelope(server_version, &body)
}

pub(crate) fn item_id_xml(item_id: &str, change_key: &str) -> String {
    if change_key.is_empty() {
        format!("<t:ItemId Id=\"{}\"/>", xml_escape(item_id))
    } else {
        format!(
            "<t:ItemId Id=\"{}\" ChangeKey=\"{}\"/>",
            xml_escape(item_id),
            xml_escape(change_key)
        )
    }
}

/// 构造 `UpdateItem` 设置已读标志的请求。
#[must_use]
pub fn build_mark_read_request(
    server_version: &str,
    item_id: &str,
    change_key: &str,
    is_read: bool,
) -> String {
    build_update_item_flags_request(server_version, item_id, change_key, Some(is_read), None)
}

/// 构造 `UpdateItem`：已读和/或旗标。无 `ChangeKey` 时用 `AlwaysOverwrite`。
#[must_use]
pub fn build_update_item_flags_request(
    server_version: &str,
    item_id: &str,
    change_key: &str,
    seen: Option<bool>,
    flagged: Option<bool>,
) -> String {
    let conflict = if change_key.is_empty() {
        "AlwaysOverwrite"
    } else {
        "AutoResolve"
    };
    let seen_xml = seen.map(|is_read| {
        format!(
            "<t:SetItemField><t:FieldURI FieldURI=\"message:IsRead\"/>\
<t:Message><t:IsRead>{is_read}</t:IsRead></t:Message></t:SetItemField>"
        )
    });
    let flagged_xml = flagged.map(|is_flagged| {
        let status = if is_flagged { "Flagged" } else { "NotFlagged" };
        format!(
            "<t:SetItemField><t:FieldURI FieldURI=\"item:Flag\"/>\
<t:Message><t:Flag><t:FlagStatus>{status}</t:FlagStatus></t:Flag></t:Message></t:SetItemField>"
        )
    });
    let updates = format!(
        "{}{}",
        seen_xml.as_deref().unwrap_or(""),
        flagged_xml.as_deref().unwrap_or("")
    );
    let body = format!(
        "<m:UpdateItem MessageDisposition=\"SaveOnly\" ConflictResolution=\"{conflict}\">\
<m:ItemChanges><t:ItemChange>{}<t:Updates>{updates}</t:Updates></t:ItemChange></m:ItemChanges>\
</m:UpdateItem>",
        item_id_xml(item_id, change_key)
    );
    soap_envelope(server_version, &body)
}

/// 构造 `MoveItem` 请求。
#[must_use]
pub fn build_move_item_request(
    server_version: &str,
    item_id: &str,
    change_key: &str,
    to_distinguished: Option<&str>,
    to_folder_id: Option<&str>,
) -> String {
    let to_folder_xml = if let Some(name) = to_distinguished {
        format!("<t:DistinguishedFolderId Id=\"{}\"/>", xml_escape(name))
    } else if let Some(folder_id) = to_folder_id {
        format!("<t:FolderId Id=\"{}\"/>", xml_escape(folder_id))
    } else {
        "<t:DistinguishedFolderId Id=\"inbox\"/>".to_owned()
    };
    let body = format!(
        "<m:MoveItem><m:ToFolderId>{to_folder_xml}</m:ToFolderId>\
<m:ItemIds>{}</m:ItemIds></m:MoveItem>",
        item_id_xml(item_id, change_key)
    );
    soap_envelope(server_version, &body)
}

/// 构造 `CopyItem` 请求（SOAP 与 `MoveItem` 同形，操作名不同）。
#[must_use]
pub fn build_copy_item_request(
    server_version: &str,
    item_id: &str,
    change_key: &str,
    to_distinguished: Option<&str>,
    to_folder_id: Option<&str>,
) -> String {
    let to_folder_xml = if let Some(name) = to_distinguished {
        format!("<t:DistinguishedFolderId Id=\"{}\"/>", xml_escape(name))
    } else if let Some(folder_id) = to_folder_id {
        format!("<t:FolderId Id=\"{}\"/>", xml_escape(folder_id))
    } else {
        "<t:DistinguishedFolderId Id=\"inbox\"/>".to_owned()
    };
    let body = format!(
        "<m:CopyItem><m:ToFolderId>{to_folder_xml}</m:ToFolderId>\
<m:ItemIds>{}</m:ItemIds></m:CopyItem>",
        item_id_xml(item_id, change_key)
    );
    soap_envelope(server_version, &body)
}

/// 构造 `CreateItem`（`SaveOnly` + MIME），把草稿存到 distinguished 夹或 `FolderId`。
#[must_use]
pub fn build_create_item_save_draft_request(
    server_version: &str,
    rfc822: &[u8],
    to_distinguished: Option<&str>,
    to_folder_id: Option<&str>,
) -> String {
    let mime_b64 = BASE64.encode(rfc822);
    let folder_xml = if let Some(name) = to_distinguished {
        format!("<t:DistinguishedFolderId Id=\"{}\"/>", xml_escape(name))
    } else if let Some(folder_id) = to_folder_id {
        format!("<t:FolderId Id=\"{}\"/>", xml_escape(folder_id))
    } else {
        "<t:DistinguishedFolderId Id=\"drafts\"/>".to_owned()
    };
    let body = format!(
        "<m:CreateItem MessageDisposition=\"SaveOnly\">\
<m:SavedItemFolderId>{folder_xml}</m:SavedItemFolderId>\
<m:Items><t:Message>\
<t:MimeContent CharacterSet=\"UTF-8\">{mime_b64}</t:MimeContent>\
</t:Message></m:Items></m:CreateItem>"
    );
    soap_envelope(server_version, &body)
}

/// 构造 `DeleteItem`（`HardDelete`，用于 Junk/Trash 过期清理）。
#[must_use]
pub fn build_delete_item_request(server_version: &str, item_id: &str, change_key: &str) -> String {
    let body = format!(
        "<m:DeleteItem DeleteType=\"HardDelete\"><m:ItemIds>{}</m:ItemIds></m:DeleteItem>",
        item_id_xml(item_id, change_key)
    );
    soap_envelope(server_version, &body)
}
