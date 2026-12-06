use super::*;

impl EwsClient {
    /// `MoveItem`：把邮件移到 distinguished 夹或 `FolderId`。
    ///
    /// # Errors
    ///
    /// 当网络、鉴权或服务端失败时返回错误。
    pub async fn move_item(
        &self,
        auth: &EwsAuth,
        item_id: &str,
        to_distinguished: Option<&str>,
        to_folder_id: Option<&str>,
    ) -> AppResult<String> {
        let change_key = self.refresh_change_key(auth, item_id).await?;
        let body = build_move_item_request(
            &self.config.server_version,
            item_id,
            &change_key,
            to_distinguished,
            to_folder_id,
        );
        let response = self.post_soap_write(auth, &body).await?;
        if let Err(error) = require_ews_success(&response, "EWS_MOVE_ITEM_FAILED") {
            return Err(AppError::validation(
                "EWS_MOVE_ITEM_FAILED",
                error.to_string(),
            ));
        }
        parse_move_item_response(&response).map_err(|error| match &error {
            AppError::Network { .. } | AppError::Internal { .. } => AppError::Network {
                code: "EWS_WRITE_OUTCOME_UNKNOWN".to_owned(),
                message: error.to_string(),
                retryable: false,
            },
            _ => error,
        })
    }

    /// `CopyItem`：把邮件复制到 distinguished 夹或 `FolderId`，源邮件保留。
    ///
    /// # Errors
    ///
    /// 当网络、鉴权或服务端失败时返回错误。
    pub async fn copy_item(
        &self,
        auth: &EwsAuth,
        item_id: &str,
        to_distinguished: Option<&str>,
        to_folder_id: Option<&str>,
    ) -> AppResult<String> {
        let change_key = self.refresh_change_key(auth, item_id).await?;
        let body = build_copy_item_request(
            &self.config.server_version,
            item_id,
            &change_key,
            to_distinguished,
            to_folder_id,
        );
        let response = self.post_soap(auth, &body).await?;
        parse_copy_item_response(&response)
    }

    /// `CreateItem SaveOnly`：把 RFC822 存为草稿，返回新 `ItemId`。
    ///
    /// # Errors
    ///
    /// 当网络、鉴权或服务端失败、或响应缺少 `ItemId` 时返回错误。
    pub async fn create_item_save_draft(
        &self,
        auth: &EwsAuth,
        rfc822: &[u8],
        to_distinguished: Option<&str>,
        to_folder_id: Option<&str>,
    ) -> AppResult<String> {
        let body = build_create_item_save_draft_request(
            &self.config.server_version,
            rfc822,
            to_distinguished,
            to_folder_id,
        );
        let response = self.post_soap(auth, &body).await?;
        parse_create_item_save_draft_response(&response)
    }

    /// `DeleteItem HardDelete`：从服务端永久删除。Item 已不存在时视为成功。
    ///
    /// # Errors
    ///
    /// 当网络、鉴权或服务端失败（非 ItemNotFound）时返回错误。
    pub async fn delete_item(&self, auth: &EwsAuth, item_id: &str) -> AppResult<()> {
        let change_key = match self.refresh_change_key(auth, item_id).await {
            Ok(key) => key,
            Err(error) if ews_error_is_item_missing(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        let body = build_delete_item_request(&self.config.server_version, item_id, &change_key);
        let response = self.post_soap(auth, &body).await?;
        parse_delete_item_response(&response)
    }

    pub(crate) async fn refresh_change_key(
        &self,
        auth: &EwsAuth,
        item_id: &str,
    ) -> AppResult<String> {
        let body = build_get_item_id_only_request(&self.config.server_version, item_id);
        let response = self.post_soap(auth, &body).await?;
        require_ews_success(&response, "EWS_GET_ITEM_FAILED")?;
        let items = parse_items_response(&response)?;
        items
            .first()
            .map(|item| item.change_key.clone())
            .filter(|key| !key.is_empty())
            .ok_or_else(|| network_error("EWS_CHANGE_KEY_MISSING", "GetItem returned no ChangeKey"))
    }

    /// `CreateItem MessageDisposition=SendAndSaveCopy`：用 RFC822 MIME 经 EWS 发送。
    ///
    /// # Errors
    ///
    /// 当网络、鉴权或服务端返回 Error 时返回错误。
    pub async fn send_rfc822(&self, auth: &EwsAuth, rfc822: &[u8]) -> AppResult<()> {
        let body = build_create_item_send_request(&self.config.server_version, rfc822);
        let response = self.post_soap(auth, &body).await?;
        parse_create_item_send_response(&response)
    }
}
