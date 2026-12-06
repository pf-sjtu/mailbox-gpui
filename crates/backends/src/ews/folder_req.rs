use super::*;

/// 是否按 `FolderClass` 视为邮件夹（可 `FindItem`）。
#[must_use]
pub fn is_mail_folder_class(folder_class: Option<&str>) -> bool {
    match folder_class.map(str::trim).filter(|s| !s.is_empty()) {
        None => true, // 部分服务器不回 FolderClass，默认当作邮件夹
        Some(c) => {
            let lower = c.to_ascii_lowercase();
            // 只要邮件类；排除 Homepage / 便笺 / 裸 IPF（Yammer 根等）
            if lower == "ipf.note" {
                return true;
            }
            if lower.starts_with("ipf.note.") {
                return !lower.contains("outlookhomepage");
            }
            false
        }
    }
}

/// 构造 `MoveFolder` 请求。
///
/// `to_parent`：`None` 表示邮件根（`msgfolderroot`）；`Some(("folder", id))` 为普通 `FolderId`；
/// `Some(("distinguished", name))` 为 DistinguishedFolderId（如 `inbox`）。
#[must_use]
pub fn build_move_folder_request(
    server_version: &str,
    folder_id: &str,
    to_parent: Option<(&str, &str)>,
) -> String {
    let to_folder_xml = match to_parent {
        None => "<t:DistinguishedFolderId Id=\"msgfolderroot\"/>".to_owned(),
        Some(("distinguished", name)) => {
            format!("<t:DistinguishedFolderId Id=\"{}\"/>", xml_escape(name))
        }
        Some((_, id)) => format!("<t:FolderId Id=\"{}\"/>", xml_escape(id)),
    };
    let body = format!(
        "<m:MoveFolder>\
<m:ToFolderId>{to_folder_xml}</m:ToFolderId>\
<m:FolderIds><t:FolderId Id=\"{}\"/></m:FolderIds>\
</m:MoveFolder>",
        xml_escape(folder_id)
    );
    soap_envelope(server_version, &body)
}

/// 构造 `FindFolder`（Deep，从 msgfolderroot 拉整棵邮件文件夹树）。
#[must_use]
pub fn build_find_folder_request(server_version: &str) -> String {
    let body = "\
<m:FindFolder Traversal=\"Deep\">\
<m:FolderShape>\
<t:BaseShape>Default</t:BaseShape>\
<t:AdditionalProperties>\
<t:FieldURI FieldURI=\"folder:DisplayName\"/>\
<t:FieldURI FieldURI=\"folder:FolderClass\"/>\
<t:FieldURI FieldURI=\"folder:TotalCount\"/>\
<t:FieldURI FieldURI=\"folder:UnreadCount\"/>\
<t:FieldURI FieldURI=\"folder:ParentFolderId\"/>\
</t:AdditionalProperties>\
</m:FolderShape>\
<m:ParentFolderIds><t:DistinguishedFolderId Id=\"msgfolderroot\"/></m:ParentFolderIds>\
</m:FindFolder>";
    soap_envelope(server_version, body)
}

fn folder_id_attribute(tag: &quick_xml::events::BytesStart<'_>) -> Option<String> {
    tag.attributes().flatten().find_map(|attr| {
        (local_name(attr.key.as_ref()) == "Id")
            .then(|| xml_unescape(&String::from_utf8_lossy(&attr.value)))
    })
}

/// 从 `FindFolder` 响应解析文件夹列表。
///
/// # Errors
///
/// XML 解析失败时返回错误。
pub fn parse_find_folder_response(xml: &str) -> AppResult<Vec<EwsFolder>> {
    use quick_xml::events::Event;
    use quick_xml::reader::Reader;

    require_ews_success(xml, "EWS_FIND_FOLDER_FAILED")?;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut folders = Vec::new();
    let mut current: Option<EwsFolder> = None;
    let mut text_target: Option<&'static str> = None;

    loop {
        match reader
            .read_event()
            .map_err(|error| parse_error(error.to_string()))?
        {
            Event::Eof => break,
            event @ (Event::Start(_) | Event::Empty(_)) => {
                let is_empty = matches!(event, Event::Empty(_));
                let (Event::Start(tag) | Event::Empty(tag)) = &event else {
                    unreachable!()
                };
                let name = local_name(tag.name().as_ref());
                match name.as_str() {
                    "Folder" | "SearchFolder" => {
                        current = Some(EwsFolder::default());
                        text_target = None;
                    }
                    // 非邮件容器：占位后在 End 丢弃
                    "CalendarFolder" | "ContactsFolder" | "TasksFolder" => {
                        current = Some(EwsFolder {
                            folder_class: Some(format!("skip:{name}")),
                            ..EwsFolder::default()
                        });
                        text_target = None;
                    }
                    "FolderId" => {
                        if let Some(folder) = current.as_mut()
                            && let Some(id) = folder_id_attribute(tag)
                        {
                            folder.path = format!("ews:{id}");
                            folder.folder_id = Some(id);
                        }
                    }
                    "ParentFolderId" => {
                        if let Some(folder) = current.as_mut() {
                            folder.parent_folder_id = folder_id_attribute(tag);
                        }
                    }
                    "DisplayName" if !is_empty => {
                        let value = reader
                            .read_text(tag.name())
                            .map_err(|error| parse_error(error.to_string()))?;
                        if let Some(folder) = current.as_mut() {
                            folder.display_name =
                                xml_unescape(&String::from_utf8_lossy(value.as_ref()));
                        }
                        text_target = None;
                    }
                    "FolderClass" if !is_empty => text_target = Some("class"),
                    "TotalCount" if !is_empty => text_target = Some("total"),
                    "UnreadCount" if !is_empty => text_target = Some("unread"),
                    _ => {}
                }
            }
            Event::Text(text) => {
                if let (Some(target), Some(folder)) = (text_target.take(), current.as_mut()) {
                    let value = xml_unescape(&String::from_utf8_lossy(text.as_ref()));
                    match target {
                        "class" => folder.folder_class = Some(value),
                        "total" => folder.total_count = value.parse().ok(),
                        "unread" => folder.unread_count = value.parse().ok(),
                        _ => {}
                    }
                }
            }
            Event::End(tag) => {
                let name = local_name(tag.name().as_ref());
                if matches!(
                    name.as_str(),
                    "Folder" | "SearchFolder" | "CalendarFolder" | "ContactsFolder" | "TasksFolder"
                ) && let Some(folder) = current.take()
                {
                    let class = folder.folder_class.as_deref();
                    let skip = class.is_some_and(|c| c.starts_with("skip:"))
                        || !is_mail_folder_class(class);
                    if !skip
                        && folder.folder_id.as_ref().is_some_and(|id| !id.is_empty())
                        && !folder.display_name.trim().is_empty()
                    {
                        let mut folder = folder;
                        folder.special_use = heuristic_special_use(
                            &folder.display_name,
                            folder.folder_class.as_deref(),
                        );
                        folders.push(folder);
                    }
                }
                text_target = None;
            }
            _ => {}
        }
    }
    Ok(folders)
}

/// 根据显示名猜测 SPECIAL-USE。
#[must_use]
pub fn heuristic_special_use(display_name: &str, _folder_class: Option<&str>) -> Option<String> {
    let n = display_name.trim().to_ascii_lowercase();
    match n.as_str() {
        "inbox" | "收件箱" => Some("inbox".to_owned()),
        "sent items" | "sent" | "已发送" | "已发送邮件" => Some("sent".to_owned()),
        "drafts" | "草稿" | "草稿箱" => Some("drafts".to_owned()),
        "deleted items" | "trash" | "已删除" | "已删除邮件" | "回收站" => {
            Some("trash".to_owned())
        }
        "junk email" | "junk" | "spam" | "垃圾邮件" | "垃圾箱" => Some("junk".to_owned()),
        "archive" | "归档" => Some("archive".to_owned()),
        _ => None,
    }
}

/// 公司邮箱常用 distinguished 文件夹种子（无需 `FindFolder` 即可落本地侧栏）。
#[must_use]
pub fn distinguished_folder_seeds() -> Vec<EwsFolder> {
    vec![
        EwsFolder {
            path: "inbox".to_owned(),
            display_name: "收件箱".to_owned(),
            special_use: Some("inbox".to_owned()),
            ..EwsFolder::default()
        },
        EwsFolder {
            path: "sentitems".to_owned(),
            display_name: "已发送".to_owned(),
            special_use: Some("sent".to_owned()),
            ..EwsFolder::default()
        },
        EwsFolder {
            path: "drafts".to_owned(),
            display_name: "草稿".to_owned(),
            special_use: Some("drafts".to_owned()),
            ..EwsFolder::default()
        },
        EwsFolder {
            path: "deleteditems".to_owned(),
            display_name: "已删除".to_owned(),
            special_use: Some("trash".to_owned()),
            ..EwsFolder::default()
        },
        EwsFolder {
            path: "junkemail".to_owned(),
            display_name: "垃圾邮件".to_owned(),
            special_use: Some("junk".to_owned()),
            ..EwsFolder::default()
        },
    ]
}
