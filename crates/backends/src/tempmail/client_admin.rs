use super::*;

impl TempMailClient {
    /// 管理员代发（`POST /admin/send_mail`，`isAdmin` 绕过 `address_sender` 余额）。
    ///
    /// # Errors
    ///
    /// 当口令为空、网络失败或响应非 2xx 时返回错误。
    pub async fn admin_send_mail(
        &self,
        admin_password: &str,
        from_mail: &str,
        request: &TempMailSendRequest,
    ) -> AppResult<TempMailSendResult> {
        if admin_password.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                "admin password must not be empty",
            ));
        }
        let from_mail = from_mail.trim();
        if from_mail.is_empty() || !from_mail.contains('@') {
            return Err(AppError::validation(
                "TEMPMAIL_FROM_INVALID",
                "from_mail must be a valid address",
            ));
        }
        let body = serde_json::json!({
            "from_mail": from_mail,
            "from_name": request.from_name,
            "to_name": request.to_name,
            "to_mail": request.to_mail,
            "subject": request.subject,
            "content": request.content,
            "is_html": request.is_html,
        });
        let bytes = serde_json::to_vec(&body).map_err(|error| AppError::Internal {
            code: "TEMPMAIL_REQUEST_JSON_INVALID".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
        let response = self
            .http
            .post(self.url("/admin/send_mail"))
            .header("x-admin-auth", admin_password.trim())
            .header("content-type", "application/json")
            .body(bytes)
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        parse_send_result_strict(&value)
    }

    /// 列出发信额度行（`GET /admin/address_sender`）。
    ///
    /// # Errors
    ///
    /// 当口令为空、网络失败或响应非 2xx 时返回错误。
    pub async fn admin_list_address_senders(
        &self,
        admin_password: &str,
        address: Option<&str>,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<TempMailAddressSender>> {
        if admin_password.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                "admin password must not be empty",
            ));
        }
        let mut path = format!("/admin/address_sender?limit={limit}&offset={offset}");
        if let Some(address) = address.map(str::trim).filter(|s| !s.is_empty()) {
            let _ = write!(path, "&address={}", urlencoding::encode(address));
        }
        let response = self
            .http
            .get(self.url(&path))
            .header("x-admin-auth", admin_password.trim())
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        Ok(parse_address_senders(&value))
    }

    /// 更新发信额度（`POST /admin/address_sender`，仅 UPDATE 已有行）。
    ///
    /// `address_id` 是 `address_sender.id`，不是 `address.id`。
    ///
    /// # Errors
    ///
    /// 当口令为空、网络失败或响应非 2xx 时返回错误。
    pub async fn admin_update_address_sender(
        &self,
        admin_password: &str,
        address_id: i64,
        address: &str,
        balance: i64,
        enabled: bool,
    ) -> AppResult<bool> {
        if admin_password.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                "admin password must not be empty",
            ));
        }
        let body = serde_json::json!({
            "address_id": address_id,
            "address": address,
            "balance": balance,
            "enabled": enabled,
        });
        let bytes = serde_json::to_vec(&body).map_err(|error| AppError::Internal {
            code: "TEMPMAIL_REQUEST_JSON_INVALID".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
        let response = self
            .http
            .post(self.url("/admin/address_sender"))
            .header("x-admin-auth", admin_password.trim())
            .header("content-type", "application/json")
            .body(bytes)
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        Ok(value
            .get("success")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true))
    }

    /// 确保地址可发信：申请行 + admin 补 balance/enabled。
    ///
    /// 上游限制：admin API 不能直接 INSERT，须先 `request_send_mail_access` 建行。
    ///
    /// # Errors
    ///
    /// 当申请/查询/更新失败时返回错误。
    pub async fn ensure_send_balance(
        &self,
        jwt: &str,
        admin_password: &str,
        address: &str,
        min_balance: i64,
    ) -> AppResult<TempMailAddressSender> {
        let address = address.trim();
        let min_balance = min_balance.max(1);
        // 1) 用户 API 建行（已存在则 already_requested，忽略）
        let _ = self.request_send_mail_access(jwt).await;
        // 2) 查 address_sender
        let mut rows = self
            .admin_list_address_senders(admin_password, Some(address), 20, 0)
            .await?;
        if rows.is_empty() {
            // 个别部署 request 可能静默失败，再 list 全量按地址匹配
            rows = self
                .admin_list_address_senders(admin_password, None, 100, 0)
                .await?
                .into_iter()
                .filter(|row| row.address.eq_ignore_ascii_case(address))
                .collect();
        }
        let row = rows.into_iter().next().ok_or_else(|| {
            AppError::validation(
                "TEMPMAIL_SENDER_ROW_MISSING",
                format!(
                    "address_sender 行不存在且无法自动创建: {address}。请在上游管理台为该地址开通发信额度。"
                ),
            )
        })?;
        if row.enabled && row.balance >= min_balance {
            return Ok(row);
        }
        // 3) admin UPDATE 余额
        self.admin_update_address_sender(
            admin_password,
            row.id,
            address,
            min_balance.max(row.balance),
            true,
        )
        .await?;
        Ok(TempMailAddressSender {
            id: row.id,
            address: address.to_owned(),
            balance: min_balance.max(row.balance),
            enabled: true,
        })
    }

    /// admin 删除地址（需 admin 口令）。
    ///
    /// # Errors
    ///
    /// 当口令为空、网络失败或响应非 2xx 时返回错误。
    pub async fn admin_delete_address(&self, id: i64, admin_password: &str) -> AppResult<bool> {
        if admin_password.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                "admin password must not be empty",
            ));
        }
        let response = self
            .http
            .delete(self.url(&format!("/admin/delete_address/{id}")))
            .header("x-admin-auth", admin_password.trim())
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        Ok(value
            .get("success")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false))
    }

    /// admin 列出所有地址。
    ///
    /// # Errors
    ///
    /// 当口令为空、网络失败或响应非 2xx/非 JSON 时返回错误。
    pub async fn admin_addresses(
        &self,
        admin_password: &str,
        limit: u32,
        offset: u32,
        query: Option<&str>,
    ) -> AppResult<TempMailAdminPage<TempMailAdminAddress>> {
        if admin_password.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                "admin password must not be empty",
            ));
        }
        let mut path = format!(
            "/admin/address?limit={limit}&offset={offset}&sort_by=updated_at&sort_order=descend"
        );
        if let Some(query) = query.map(str::trim).filter(|value| !value.is_empty()) {
            path.push_str("&query=");
            path.push_str(&urlencoding::encode(query));
        }
        let response = self
            .http
            .get(self.url(&path))
            .header("x-admin-auth", admin_password.trim())
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        Ok(TempMailAdminPage {
            results: parse_admin_addresses(&value),
            count: value
                .get("count")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0),
        })
    }

    /// admin 列出收件，可按地址过滤。
    ///
    /// # Errors
    ///
    /// 当口令为空、网络失败或响应非 2xx/非 JSON 时返回错误。
    pub async fn admin_mails(
        &self,
        admin_password: &str,
        address: Option<&str>,
        limit: u32,
        offset: u32,
    ) -> AppResult<TempMailAdminPage<TempMailMessage>> {
        if admin_password.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                "admin password must not be empty",
            ));
        }
        let mut path = format!("/admin/mails?limit={limit}&offset={offset}");
        if let Some(address) = address.map(str::trim).filter(|value| !value.is_empty()) {
            path.push_str("&address=");
            path.push_str(&urlencoding::encode(address));
        }
        let response = self
            .http
            .get(self.url(&path))
            .header("x-admin-auth", admin_password.trim())
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        Ok(TempMailAdminPage {
            results: parse_mails(&value),
            count: value
                .get("count")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0),
        })
    }

    /// admin 为某地址生成地址级 JWT。
    ///
    /// # Errors
    ///
    /// 当口令为空、网络失败或响应非 2xx/非 JSON 时返回错误。
    pub async fn admin_show_password(&self, id: i64, admin_password: &str) -> AppResult<String> {
        if admin_password.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                "admin password must not be empty",
            ));
        }
        let request = self
            .http
            .get(self.url(&format!("/admin/show_password/{id}")))
            .header("x-admin-auth", admin_password.trim());
        let value = Self::read_receive_json(request, "JWT").await?;
        value
            .get("jwt")
            .and_then(serde_json::Value::as_str)
            .filter(|jwt| !jwt.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| AppError::Internal {
                code: "TEMPMAIL_ADMIN_JWT_MISSING".to_owned(),
                message: "临时邮箱管理接口未返回可用的地址令牌".to_owned(),
                retryable: false,
            })
    }

    /// admin 列出云端已有地址/用户。
    ///
    /// # Errors
    ///
    /// 当口令为空、网络失败或响应非 2xx/非 JSON 时返回错误。
    pub async fn admin_users(
        &self,
        admin_password: &str,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<TempMailAdminUser>> {
        if admin_password.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                "admin password must not be empty",
            ));
        }
        let path = format!("/admin/users?limit={limit}&offset={offset}");
        let response = self
            .http
            .get(self.url(&path))
            .header("x-admin-auth", admin_password.trim())
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        Ok(parse_admin_users(&value))
    }
}
