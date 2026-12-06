use super::*;

/// Graph 邮件后端 HTTP 客户端。
#[derive(Debug, Clone)]
pub struct GraphClient {
    pub(crate) config: GraphConnectionConfig,
    pub(crate) http: reqwest::Client,
}

impl GraphClient {
    /// 创建客户端。
    #[must_use]
    pub fn new(config: GraphConnectionConfig, http: reqwest::Client) -> Self {
        Self { config, http }
    }

    /// 用默认 HTTP 客户端创建。
    ///
    /// # Errors
    ///
    /// 当构造 HTTP 客户端失败时返回错误。
    pub fn with_config(config: GraphConnectionConfig) -> AppResult<Self> {
        Self::with_config_proxied(config, None)
    }

    /// 用可选账户级代理 URL 创建。
    ///
    /// # Errors
    ///
    /// 当代理 URL 非法或构造 HTTP 客户端失败时返回错误。
    pub fn with_config_proxied(
        config: GraphConnectionConfig,
        proxy_url: Option<&str>,
    ) -> AppResult<Self> {
        let http = crate::proxied_http_client(proxy_url)?;
        Ok(Self::new(config, http))
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.config.base_url.trim_end_matches('/'))
    }

    /// 列举邮件文件夹。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或解析失败时返回错误。
    pub async fn list_folders(&self, auth: GraphAuth<'_>) -> AppResult<Vec<Folder>> {
        let value: Value = self.get(auth, "/me/mailFolders?$top=200").await?;
        parse_folders(self.config.account_id, &value)
    }

    /// 列举某文件夹的邮件信封分页。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或解析失败时返回错误。
    pub async fn list_messages(
        &self,
        auth: GraphAuth<'_>,
        folder_remote_id: &str,
        top: u32,
        skip: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        let path = format!(
            "/me/mailFolders/{folder_remote_id}/messages?$top={top}&$skip={skip}\
             &$select=id,subject,from,bodyPreview,isRead,flag,hasAttachments,receivedDateTime,internetMessageHeaders\
             &$orderby=receivedDateTime desc"
        );
        let value: Value = self.get(auth, &path).await?;
        let folder_id = graph_folder_id(self.config.account_id, folder_remote_id);
        parse_messages(self.config.account_id, folder_id, &value)
    }

    /// 拉取某邮件的纯文本/HTML 正文。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或解析失败时返回错误。
    pub async fn fetch_body(
        &self,
        auth: GraphAuth<'_>,
        message_remote_id: &str,
    ) -> AppResult<String> {
        let path = format!("/me/messages/{message_remote_id}?$select=body");
        let value: Value = self.get(auth, &path).await?;
        Ok(value
            .pointer("/body/content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned())
    }

    /// 更新邮件已读/标星标志。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或请求失败时返回错误。
    pub async fn update_flags(
        &self,
        auth: GraphAuth<'_>,
        message_remote_id: &str,
        is_read: Option<bool>,
        flagged: Option<bool>,
    ) -> AppResult<()> {
        let body = build_flag_patch(is_read, flagged);
        let path = format!("/me/messages/{message_remote_id}");
        self.send_json(auth, reqwest::Method::PATCH, &path, &body)
            .await
            .map(|_: Value| ())
    }

    /// 移动邮件到目标文件夹。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或请求失败时返回错误。
    pub async fn move_message(
        &self,
        auth: GraphAuth<'_>,
        message_remote_id: &str,
        destination_folder_remote_id: &str,
    ) -> AppResult<()> {
        let path = format!("/me/messages/{message_remote_id}/move");
        let body = json!({ "destinationId": destination_folder_remote_id });
        self.send_json(auth, reqwest::Method::POST, &path, &body)
            .await
            .map(|_: Value| ())
    }

    /// 通过 `/me/sendMail` 发送邮件。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或请求失败时返回错误。
    pub async fn send_mail(&self, auth: GraphAuth<'_>, message: &Value) -> AppResult<()> {
        let body = json!({ "message": message, "saveToSentItems": true });
        self.send_json(auth, reqwest::Method::POST, "/me/sendMail", &body)
            .await
            .map(|_: Value| ())
    }

    pub(crate) async fn get<T: for<'de> Deserialize<'de>>(
        &self,
        auth: GraphAuth<'_>,
        path: &str,
    ) -> AppResult<T> {
        let response = self
            .http
            .get(self.url(path))
            .bearer_auth(auth.access_token)
            .send()
            .await
            .map_err(|error| network_error("GRAPH_HTTP_FAILED", error.to_string(), true))?;
        self.read_json(response).await
    }

    pub(crate) async fn send_json<T: for<'de> Deserialize<'de>>(
        &self,
        auth: GraphAuth<'_>,
        method: reqwest::Method,
        path: &str,
        body: &Value,
    ) -> AppResult<T> {
        let payload = serde_json::to_vec(body)
            .map_err(|error| internal_error("GRAPH_REQUEST_JSON_INVALID", error.to_string()))?;
        let response = self
            .http
            .request(method, self.url(path))
            .bearer_auth(auth.access_token)
            .header("content-type", "application/json")
            .body(payload)
            .send()
            .await
            .map_err(|error| network_error("GRAPH_HTTP_FAILED", error.to_string(), true))?;
        self.read_json(response).await
    }

    pub(crate) async fn read_json<T: for<'de> Deserialize<'de>>(
        &self,
        response: reqwest::Response,
    ) -> AppResult<T> {
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| network_error("GRAPH_BODY_READ_FAILED", error.to_string(), true))?;
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(AppError::Auth {
                code: "GRAPH_AUTH_FAILED".to_owned(),
                message: body,
                retryable: false,
            });
        }
        if !status.is_success() {
            return Err(network_error(
                "GRAPH_HTTP_STATUS_FAILED",
                format!("graph endpoint returned HTTP {status}: {body}"),
                status.is_server_error(),
            ));
        }
        if status == StatusCode::NO_CONTENT || body.trim().is_empty() {
            // 202/204 无响应体：用 null 反序列化（T 通常为 Value）。
            return serde_json::from_str("null")
                .map_err(|error| internal_error("GRAPH_EMPTY_BODY_DECODE", error.to_string()));
        }
        serde_json::from_str(&body).map_err(|error| {
            internal_error("GRAPH_RESPONSE_JSON_INVALID", format!("{error}: {body}"))
        })
    }
}
