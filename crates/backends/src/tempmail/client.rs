use super::*;

impl TempMailClient {
    /// 创建客户端。
    #[must_use]
    pub fn new(config: TempMailServiceConfig, http: reqwest::Client) -> Self {
        Self { config, http }
    }

    /// 用默认 HTTP 客户端按 Worker 基址创建。
    ///
    /// # Errors
    ///
    /// 当构造 HTTP 客户端失败时返回错误。
    pub fn with_base_url(worker_base_url: impl Into<String>) -> AppResult<Self> {
        Self::with_base_url_proxied(worker_base_url, None)
    }

    /// 用可选账户级代理 URL 按 Worker 基址创建。
    ///
    /// # Errors
    ///
    /// 当代理 URL 非法或构造 HTTP 客户端失败时返回错误。
    pub fn with_base_url_proxied(
        worker_base_url: impl Into<String>,
        proxy_url: Option<&str>,
    ) -> AppResult<Self> {
        let http = crate::proxied_http_client(proxy_url)?;
        Ok(Self::new(
            TempMailServiceConfig {
                worker_base_url: worker_base_url.into(),
            },
            http,
        ))
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!(
            "{}{path}",
            self.config.worker_base_url.trim_end_matches('/')
        )
    }

    /// 读取开放设置（含可用域名），同时用作连通性校验。
    ///
    /// # Errors
    ///
    /// 当网络失败或响应非 2xx/非 JSON 时返回错误。
    pub async fn settings(&self) -> AppResult<TempMailSettings> {
        let response = self
            .http
            .get(self.url("/open_api/settings"))
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        Ok(parse_settings(&value))
    }

    /// 创建新临时地址（用户 API，匿名）。`name`/`domain` 为空则由服务端决定。
    ///
    /// # Errors
    ///
    /// 当网络失败或响应非 2xx/非 JSON 时返回错误。
    pub async fn create_address(
        &self,
        name: Option<&str>,
        domain: Option<&str>,
    ) -> AppResult<TempMailAddressCreated> {
        let body = serde_json::to_vec(&new_address_body(name, domain)).map_err(|error| {
            AppError::Internal {
                code: "TEMPMAIL_REQUEST_JSON_INVALID".to_owned(),
                message: error.to_string(),
                retryable: false,
            }
        })?;
        let response = self
            .http
            .post(self.url("/api/new_address"))
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        self.read_json(response).await
    }

    /// 按地址 JWT 拉取邮件分页。
    ///
    /// # Errors
    ///
    /// 当 JWT 为空、请求失败、页结构无效或邮件 ID 不可用时返回错误。
    pub async fn list_mails(
        &self,
        jwt: &str,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<TempMailMessage>> {
        if jwt.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_JWT_EMPTY",
                "temp mail jwt must not be empty",
            ));
        }
        let path = format!("/api/mails?limit={limit}&offset={offset}");
        let request = self.http.get(self.url(&path)).bearer_auth(jwt);
        let value = Self::read_receive_json(request, "INBOX").await?;
        parse_inbox_page(&value)
    }

    /// 读取单封临时邮件详情。
    ///
    /// # Errors
    ///
    /// 当 JWT 为空、网络失败或响应非 2xx/非 JSON 时返回错误。
    pub async fn mail_detail(&self, jwt: &str, mail_id: i64) -> AppResult<TempMailMessage> {
        if jwt.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_JWT_EMPTY",
                "temp mail jwt must not be empty",
            ));
        }
        let response = self
            .http
            .get(self.url(&format!("/api/mail/{mail_id}")))
            .bearer_auth(jwt)
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        parse_mail_detail(&value).ok_or_else(|| AppError::Internal {
            code: "TEMPMAIL_MAIL_DETAIL_INVALID".to_owned(),
            message: format!("temp mail detail missing required fields: {value}"),
            retryable: false,
        })
    }

    /// 使用临时邮箱发送邮件（地址 JWT）。
    ///
    /// # Errors
    ///
    /// 当 JWT 为空、发送通道未配置、限流、余额不足、网络失败或响应非 2xx/非 JSON 时返回错误。
    pub async fn send_mail(
        &self,
        jwt: &str,
        request: &TempMailSendRequest,
    ) -> AppResult<TempMailSendResult> {
        if jwt.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_JWT_EMPTY",
                "temp mail jwt must not be empty",
            ));
        }
        let body = serde_json::to_vec(request).map_err(|error| AppError::Internal {
            code: "TEMPMAIL_REQUEST_JSON_INVALID".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
        let response = self
            .http
            .post(self.url("/api/send_mail"))
            .bearer_auth(jwt)
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        parse_send_result_strict(&value)
    }

    /// 用户侧申请发信额度（`POST /api/request_send_mail_access`）。
    ///
    /// 会在 `address_sender` 建行（若 `DEFAULT_SEND_BALANCE=0` 则 balance=0/enabled=0）。
    ///
    /// # Errors
    ///
    /// 当 JWT 为空、网络失败或响应非 2xx 时返回错误。
    pub async fn request_send_mail_access(&self, jwt: &str) -> AppResult<String> {
        if jwt.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_JWT_EMPTY",
                "temp mail jwt must not be empty",
            ));
        }
        let response = self
            .http
            .post(self.url("/api/request_send_mail_access"))
            .bearer_auth(jwt)
            .header("content-type", "application/json")
            .body(b"{}".to_vec())
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        // 200 + {status:ok} / 400 already_requested 都视为“行已存在”
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| network_error("TEMPMAIL_BODY_READ_FAILED", error.to_string(), true))?;
        if status.is_success() {
            return Ok(body);
        }
        let lower = body.to_ascii_lowercase();
        if status.as_u16() == 400
            && (lower.contains("already") || lower.contains("requested") || lower.contains("存在"))
        {
            return Ok(body);
        }
        Err(network_error(
            "TEMPMAIL_HTTP_STATUS_FAILED",
            format!("request_send_mail_access HTTP {status}: {body}"),
            status.is_server_error(),
        ))
    }

    /// 读取临时邮箱已发送分页。
    ///
    /// # Errors
    ///
    /// 当 JWT 为空、请求失败、页结构无效或邮件 ID 不可用时返回错误。
    pub async fn sendbox(
        &self,
        jwt: &str,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<TempMailSentMessage>> {
        if jwt.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_JWT_EMPTY",
                "temp mail jwt must not be empty",
            ));
        }
        let path = format!("/api/sendbox?limit={limit}&offset={offset}");
        let request = self.http.get(self.url(&path)).bearer_auth(jwt);
        let value = Self::read_receive_json(request, "SENT").await?;
        parse_sent_page(&value)
    }

    /// 删除当前 JWT 对应的临时地址。
    ///
    /// # Errors
    ///
    /// 当 JWT 为空、网络失败或响应非 2xx 时返回错误。
    pub async fn delete_address(&self, jwt: &str) -> AppResult<bool> {
        if jwt.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_JWT_EMPTY",
                "temp mail jwt must not be empty",
            ));
        }
        let response = self
            .http
            .delete(self.url("/api/delete_address"))
            .bearer_auth(jwt)
            .send()
            .await
            .map_err(|error| network_error("TEMPMAIL_HTTP_FAILED", error.to_string(), true))?;
        let value: serde_json::Value = self.read_json(response).await?;
        Ok(value
            .get("success")
            .or_else(|| value.get("ok"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true))
    }

    /// 收信相关 GET 的错误只描述阶段和状态，不回显 URL、凭据或响应内容。
    pub(crate) async fn read_receive_json(
        request: reqwest::RequestBuilder,
        stage: &str,
    ) -> AppResult<serde_json::Value> {
        let response = request.send().await.map_err(|error| {
            let kind = if error.is_timeout() {
                "HEADERS_TIMEOUT"
            } else {
                "HEADERS_FAILED"
            };
            network_error(
                &format!("TEMPMAIL_{stage}_{kind}"),
                "临时邮箱未能取得 HTTP 响应",
                !error.is_builder() && !error.is_redirect(),
            )
        })?;
        let status = response.status();
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(AppError::Auth {
                code: format!("TEMPMAIL_{stage}_AUTH_FAILED"),
                message: format!("临时邮箱认证被拒绝（HTTP {}）", status.as_u16()),
                retryable: false,
            });
        }
        if !status.is_success() {
            return Err(network_error(
                &format!("TEMPMAIL_{stage}_HTTP_STATUS_FAILED"),
                format!("临时邮箱服务返回 HTTP {}", status.as_u16()),
                matches!(
                    status,
                    StatusCode::INTERNAL_SERVER_ERROR
                        | StatusCode::BAD_GATEWAY
                        | StatusCode::SERVICE_UNAVAILABLE
                        | StatusCode::GATEWAY_TIMEOUT
                ),
            ));
        }
        let body = response.text().await.map_err(|error| {
            let kind = if error.is_timeout() {
                "BODY_TIMEOUT"
            } else {
                "BODY_READ_FAILED"
            };
            network_error(
                &format!("TEMPMAIL_{stage}_{kind}"),
                "临时邮箱响应体未能完整读取",
                error.is_timeout() || error.is_body() || error.is_decode(),
            )
        })?;
        serde_json::from_str(&body).map_err(|_| AppError::Internal {
            code: format!("TEMPMAIL_{stage}_JSON_INVALID"),
            message: "临时邮箱响应不是有效 JSON".to_owned(),
            retryable: false,
        })
    }

    pub(crate) async fn read_json<T: for<'de> Deserialize<'de>>(
        &self,
        response: reqwest::Response,
    ) -> AppResult<T> {
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| network_error("TEMPMAIL_BODY_READ_FAILED", error.to_string(), true))?;
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(AppError::Auth {
                code: "TEMPMAIL_AUTH_FAILED".to_owned(),
                message: body,
                retryable: false,
            });
        }
        if !status.is_success() {
            let lower = body.to_ascii_lowercase();
            let message = if lower.contains("no balance") {
                format!(
                    "临时邮箱发送失败：该地址发信余额不足（No balance）。\
                     需在上游 address_sender 开通并设置 balance>0，\
                     或配置管理员口令由客户端自动补额度。HTTP {status}: {body}"
                )
            } else {
                format!("temp mail endpoint returned HTTP {status}: {body}")
            };
            return Err(network_error(
                "TEMPMAIL_HTTP_STATUS_FAILED",
                message,
                status.is_server_error(),
            ));
        }
        serde_json::from_str(&body).map_err(|error| AppError::Internal {
            code: "TEMPMAIL_RESPONSE_JSON_INVALID".to_owned(),
            message: format!("{error}: {body}"),
            retryable: false,
        })
    }
}
