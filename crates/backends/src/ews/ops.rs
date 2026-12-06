use super::*;

impl EwsClient {
    /// 确认用户指定的普通文件夹仍以原名直接位于邮件根。
    ///
    /// # Errors
    ///
    /// 身份发生变化、服务器拒绝读取或响应不完整时返回错误。
    pub async fn verify_empty_folder_identity(
        &self,
        auth: &EwsAuth,
        folder_id: &str,
        expected_name: &str,
    ) -> AppResult<EwsFolder> {
        let body = soap_envelope(
            &self.config.server_version,
            &format!(
                "<m:GetFolder><m:FolderShape><t:BaseShape>Default</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"folder:ParentFolderId\"/><t:FieldURI FieldURI=\"folder:TotalCount\"/></t:AdditionalProperties></m:FolderShape><m:FolderIds><t:FolderId Id=\"{}\"/><t:DistinguishedFolderId Id=\"msgfolderroot\"/></m:FolderIds></m:GetFolder>",
                xml_escape(folder_id),
            ),
        );
        let changed = || {
            AppError::validation(
                "EWS_EMPTY_IDENTITY_CHANGED",
                "The folder changed or no longer exists. Sync folders and assign the role again.",
            )
        };
        let response = self.post_soap(auth, &body).await?;
        if super::xml::ews_response_item_missing(&response)
            || response.contains("ErrorFolderNotFound")
        {
            return Err(changed());
        }
        let folders = parse_find_folder_response(&response)?;
        let [folder, root] = folders.as_slice() else {
            return Err(changed());
        };
        if folder.folder_id.as_deref() != Some(folder_id)
            || folder.display_name != expected_name
            || root.folder_id.as_deref() == Some(folder_id)
            || folder.parent_folder_id.as_ref() != root.folder_id.as_ref()
        {
            return Err(changed());
        }
        Ok(folder.clone())
    }

    /// 读取标准文件夹的真实 ID 和总数。
    ///
    /// # Errors
    ///
    /// `GetFolder` 失败或未返回可识别的文件夹。
    pub async fn read_empty_distinguished_folder(
        &self,
        auth: &EwsAuth,
        name: &str,
    ) -> AppResult<EwsFolder> {
        let body = soap_envelope(
            &self.config.server_version,
            &format!(
                "<m:GetFolder><m:FolderShape><t:BaseShape>Default</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"folder:TotalCount\"/></t:AdditionalProperties></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"{}\"/></m:FolderIds></m:GetFolder>",
                xml_escape(name),
            ),
        );
        let response = self.post_soap(auth, &body).await?;
        let mut folders = parse_find_folder_response(&response)?;
        if folders.len() != 1 {
            return Err(AppError::validation(
                "EWS_EMPTY_COUNT_UNAVAILABLE",
                "GetFolder did not return exactly one folder.",
            ));
        }
        Ok(folders.remove(0))
    }

    /// 永久删除指定文件夹中的邮件，保留子文件夹。
    ///
    /// # Errors
    ///
    /// 远端拒绝、传输失败或响应没有确认成功时返回错误。
    pub async fn empty_folder(
        &self,
        auth: &EwsAuth,
        distinguished: Option<&str>,
        folder_id: Option<&str>,
    ) -> AppResult<()> {
        let folder = match (distinguished, folder_id) {
            (Some(name), None) => format!("<t:DistinguishedFolderId Id=\"{}\"/>", xml_escape(name)),
            (None, Some(id)) => format!("<t:FolderId Id=\"{}\"/>", xml_escape(id)),
            _ => {
                return Err(AppError::validation(
                    "EWS_EMPTY_TARGET",
                    "EmptyFolder requires one target",
                ));
            }
        };
        let body = soap_envelope(
            &self.config.server_version,
            &format!(
                "<m:EmptyFolder DeleteType=\"HardDelete\" DeleteSubFolders=\"false\"><m:FolderIds>{folder}</m:FolderIds></m:EmptyFolder>"
            ),
        );
        let response = self.post_soap_write(auth, &body).await?;
        require_folder_write_success(&response, "EmptyFolder", "EWS_EMPTY_FOLDER_FAILED")
    }

    /// `FindItem`：列举某 distinguished 文件夹（如 `inbox`）的邮件。
    ///
    /// # Errors
    ///
    /// 当网络或解析失败时返回错误。
    pub async fn find_items(
        &self,
        auth: &EwsAuth,
        distinguished_folder_id: &str,
        max_entries: u32,
        offset: u32,
    ) -> AppResult<Vec<EwsItem>> {
        let body = build_find_item_request(
            &self.config.server_version,
            distinguished_folder_id,
            max_entries,
            offset,
        );
        let response = self
            .post_with_preview_fallback(auth, &body, &self.preview_support.find_rejected)
            .await?;
        parse_items_response(&response)
    }

    /// `FindItem`：按服务端 `FolderId` 列举邮件。
    ///
    /// # Errors
    ///
    /// 当网络或解析失败时返回错误。
    pub async fn find_items_by_folder_id(
        &self,
        auth: &EwsAuth,
        folder_id: &str,
        max_entries: u32,
        offset: u32,
    ) -> AppResult<Vec<EwsItem>> {
        let body = build_find_item_by_folder_id_request(
            &self.config.server_version,
            folder_id,
            max_entries,
            offset,
        );
        let response = self
            .post_with_preview_fallback(auth, &body, &self.preview_support.find_rejected)
            .await?;
        parse_items_response(&response)
    }

    /// `FindFolder`：从 msgfolderroot Deep 枚举邮件文件夹树。
    ///
    /// # Errors
    ///
    /// 当网络或解析失败时返回错误。
    pub async fn find_folders(&self, auth: &EwsAuth) -> AppResult<Vec<EwsFolder>> {
        let body = build_find_folder_request(&self.config.server_version);
        let response = self.post_soap(auth, &body).await?;
        parse_find_folder_response(&response)
    }

    /// `MoveFolder`：将文件夹移到新父级。
    ///
    /// `to_parent`：`None` → msgfolderroot；`Some(("folder", id))` / `Some(("distinguished", name))`。
    ///
    /// # Errors
    ///
    /// 当网络、鉴权或服务端失败时返回错误。
    pub async fn move_folder(
        &self,
        auth: &EwsAuth,
        folder_id: &str,
        to_parent: Option<(&str, &str)>,
    ) -> AppResult<()> {
        let body = build_move_folder_request(&self.config.server_version, folder_id, to_parent);
        let response = self.post_soap_write(auth, &body).await?;
        require_folder_write_success(&response, "MoveFolder", "EWS_MOVE_FOLDER_FAILED")
    }

    /// `GetItem`：按 EWS `ItemId` 取回正文。
    ///
    /// # Errors
    ///
    /// 当网络、鉴权或解析失败时返回错误。
    pub async fn get_item_body(&self, auth: &EwsAuth, item_id: &str) -> AppResult<EwsBody> {
        let body = build_get_item_request(&self.config.server_version, item_id);
        let response = self.post_soap(auth, &body).await?;
        if response.contains("ErrorInvalidPropertyRequest")
            || response.contains("ErrorUnsupportedPathForQuery")
            || response.contains("ErrorInvalidPropertyForOperation")
        {
            let body = super::item_req::build_get_item_request_with_shape(
                &self.config.server_version,
                item_id,
                "Default",
                true,
            );
            return parse_get_item_body(&self.post_soap(auth, &body).await?);
        }
        parse_get_item_body(&response)
    }

    /// `GetItem`：读取稳定身份与父文件夹，不下载正文。
    ///
    /// # Errors
    ///
    /// 网络、鉴权或服务端响应未包含稳定身份时返回错误。
    pub async fn get_item_identity(
        &self,
        auth: &EwsAuth,
        item_id: &str,
    ) -> AppResult<EwsItemIdentity> {
        let body = build_get_item_identity_request(&self.config.server_version, item_id);
        let response = self.post_soap(auth, &body).await?;
        parse_get_item_identity_response(&response)
    }

    /// `UpdateItem`：设置某邮件已读标志。
    ///
    /// # Errors
    ///
    /// 当网络失败或服务端返回错误时返回错误。
    pub async fn mark_read(
        &self,
        auth: &EwsAuth,
        item_id: &str,
        change_key: &str,
        is_read: bool,
    ) -> AppResult<()> {
        self.update_item_flags(auth, item_id, change_key, Some(is_read), None)
            .await
    }

    /// `UpdateItem`：已读和/或旗标。
    ///
    /// # Errors
    ///
    /// 当网络失败或服务端返回错误时返回错误。
    pub async fn update_item_flags(
        &self,
        auth: &EwsAuth,
        item_id: &str,
        change_key: &str,
        seen: Option<bool>,
        flagged: Option<bool>,
    ) -> AppResult<()> {
        if seen.is_none() && flagged.is_none() {
            return Ok(());
        }
        let change_key = if change_key.is_empty() {
            self.refresh_change_key(auth, item_id).await?
        } else {
            change_key.to_owned()
        };
        let body = build_update_item_flags_request(
            &self.config.server_version,
            item_id,
            &change_key,
            seen,
            flagged,
        );
        let response = self.post_soap(auth, &body).await?;
        require_ews_success(&response, "EWS_UPDATE_ITEM_FAILED")
    }
}

fn require_folder_write_success(
    response: &str,
    operation: &str,
    rejection_code: &str,
) -> AppResult<()> {
    if let Err(error) = require_ews_success(response, rejection_code) {
        return Err(AppError::validation(rejection_code, error.to_string()));
    }
    if !response.contains(&format!("{operation}ResponseMessage"))
        || !response.contains("ResponseCode>NoError</")
        || !(response.contains("ResponseClass=\"Success\"")
            || response.contains("ResponseClass='Success'"))
    {
        return Err(AppError::Network {
            code: "EWS_WRITE_OUTCOME_UNKNOWN".to_owned(),
            message: format!("Missing successful {operation} response"),
            retryable: false,
        });
    }
    Ok(())
}
