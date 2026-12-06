use super::preview::PREVIEW_PROPERTY;
use super::*;
use quick_xml::{events::Event, reader::Reader};

/// EWS 文件夹增量中的一条有序变化。
#[derive(Debug)]
pub enum EwsFolderChange {
    /// 新增或更新的邮件信封。
    Upsert(EwsItem),
    /// 从此文件夹移除的项目。
    Delete(String),
    /// 更新已读标志。
    ReadFlag {
        /// 当前文件夹内的 EWS 项目标识。
        item_id: String,
        /// 服务端最新的已读状态。
        is_read: bool,
    },
}

/// 一页可持久化的文件夹变化。
#[derive(Debug)]
pub struct EwsFolderChanges {
    /// 服务端返回的下一页起点。
    pub state: String,
    /// 服务端已返回当前全部变化。
    pub complete: bool,
    /// 按服务端顺序应用。
    pub changes: Vec<EwsFolderChange>,
}

impl EwsClient {
    /// 有界读取文件夹项目变化。
    ///
    /// # Errors
    ///
    /// 网络、服务端状态失效或响应缺少断点时返回错误。
    pub async fn sync_folder_items(
        &self,
        auth: &EwsAuth,
        folder_id: &str,
        distinguished: bool,
        state: Option<&str>,
        limit: u32,
    ) -> AppResult<EwsFolderChanges> {
        let tag = if distinguished {
            "DistinguishedFolderId"
        } else {
            "FolderId"
        };
        let folder_id = xml_escape(folder_id);
        let state = state.map_or_else(String::new, |state| {
            format!("<m:SyncState>{}</m:SyncState>", xml_escape(state))
        });
        let body = format!(
            "<m:SyncFolderItems><m:ItemShape><t:BaseShape>Default</t:BaseShape>{PREVIEW_PROPERTY}\
             </m:ItemShape><m:SyncFolderId><t:{tag} Id=\"{folder_id}\"/></m:SyncFolderId>\
             {state}<m:MaxChangesReturned>{limit}</m:MaxChangesReturned>\
             <m:SyncScope>NormalItems</m:SyncScope></m:SyncFolderItems>"
        );
        let response = self
            .post_with_preview_fallback(
                auth,
                &soap_envelope(&self.config.server_version, &body),
                &self.preview_support.sync_rejected,
            )
            .await?;
        parse_sync_changes(&response)
    }
}

fn parse_sync_changes(xml: &str) -> AppResult<EwsFolderChanges> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut state = None;
    let mut complete = None;
    let mut code = None;
    let mut changes = Vec::new();
    loop {
        match reader
            .read_event()
            .map_err(|error| parse_error(error.to_string()))?
        {
            Event::Eof => break,
            Event::Start(tag) => {
                let name = local_name(tag.name().as_ref());
                if !matches!(
                    name.as_str(),
                    "ResponseCode"
                        | "SyncState"
                        | "IncludesLastItemInRange"
                        | "Create"
                        | "Update"
                        | "Delete"
                        | "ReadFlagChange"
                ) {
                    continue;
                }
                let value = reader
                    .read_text(tag.name())
                    .map_err(|error| parse_error(error.to_string()))?;
                let value = value
                    .xml10_content()
                    .map_err(|error| parse_error(error.to_string()))?;
                match name.as_str() {
                    "ResponseCode" => code = Some(value.into_owned()),
                    "SyncState" => state = Some(xml_unescape(&value)),
                    "IncludesLastItemInRange" => complete = value.trim().parse().ok(),
                    "Create" | "Update" => changes.extend(
                        parse_items_response(&value)?
                            .into_iter()
                            .map(EwsFolderChange::Upsert),
                    ),
                    "Delete" => changes.push(EwsFolderChange::Delete(change_item_id(&value)?)),
                    "ReadFlagChange" => {
                        let item_id = change_item_id(&value)?;
                        let is_read = read_change_flag(&value)?;
                        changes.push(EwsFolderChange::ReadFlag { item_id, is_read });
                    }
                    _ => unreachable!(),
                }
            }
            _ => {}
        }
    }
    match code.as_deref() {
        Some("NoError") => {}
        Some(code) => return Err(network_error("EWS_SYNC_FOLDER_ITEMS_FAILED", code)),
        None => return Err(parse_error("SyncFolderItems response has no ResponseCode")),
    }
    Ok(EwsFolderChanges {
        state: state
            .filter(|state| !state.is_empty())
            .ok_or_else(|| parse_error("SyncFolderItems response has no SyncState"))?,
        complete: complete
            .ok_or_else(|| parse_error("SyncFolderItems response has no range status"))?,
        changes,
    })
}

fn change_item_id(xml: &str) -> AppResult<String> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader
            .read_event()
            .map_err(|error| parse_error(error.to_string()))?
        {
            Event::Start(tag) | Event::Empty(tag)
                if local_name(tag.name().as_ref()) == "ItemId" =>
            {
                for attr in tag.attributes() {
                    let attr = attr.map_err(|error| parse_error(error.to_string()))?;
                    if attr.key.as_ref() == b"Id" && !attr.value.is_empty() {
                        return Ok(xml_unescape(&String::from_utf8_lossy(&attr.value)));
                    }
                }
            }
            Event::Eof => return Err(parse_error("SyncFolderItems change omitted ItemId")),
            _ => {}
        }
    }
}

fn read_change_flag(xml: &str) -> AppResult<bool> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader
            .read_event()
            .map_err(|error| parse_error(error.to_string()))?
        {
            Event::Start(tag) if local_name(tag.name().as_ref()) == "IsRead" => {
                let text = reader
                    .read_text(tag.name())
                    .map_err(|error| parse_error(error.to_string()))?;
                let text = text
                    .xml10_content()
                    .map_err(|error| parse_error(error.to_string()))?;
                return text
                    .trim()
                    .parse()
                    .map_err(|_| parse_error("invalid IsRead value"));
            }
            Event::Eof => return Err(parse_error("ReadFlagChange omitted IsRead")),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ordered_changes_and_resume_state() {
        let response = r#"<m:SyncFolderItemsResponseMessage><m:ResponseCode>NoError</m:ResponseCode>
            <m:SyncState>next=</m:SyncState><m:IncludesLastItemInRange>false</m:IncludesLastItemInRange>
            <m:Changes><t:Create><t:Message><t:ItemId Id="old"/><t:Subject>主题</t:Subject></t:Message></t:Create>
            <t:ReadFlagChange><t:ItemId Id="old"/><t:IsRead>true</t:IsRead></t:ReadFlagChange>
            <t:Delete><t:ItemId Id="old"/></t:Delete>
            <t:Update><t:Message><t:ItemId Id="new"/></t:Message></t:Update></m:Changes>
            </m:SyncFolderItemsResponseMessage>"#;
        let page = parse_sync_changes(response).expect("valid sync response");
        assert_eq!(page.state, "next=");
        assert!(!page.complete);
        assert!(
            matches!(page.changes.as_slice(), [EwsFolderChange::Upsert(item), EwsFolderChange::ReadFlag { is_read: true, .. }, EwsFolderChange::Delete(_), EwsFolderChange::Upsert(_)] if item.subject == "主题")
        );
    }
}
